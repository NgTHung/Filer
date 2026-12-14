use flume::Receiver;
use std::sync::Arc;

use crate::CoreError;
use crate::actors::read_slots::{ReadKind, ReadSlots};
use crate::actors::{Actor, WorkTracker};
use crate::api::commands::Command;
use crate::api::event_sink::EventSink;
use crate::api::events::Event;
use crate::model::directory::DirectoryLoadOptions;
use crate::model::location::{LocationRef, LocationRoute};
use crate::model::registry::NodeRegistry;
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::modules::navigation::navigator::NavigationScan;
use crate::pipeline::PipelineConfig;
use crate::services::dir_cache::SharedDirCache;
use crate::utils::channel::{send_or_warn, send_or_warn_async};
use crate::vfs::provider::FsProvider;

use super::execution::{
    ScanEvents, ScanResources, ScanTarget, scan_directory, scan_segmented_location,
};
use super::paging::PagingSessions;

/// Commands for scanner actor
#[derive(Debug, Clone)]
pub enum ScanCommand {
    #[doc(hidden)]
    Close(SessionId, crate::api::module::CloseAck),
    #[doc(hidden)]
    CloseView((SessionId, ViewId), crate::api::module::CloseAck),
    ScanLocation {
        view: ViewId,
        location: LocationRef,
        session: SessionId,
        pipeline: PipelineConfig,
        load: DirectoryLoadOptions,
        request: RequestId,
    },
    #[doc(hidden)]
    NavigateLocation {
        view: ViewId,
        location: LocationRef,
        session: SessionId,
        pipeline: PipelineConfig,
        request: RequestId,
        completion: NavigationScan,
    },
    RefreshLocation {
        view: ViewId,
        location: LocationRef,
        session: SessionId,
        pipeline: PipelineConfig,
        load: DirectoryLoadOptions,
        request: RequestId,
    },
    #[doc(hidden)]
    WatchRefresh {
        refresh_of: RequestId,
        location: LocationRef,
        session: SessionId,
        view: ViewId,
        pipeline: PipelineConfig,
    },
    Cancel(SessionId, Option<ViewId>),
    Shutdown,
}

impl ScanCommand {
    pub(crate) fn from_builtin(command: Command, view: Option<ViewId>) -> Option<Self> {
        match command {
            Command::Scan {
                location,
                session,
                pipeline,
                load,
                request,
            } => Some(Self::ScanLocation {
                view: view.unwrap_or_default(),
                location,
                session,
                pipeline,
                load,
                request,
            }),
            Command::CancelScan { session } => Some(Self::Cancel(session, view)),
            _ => None,
        }
    }
}

/// Scanner actor - handles directory traversal
pub struct Scanner {
    commands: Receiver<ScanCommand>,
    events_sender: EventSink,
    provider: Arc<dyn FsProvider>,
    registry: NodeRegistry,
    reads: ReadSlots,
    cache: Option<SharedDirCache>,
    paging: PagingSessions,
    work: WorkTracker,
}

impl Scanner {
    pub fn new<E: Into<EventSink>>(
        commands: Receiver<ScanCommand>,
        events: E,
        provider: Arc<dyn FsProvider>,
        registry: NodeRegistry,
    ) -> Self {
        Self {
            commands,
            events_sender: events.into(),
            provider,
            registry,
            reads: ReadSlots::default(),
            cache: None,
            paging: PagingSessions::new(),
            work: WorkTracker::new(),
        }
    }

    pub fn with_cache<E: Into<EventSink>>(
        commands: Receiver<ScanCommand>,
        events: E,
        provider: Arc<dyn FsProvider>,
        registry: NodeRegistry,
        cache: SharedDirCache,
    ) -> Self {
        Self {
            commands,
            events_sender: events.into(),
            provider,
            registry,
            reads: ReadSlots::default(),
            cache: Some(cache),
            paging: PagingSessions::new(),
            work: WorkTracker::new(),
        }
    }

    pub(crate) fn with_work_tracker(mut self, work: WorkTracker) -> Self {
        self.work = work;
        self
    }

    async fn dispatch(&self, scan: ScanRequest, mode: ScanMode) {
        let ScanRequest {
            location: location_ref,
            session,
            view,
            pipeline,
            load,
            request,
            completion,
        } = scan;
        if !self.work.accepts_new_work(session) {
            return;
        }
        let location = match self.registry.resolve_location_ref(&location_ref) {
            Ok(location) => location,
            Err(error) => {
                self.reject(error, session, request, completion.as_ref())
                    .await;
                return;
            }
        };
        let route = location.route();
        if matches!(route, LocationRoute::UnsupportedProvider { .. }) {
            if let Err(error) = route.require_direct_path() {
                self.reject(error, session, request, completion.as_ref())
                    .await;
            }
            return;
        }

        let refresh_of = match mode {
            ScanMode::WatchRefresh(origin) => Some(origin),
            _ => None,
        };
        let kind = if refresh_of.is_some() {
            ReadKind::WatchRefresh
        } else if load.is_continuation() {
            ReadKind::independent()
        } else {
            self.reads
                .cancel_kind(session, view, ReadKind::WatchRefresh);
            ReadKind::Primary
        };
        let slot = self.reads.arm(session, view, kind);
        let foreground = (kind == ReadKind::WatchRefresh)
            .then(|| self.reads.after_primary(session, view))
            .flatten();
        let provider = self.provider.clone();
        let events = self.events_sender.clone();
        let cache = self.cache.clone();
        let paging = self.paging.clone();
        self.work
            .spawn_read(session, slot.cancel.clone(), async move {
                if let Some(foreground) = foreground {
                    tokio::select! {
                        biased;
                        _ = slot.cancel.cancelled() => return,
                        _ = foreground => {}
                    }
                }
                if refresh_of.is_some() && !slot.is_current() {
                    return;
                }
                let scan_events = ScanEvents {
                    events: &events,
                    slot: &slot,
                    session,
                    request,
                    view,
                    refresh_of,
                    completion: completion.as_ref(),
                };
                let parent_location = LocationRef::from(&location);
                match route {
                    LocationRoute::DirectPath { path } => {
                        scan_directory(
                            ScanResources {
                                provider: &provider,
                                cache: cache.as_ref(),
                                paging: &paging,
                            },
                            scan_events,
                            ScanTarget {
                                path,
                                parent_location,
                                parent_location_id: Some(location.id()),
                            },
                            pipeline,
                            load,
                            mode != ScanMode::Scan,
                        )
                        .await;
                    }
                    LocationRoute::Segmented { .. } => {
                        scan_segmented_location(
                            &provider,
                            scan_events,
                            location.descriptor().clone(),
                            parent_location,
                            pipeline,
                            load,
                            &slot.cancel,
                        )
                        .await;
                    }
                    LocationRoute::UnsupportedProvider { .. } => {}
                }
            });
    }

    async fn reject(
        &self,
        error: CoreError,
        session: SessionId,
        request: RequestId,
        completion: Option<&NavigationScan>,
    ) {
        let event = Event::from_request_error(error, session, request);
        if let Some(completion) = completion {
            completion.complete(request, event, None).await;
        } else {
            send_or_warn_async(&self.events_sender, event, "scan rejected").await;
        }
    }

    fn cancel_scan(&self, session: SessionId, view: Option<ViewId>) {
        self.reads.cancel(session, view);
        if view.is_none() {
            self.paging.clear_session(session);
        }
    }
}

struct ScanRequest {
    location: LocationRef,
    session: SessionId,
    view: ViewId,
    pipeline: PipelineConfig,
    load: DirectoryLoadOptions,
    request: RequestId,
    completion: Option<NavigationScan>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanMode {
    Scan,
    Refresh,
    WatchRefresh(RequestId),
}

impl Actor for Scanner {
    async fn run(self) {
        while let Ok(command) = self.commands.recv_async().await {
            match command {
                ScanCommand::ScanLocation {
                    view,
                    location,
                    session,
                    pipeline,
                    load,
                    request,
                } => {
                    self.dispatch(
                        ScanRequest {
                            location,
                            session,
                            view,
                            pipeline,
                            load,
                            request,
                            completion: None,
                        },
                        ScanMode::Scan,
                    )
                    .await;
                }
                ScanCommand::NavigateLocation {
                    view,
                    location,
                    session,
                    pipeline,
                    request,
                    completion,
                } => {
                    self.dispatch(
                        ScanRequest {
                            location,
                            session,
                            view,
                            pipeline,
                            load: DirectoryLoadOptions::default(),
                            request,
                            completion: Some(completion),
                        },
                        ScanMode::Scan,
                    )
                    .await;
                }
                ScanCommand::RefreshLocation {
                    view,
                    location,
                    session,
                    pipeline,
                    load,
                    request,
                } => {
                    self.dispatch(
                        ScanRequest {
                            location,
                            session,
                            view,
                            pipeline,
                            load,
                            request,
                            completion: None,
                        },
                        ScanMode::Refresh,
                    )
                    .await;
                }
                ScanCommand::WatchRefresh {
                    refresh_of,
                    location,
                    session,
                    view,
                    pipeline,
                } => {
                    self.dispatch(
                        ScanRequest {
                            location,
                            session,
                            view,
                            pipeline,
                            load: DirectoryLoadOptions::default(),
                            request: RequestId::new(),
                            completion: None,
                        },
                        ScanMode::WatchRefresh(refresh_of),
                    )
                    .await;
                }
                ScanCommand::CloseView((session, view), done) => {
                    self.reads.close_view(session, view);
                    send_or_warn(&done, Ok(()), "scanner view cleanup");
                }
                ScanCommand::Close(session, done) => {
                    self.cancel_scan(session, None);
                    send_or_warn(&done, Ok(()), "scanner Session cleanup");
                }
                ScanCommand::Cancel(session, view) => self.cancel_scan(session, view),
                ScanCommand::Shutdown => break,
            }
        }
        self.reads.cancel_all();
    }

    fn name(&self) -> &'static str {
        "scanner"
    }
}
