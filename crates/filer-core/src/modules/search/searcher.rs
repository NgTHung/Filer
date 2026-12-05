use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use flume::Receiver;

use crate::actors::read_slots::{ReadKind, ReadSlot, ReadSlots};
use crate::actors::{Actor, WorkTracker};
use crate::api::event_sink::EventSink;
use crate::api::events::Event;
use crate::errors::ErrorCode;
use crate::model::location::{LocationRef, LocationRoute};
use crate::model::node::NodeEntry;
use crate::model::query::SearchQuery;
use crate::model::registry::NodeRegistry;
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::utils::channel::{send_or_warn, send_or_warn_async};
use crate::vfs::context::ProviderCx;
use crate::vfs::provider::FsProvider;

const DEFAULT_BATCH_SIZE: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEventMode {
    Location,
}

/// Commands for searcher actor
#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "Keep the public command payload inline to avoid an allocation for each search request."
)]
pub enum SearchCommand {
    #[doc(hidden)]
    Close(SessionId, crate::api::module::CloseAck),
    Search {
        query: SearchQuery,
        root: LocationRef,
        event_mode: SearchEventMode,
        session: SessionId,
        request: RequestId,
    },
    #[doc(hidden)]
    Scoped {
        view: ViewId,
        command: Box<SearchCommand>,
    },
    Cancel(SessionId),
    Shutdown,
}

/// Searcher actor - handles recursive file search
pub struct Searcher {
    commands: Receiver<SearchCommand>,
    events: EventSink,
    provider: Arc<dyn FsProvider>,
    registry: NodeRegistry,
    reads: ReadSlots,
    search_timeout: Option<Duration>,
    work: WorkTracker,
}

impl Searcher {
    pub fn new<E: Into<EventSink>>(
        commands: Receiver<SearchCommand>,
        events: E,
        provider: Arc<dyn FsProvider>,
        registry: NodeRegistry,
    ) -> Self {
        Self {
            commands,
            events: events.into(),
            provider,
            registry,
            reads: ReadSlots::default(),
            search_timeout: None,
            work: WorkTracker::new(),
        }
    }

    pub(crate) fn with_work_tracker(mut self, work: WorkTracker) -> Self {
        self.work = work;
        self
    }

    /// Bound each provider listing during a walk to `timeout`.
    ///
    /// `None` leaves listings unbounded. A breached deadline ends the walk with
    /// a `TimedOut` error instead of skipping the directory.
    pub fn set_search_timeout(&mut self, timeout: Option<Duration>) {
        self.search_timeout = timeout;
    }
    pub fn dispatch_search(
        &self,
        query: SearchQuery,
        _root: LocationRef,
        path: PathBuf,
        _event_mode: SearchEventMode,
        session: SessionId,
        request: RequestId,
    ) {
        self.dispatch_in_view(query, path, session, ViewId::DEFAULT, request);
    }

    fn dispatch_in_view(
        &self,
        query: SearchQuery,
        path: PathBuf,
        session: SessionId,
        view: ViewId,
        request: RequestId,
    ) {
        let provider = self.provider.clone();
        let events = self.events.clone();
        let slot = self.reads.arm(session, view, ReadKind::Primary);
        let deadline = self.search_timeout.map(|timeout| Instant::now() + timeout);
        self.work
            .spawn_read(session, slot.cancel.clone(), async move {
                Self::search(
                    query,
                    path,
                    (session, request),
                    provider.as_ref(),
                    &slot,
                    deadline,
                    &events,
                )
                .await;
            });
    }

    async fn search(
        query: SearchQuery,
        path: PathBuf,
        (session, request): (SessionId, RequestId),
        provider: &dyn FsProvider,
        slot: &ReadSlot,
        deadline: Option<Instant>,
        events: &EventSink,
    ) {
        let mut cx = ProviderCx::with_cancel(&slot.cancel);
        if let Some(deadline) = deadline {
            cx = cx.with_deadline(deadline);
        }
        let mut queue = VecDeque::new();
        let mut batch: Vec<NodeEntry> = vec![];
        let mut total_found = 0;
        queue.push_back((path, 0));
        'outer: while let Some((dir, depth)) = queue.pop_front() {
            if !slot.is_current() {
                return;
            }
            let entries = match cx.race(provider.scheme(), provider.list(&dir, &cx)).await {
                Ok(entries) => entries,
                Err(e) if e.code() == ErrorCode::Cancelled => return,
                Err(e) if e.code() == ErrorCode::TimedOut => {
                    slot.send(
                        events,
                        Event::from_request_error(e, session, request),
                        "search timed out",
                    )
                    .await;
                    break;
                }
                Err(_) => continue,
            };
            for entry in entries {
                if !query.options.include_hidden && entry.meta.hidden {
                    continue;
                }
                if entry.is_dir()
                    && query.options.max_depth.is_none_or(|v| depth < v)
                    && let Some(path) = entry.location.descriptor().and_then(|descriptor| {
                        descriptor.route().as_direct_path().map(PathBuf::from)
                    })
                {
                    queue.push_back((path, depth + 1));
                }
                if query.matches(&entry) {
                    batch.push(entry);
                    total_found += 1;
                    if batch.len() >= query.options.batch_size.unwrap_or(DEFAULT_BATCH_SIZE) {
                        if !slot.is_current() {
                            return;
                        }
                        slot.send(
                            events,
                            Event::SearchResults {
                                matches: std::mem::take(&mut batch),
                                complete: false,
                                session,
                                request,
                            },
                            "emit partial search result",
                        )
                        .await;
                    }
                }
                if query
                    .options
                    .max_results
                    .is_some_and(|max| total_found >= max)
                {
                    break 'outer;
                }
            }
        }
        slot.send(
            events,
            Event::SearchResults {
                matches: batch,
                complete: true,
                session,
                request,
            },
            "emit remaining files after search",
        )
        .await;
    }
}

impl SearchCommand {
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

impl Actor for Searcher {
    async fn run(self) {
        while let Ok(mut command) = self.commands.recv_async().await {
            let mut view = None;
            while let SearchCommand::Scoped {
                view: scoped,
                command: inner,
            } = command
            {
                view.get_or_insert(scoped);
                command = *inner;
            }
            match command {
                SearchCommand::Close(session, done) => {
                    self.reads.cancel(session, None);
                    send_or_warn(&done, Ok(()), "search Session cleanup");
                }
                SearchCommand::Cancel(session) => self.reads.cancel(session, view),
                SearchCommand::Search {
                    query,
                    root,
                    session,
                    request,
                    ..
                } => {
                    let location = match self.registry.resolve_location_ref(&root) {
                        Ok(location) => location,
                        Err(error) => {
                            send_or_warn_async(
                                &self.events,
                                Event::from_request_error(error, session, request),
                                "search resolve error",
                            )
                            .await;
                            continue;
                        }
                    };
                    let route = location.route();
                    match route {
                        LocationRoute::DirectPath { path } => self.dispatch_in_view(
                            query,
                            path,
                            session,
                            view.unwrap_or_default(),
                            request,
                        ),
                        route => {
                            if let Err(error) = route.require_direct_path() {
                                send_or_warn_async(
                                    &self.events,
                                    Event::from_request_error(error, session, request),
                                    "search route error",
                                )
                                .await;
                            }
                        }
                    }
                }
                SearchCommand::Shutdown => break,
                SearchCommand::Scoped { .. } => unreachable!(),
            }
        }
        self.reads.cancel_all();
    }

    fn name(&self) -> &'static str {
        "searcher"
    }
}
