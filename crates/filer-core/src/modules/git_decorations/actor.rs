use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flume::{Receiver, Sender};
use rapidhash::fast::RandomState;
use tokio::sync::oneshot;

use crate::actors::read_slots::{ReadKind, ReadSlot, ReadSlots};
use crate::actors::{Actor, WorkTracker};
use crate::api::event_sink::EventSink;
use crate::api::events::Event;
use crate::errors::CoreError;
use crate::model::fs_change::FsChangeKind;
use crate::model::location::{LocationRef, LocationRoute};
use crate::model::registry::NodeRegistry;
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::modules::git_decorations::backend::{GitRepository, GitStatusBackend, GitStatusResult};
use crate::modules::git_decorations::{
    FileDecorationInvalidation, GitDecorationTarget, MAX_VISIBLE_DECORATIONS,
};
use crate::utils::channel::{send_or_warn, send_or_warn_async};
use crate::vfs::watch::{FsChange, WatchHandle, WatchProvider};

/// Commands consumed by the Git decoration actor.
#[derive(Debug, Clone)]
pub(crate) enum GitDecorationCommand {
    #[doc(hidden)]
    Close(SessionId, crate::api::module::CloseAck),
    #[doc(hidden)]
    CloseView((SessionId, ViewId), crate::api::module::CloseAck),
    Status {
        parent: LocationRef,
        visible: Vec<LocationRef>,
        session: SessionId,
        view: ViewId,
        request: RequestId,
    },
}

struct WorkerResult {
    view: ViewId,
    slot: ReadSlot,
    session: SessionId,
    request: RequestId,
    targets: Vec<GitDecorationTarget>,
    result: Result<GitStatusResult, CoreError>,
    _pending: oneshot::Receiver<()>,
}

struct Subscription {
    view: ViewId,
    request: RequestId,
    targets: Vec<GitDecorationTarget>,
    repository: GitRepository,
    watched_paths: Vec<PathBuf>,
}

struct WatchRegistration {
    sessions: HashSet<SessionId>,
    _handle: Box<dyn WatchHandle>,
}

/// Actor that runs Git status work away from directory loading.
pub(crate) struct GitDecorationsActor {
    commands: Receiver<GitDecorationCommand>,
    events: EventSink,
    registry: NodeRegistry,
    backend: Arc<dyn GitStatusBackend>,
    watch_provider: Arc<dyn WatchProvider>,
    change_rx: Receiver<FsChange>,
    change_tx: Sender<FsChange>,
    results: Receiver<WorkerResult>,
    result_tx: Sender<WorkerResult>,
    reads: ReadSlots,
    subscriptions: HashMap<SessionId, Subscription, RandomState>,
    watches: HashMap<PathBuf, WatchRegistration, RandomState>,
    work: WorkTracker,
}

impl GitDecorationsActor {
    pub(crate) fn new(
        commands: Receiver<GitDecorationCommand>,
        events: EventSink,
        registry: NodeRegistry,
        backend: Arc<dyn GitStatusBackend>,
        watch_provider: Arc<dyn WatchProvider>,
    ) -> Self {
        let (change_tx, change_rx) = flume::bounded(crate::DEFAULT_EVENT_CHANNEL_CAPACITY);
        let (result_tx, results) = flume::bounded(crate::DEFAULT_EVENT_CHANNEL_CAPACITY);
        Self {
            commands,
            events,
            registry,
            backend,
            watch_provider,
            change_rx,
            change_tx,
            results,
            result_tx,
            reads: ReadSlots::default(),
            subscriptions: HashMap::with_hasher(RandomState::new()),
            watches: HashMap::with_hasher(RandomState::new()),
            work: WorkTracker::new(),
        }
    }

    pub(crate) fn with_work_tracker(mut self, work: WorkTracker) -> Self {
        self.work = work;
        self
    }

    async fn dispatch_status(
        &mut self,
        parent_ref: LocationRef,
        visible: Vec<LocationRef>,
        session: SessionId,
        view: ViewId,
        request: RequestId,
    ) {
        if visible.len() > MAX_VISIBLE_DECORATIONS {
            self.emit_error(
                CoreError::invalid_input(format!(
                    "git.status accepts at most {MAX_VISIBLE_DECORATIONS} visible locations"
                )),
                session,
                request,
            )
            .await;
            return;
        }
        let parent = match self.registry.resolve_location_ref(&parent_ref) {
            Ok(location) => location,
            Err(error) => {
                self.emit_error(error, session, request).await;
                return;
            }
        };
        let parent_path = match parent.route() {
            LocationRoute::DirectPath { path } => path,
            route => match route.require_direct_path() {
                Ok(path) => path.to_path_buf(),
                Err(error) => {
                    self.emit_error(error, session, request).await;
                    return;
                }
            },
        };
        let mut targets = Vec::with_capacity(visible.len());
        for location_ref in visible {
            let location = match self.registry.resolve_location_ref(&location_ref) {
                Ok(location) => location,
                Err(error) => {
                    self.emit_error(error, session, request).await;
                    return;
                }
            };
            let path = match location.route().require_direct_path() {
                Ok(path) => path.to_path_buf(),
                Err(error) => {
                    self.emit_error(error, session, request).await;
                    return;
                }
            };
            targets.push(GitDecorationTarget {
                location: LocationRef::from(&location),
                path,
            });
        }

        let backend = self.backend.clone();
        let result_tx = self.result_tx.clone();
        let slot = self.reads.arm(
            session,
            view,
            ReadKind::Primary,
            request,
            Default::default(),
        );
        slot.spawn(&self.work, &self.events, |slot, _| async move {
            if !slot.is_current() {
                return;
            }
            let result = tokio::select! {
                biased;
                result = backend.status(&parent_path, &targets, slot.cancel()) => result,
                _ = slot.cancel().cancelled() => return,
            };
            let (mut applying, pending) = oneshot::channel();
            let publish = async {
                let worker = WorkerResult {
                    view,
                    slot: slot.clone(),
                    session,
                    request,
                    targets,
                    result,
                    _pending: pending,
                };
                if result_tx.send_async(worker).await.is_ok() {
                    // The read owns terminal delivery through the actor handoff.
                    applying.closed().await;
                }
            };
            tokio::select! {
                biased;
                _ = slot.cancel().cancelled() => {}
                _ = publish => {}
            }
        })
        .await;
    }

    async fn emit_error(&self, error: CoreError, session: SessionId, request: RequestId) {
        send_or_warn_async(
            &self.events,
            Event::from_request_error(error, session, request),
            "git decoration error",
        )
        .await;
    }

    async fn apply_result(&mut self, worker: WorkerResult) {
        if !self.work.accepts_new_work(worker.session) {
            worker.slot.finish_cancelled(&self.events).await;
            return;
        }
        if !worker.slot.is_current() {
            return;
        }
        let result = match worker.result {
            Ok(result) => result,
            Err(error) => {
                worker
                    .slot
                    .finish(
                        &self.events,
                        Event::from_request_error(error, worker.session, worker.request),
                        "git decoration status error",
                    )
                    .await;
                return;
            }
        };

        if let Err(error) = self.remove_subscription(worker.session).await {
            worker
                .slot
                .finish(
                    &self.events,
                    Event::from_request_error(error, worker.session, worker.request),
                    "git decoration watch cleanup error",
                )
                .await;
            return;
        }
        if !worker.targets.is_empty()
            && let Some(repository) = result.repository
        {
            let watched_paths = self.register_watches(worker.session, &repository).await;
            self.subscriptions.insert(
                worker.session,
                Subscription {
                    view: worker.view,
                    request: worker.request,
                    targets: worker.targets,
                    repository,
                    watched_paths,
                },
            );
        }
        worker
            .slot
            .finish(
                &self.events,
                Event::FileDecorationsUpdated {
                    decorations: result.decorations,
                    session: worker.session,
                    request: worker.request,
                },
                "emit git decorations",
            )
            .await;
    }

    async fn register_watches(
        &mut self,
        session: SessionId,
        repository: &GitRepository,
    ) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for path in [
            &repository.worktree,
            &repository.git_dir,
            &repository.common_dir,
        ] {
            if paths.iter().any(|registered| registered == path) {
                continue;
            }
            if let Some(watch) = self.watches.get_mut(path) {
                watch.sessions.insert(session);
                paths.push(path.clone());
                continue;
            }
            match self
                .watch_provider
                .watch(path, self.change_tx.clone())
                .await
            {
                Ok(handle) => {
                    let mut sessions = HashSet::new();
                    sessions.insert(session);
                    self.watches.insert(
                        path.clone(),
                        WatchRegistration {
                            sessions,
                            _handle: handle,
                        },
                    );
                    paths.push(path.clone());
                }
                Err(error) => {
                    tracing::warn!(path = %path.display(), error = %error, "Git decoration watch unavailable");
                }
            }
        }
        paths
    }

    async fn remove_subscription(&mut self, session: SessionId) -> Result<(), CoreError> {
        let Some(mut subscription) = self.subscriptions.remove(&session) else {
            return Ok(());
        };
        let mut result = Ok(());
        let mut retained = Vec::new();
        for path in subscription.watched_paths.drain(..) {
            let Some(watch) = self.watches.get_mut(&path) else {
                continue;
            };
            if watch.sessions.len() > 1 {
                watch.sessions.remove(&session);
            } else {
                match self.watch_provider.unwatch(&path).await {
                    Ok(()) => {
                        self.watches.remove(&path);
                    }
                    Err(error) => {
                        result = result.and(Err(error));
                        retained.push(path);
                    }
                }
            }
        }
        if !retained.is_empty() {
            subscription.watched_paths = retained;
            self.subscriptions.insert(session, subscription);
        }
        result
    }

    async fn dispatch_change(&self, change: FsChange) {
        let mut invalidations = Vec::new();
        for (session, subscription) in &self.subscriptions {
            let in_git_dir = change.path.starts_with(&subscription.repository.git_dir)
                || change.path.starts_with(&subscription.repository.common_dir);
            let affected = if in_git_dir {
                subscription
                    .targets
                    .iter()
                    .map(|target| target.location.clone())
                    .collect::<Vec<_>>()
            } else {
                subscription
                    .targets
                    .iter()
                    .filter(|target| path_affects_target(&change, &target.path))
                    .map(|target| target.location.clone())
                    .collect::<Vec<_>>()
            };
            if !affected.is_empty() {
                invalidations.push((
                    *session,
                    subscription.request,
                    FileDecorationInvalidation {
                        locations: affected,
                    },
                ));
            }
        }
        for (session, request, invalidation) in invalidations {
            send_or_warn_async(
                &self.events,
                Event::FileDecorationsInvalidated {
                    invalidation,
                    session,
                    request,
                },
                "emit git decoration invalidation",
            )
            .await;
        }
    }

    async fn destroy_session(&mut self, session: SessionId) -> Result<(), CoreError> {
        self.reads.cancel(session, None);
        self.remove_subscription(session).await
    }
}

fn path_affects_target(change: &FsChange, target: &Path) -> bool {
    change.path == target
        || change.path.starts_with(target)
        || match &change.kind {
            FsChangeKind::Renamed { from } => *from == target || from.starts_with(target),
            FsChangeKind::Created | FsChangeKind::Modified | FsChangeKind::Deleted => false,
        }
}

impl Actor for GitDecorationsActor {
    async fn run(mut self) {
        loop {
            tokio::select! {
                command = self.commands.recv_async() => {
                    match command {
                        Ok(GitDecorationCommand::Status { parent, visible, session, view, request }) => {
                            self.dispatch_status(parent, visible, session, view, request).await;
                        }
                        Ok(GitDecorationCommand::CloseView((session, view), done)) => {
                            self.reads.close_view(session, view);
                            let result = if self.subscriptions.get(&session).is_some_and(|subscription| subscription.view == view) {
                                self.remove_subscription(session).await
                            } else {
                                Ok(())
                            };
                            send_or_warn(&done, result, "git decoration view cleanup");
                        }
                        Ok(GitDecorationCommand::Close(session, done)) => {
                            let result = self.destroy_session(session).await;
                            send_or_warn(&done, result, "git decoration Session cleanup");
                        }
                        Err(_) => {
                            break;
                        }
                    }
                }
                result = self.results.recv_async() => {
                    match result {
                        Ok(result) => self.apply_result(result).await,
                        Err(_) => break,
                    }
                }
                change = self.change_rx.recv_async() => {
                    match change {
                        Ok(change) => self.dispatch_change(change).await,
                        Err(_) => break,
                    }
                }
            }
        }
        self.reads.cancel_all();
    }

    fn name(&self) -> &'static str {
        "git-decorations"
    }
}
