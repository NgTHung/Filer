use flume::Receiver;
use std::sync::Arc;

use crate::actors::read_slots::{ReadKind, ReadSlots};
use crate::actors::{Actor, WorkTracker};
use crate::api::event_sink::EventSink;
use crate::api::events::Event;
use crate::model::directory::{DirectoryLoadMode, DirectoryLoadOptions};
use crate::model::location::{LocationRef, LocationRoute};
use crate::model::registry::NodeRegistry;
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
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
    ScanLocation {
        location: LocationRef,
        session: SessionId,
        pipeline: PipelineConfig,
        load: DirectoryLoadOptions,
        request: RequestId,
    },
    RefreshLocation {
        location: LocationRef,
        session: SessionId,
        pipeline: PipelineConfig,
        load: DirectoryLoadOptions,
        request: RequestId,
    },
    #[doc(hidden)]
    Scoped {
        view: ViewId,
        command: Box<ScanCommand>,
    },
    #[doc(hidden)]
    WatchRefresh {
        location: LocationRef,
        session: SessionId,
        view: ViewId,
        pipeline: PipelineConfig,
    },
    Cancel(SessionId),
    Shutdown,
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

    async fn dispatch(
        &self,
        location_ref: LocationRef,
        session: SessionId,
        view: ViewId,
        pipeline: PipelineConfig,
        load: DirectoryLoadOptions,
        request: RequestId,
        mode: ScanMode,
    ) {
        if !self.work.accepts_new_work(session) {
            return;
        }
        let location = match self.registry.resolve_location_ref(&location_ref) {
            Ok(location) => location,
            Err(error) => {
                send_or_warn_async(
                    &self.events_sender,
                    Event::from_request_error(error, session, request),
                    "scan resolve",
                )
                .await;
                return;
            }
        };
        let route = location.route();
        if matches!(route, LocationRoute::UnsupportedProvider { .. }) {
            if let Err(error) = route.require_direct_path() {
                send_or_warn_async(
                    &self.events_sender,
                    Event::from_request_error(error, session, request),
                    "scan route",
                )
                .await;
            }
            return;
        }

        let kind = match (mode, &load.mode) {
            (ScanMode::WatchRefresh, _) => ReadKind::WatchRefresh,
            (
                _,
                DirectoryLoadMode::Page {
                    cursor: Some(_), ..
                },
            ) => ReadKind::Continuation(request),
            _ => {
                self.reads
                    .cancel_kind(session, view, ReadKind::WatchRefresh);
                ReadKind::Primary
            }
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
                if mode == ScanMode::WatchRefresh && !slot.is_current() {
                    return;
                }
                let scan_events = ScanEvents {
                    events: &events,
                    slot: &slot,
                    session,
                    request,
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

    fn cancel_scan(&self, session: SessionId, view: Option<ViewId>) {
        self.reads.cancel(session, view);
        if view.is_none() {
            self.paging.clear_session(session);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanMode {
    Scan,
    Refresh,
    WatchRefresh,
}

impl ScanCommand {
    pub(crate) fn in_view(self, view: Option<ViewId>) -> Self {
        match view {
            Some(view) => Self::Scoped {
                view,
                command: Box::new(self),
            },
            None => self,
        }
    }
}

impl Actor for Scanner {
    async fn run(self) {
        while let Ok(mut command) = self.commands.recv_async().await {
            let mut view = None;
            while let ScanCommand::Scoped {
                view: scoped,
                command: inner,
            } = command
            {
                view.get_or_insert(scoped);
                command = *inner;
            }
            let read_view = view.unwrap_or_default();
            match command {
                ScanCommand::ScanLocation {
                    location,
                    session,
                    pipeline,
                    load,
                    request,
                } => {
                    self.dispatch(
                        location,
                        session,
                        read_view,
                        pipeline,
                        load,
                        request,
                        ScanMode::Scan,
                    )
                    .await;
                }
                ScanCommand::RefreshLocation {
                    location,
                    session,
                    pipeline,
                    load,
                    request,
                } => {
                    self.dispatch(
                        location,
                        session,
                        read_view,
                        pipeline,
                        load,
                        request,
                        ScanMode::Refresh,
                    )
                    .await;
                }
                ScanCommand::WatchRefresh {
                    location,
                    session,
                    view,
                    pipeline,
                } => {
                    self.dispatch(
                        location,
                        session,
                        view,
                        pipeline,
                        DirectoryLoadOptions::default(),
                        RequestId::new(),
                        ScanMode::WatchRefresh,
                    )
                    .await;
                }
                ScanCommand::Close(session, done) => {
                    self.cancel_scan(session, None);
                    send_or_warn(&done, Ok(()), "scanner Session cleanup");
                }
                ScanCommand::Cancel(session) => self.cancel_scan(session, view),
                ScanCommand::Shutdown => break,
                ScanCommand::Scoped { .. } => unreachable!(),
            }
        }
        self.reads.cancel_all();
    }

    fn name(&self) -> &'static str {
        "scanner"
    }
}
