//! # Navigator Actor
//!
//! The navigator owns per-session history and coordinates location scans. It
//! normalizes incoming references through the registry before storing them so
//! navigation and refresh never depend on legacy node handles.

use flume::{Receiver, Sender};
use rapidhash::RapidHashMap;
use tokio::sync::oneshot;

use crate::actors::Actor;
use crate::actors::cancel::CancellationToken;
use crate::actors::read_slots::ReadSlot;
use crate::api::event_sink::EventSink;
use crate::model::directory::DirectoryLoadOptions;
use crate::model::location::{LocationRef, LocationRoute};
use crate::model::registry::NodeRegistry;
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::modules::scan::scanner::ScanCommand;
use crate::pipeline::PipelineConfig;
use crate::utils::channel::{send_or_warn, send_or_warn_async};
use crate::{CoreError, Event};

pub use super::state::{NavState, NavigatorState};
use super::state::{PendingNavigation, local_parent};

/// Commands handled by the navigator actor.
#[derive(Debug, Clone)]
pub enum NavCommand {
    #[doc(hidden)]
    Close(SessionId, crate::api::module::CloseAck),
    #[doc(hidden)]
    CloseView((SessionId, ViewId), crate::api::module::CloseAck),
    #[doc(hidden)]
    ForegroundScan(ScanCommand),
    /// Navigate to a provider-aware location.
    NavigateToLocation {
        view: ViewId,
        session: SessionId,
        location: LocationRef,
        request: RequestId,
    },
    /// Go back in history.
    Back(SessionId, RequestId, ViewId),
    /// Go forward in history.
    Forward(SessionId, RequestId, ViewId),
    /// Go to the parent directory.
    Up(SessionId, RequestId, ViewId),
    /// Refresh the current directory.
    Refresh(SessionId, RequestId, ViewId),
    /// Update the entire pipeline configuration.
    SetPipeline {
        view: ViewId,
        session: SessionId,
        config: PipelineConfig,
    },
    /// Replace or extend the current selection with provider-aware locations.
    SetSelected {
        view: ViewId,
        session: SessionId,
        locations: Vec<LocationRef>,
    },
    /// Get the current state snapshot.
    GetState(SessionId, ViewId),
    /// Invalidate a watched location.
    Invalidate(LocationRef),
    /// Remove session state after session destruction.
    RemoveSession(SessionId),
}

type NavigationView = (SessionId, ViewId);

enum Destination {
    Location(LocationRef),
    Back,
    Forward,
    Parent,
}

/// Routes a scan's first listing or error back to the Navigator.
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct NavigationScan {
    key: NavigationView,
    generation: RequestId,
    cancel: CancellationToken,
    results: Sender<NavigationResult>,
}

struct NavigationResult {
    key: NavigationView,
    generation: RequestId,
    request: RequestId,
    event: Event,
    slot: Option<ReadSlot>,
    delivered: oneshot::Sender<()>,
}

impl NavigationScan {
    pub(crate) fn cancel_signal(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub(crate) async fn complete(&self, request: RequestId, event: Event, slot: Option<ReadSlot>) {
        let (delivered, wait) = oneshot::channel();
        if self
            .results
            .send(NavigationResult {
                key: self.key,
                generation: self.generation,
                request,
                event,
                slot,
                delivered,
            })
            .is_ok()
        {
            // Let the Navigator publish the result before the scanner reports completion.
            if wait.await.is_err() {
                tracing::debug!("Navigator stopped before delivering a directory result");
            }
        } else {
            tracing::warn!("Navigator result channel closed");
        }
    }
}

/// Navigator actor that coordinates navigation across views.
pub struct Navigator {
    commands: Receiver<NavCommand>,
    events: EventSink,
    scanner_tx: Sender<ScanCommand>,
    sessions: RapidHashMap<NavigationView, NavigatorState>,
    results: Sender<NavigationResult>,
    incoming_results: Receiver<NavigationResult>,
    register: NodeRegistry,
}

impl Navigator {
    pub fn new<E: Into<EventSink>>(
        commands: Receiver<NavCommand>,
        events: E,
        scanner_tx: Sender<ScanCommand>,
        register: NodeRegistry,
    ) -> Self {
        let (results, incoming_results) = flume::unbounded();
        Self {
            commands,
            events: events.into(),
            scanner_tx,
            sessions: RapidHashMap::default(),
            results,
            incoming_results,
            register,
        }
    }

    async fn emit_snapshot(&self, (session, view): NavigationView) {
        if let Some(state) = self.sessions.get(&(session, view)) {
            send_or_warn_async(
                &self.events,
                Event::CurrentNavigateState {
                    session,
                    state: NavState {
                        view,
                        ..state.snapshot()
                    },
                },
                "emit nav snapshot",
            )
            .await;
        }
    }

    async fn emit_error(&self, error: CoreError, session: SessionId, request: RequestId) {
        send_or_warn_async(
            &self.events,
            Event::from_request_error(error, session, request),
            "navigation error",
        )
        .await;
    }

    async fn navigate(
        &mut self,
        key @ (session, view): NavigationView,
        request: RequestId,
        destination: Destination,
    ) {
        let state = self.sessions.entry(key).or_default();
        state.cancel_pending();
        let (location, history_index) =
            match Self::resolve_destination(&self.register, state, destination) {
                Ok(target) => target,
                Err(error) => {
                    self.emit_error(error, session, request).await;
                    if let Some(state) = self.sessions.get_mut(&key) {
                        Self::refresh_invalidated(&self.scanner_tx, key, state);
                    }
                    return;
                }
            };
        // A client may reuse a request ID while the previous scan is still active.
        let generation = RequestId::new();
        let cancel = CancellationToken::new();
        let scan = ScanCommand::NavigateLocation {
            location: location.clone(),
            session,
            view,
            pipeline: state.pipeline_config.clone(),
            request,
            completion: NavigationScan {
                key,
                generation,
                cancel: cancel.clone(),
                results: self.results.clone(),
            },
        };
        if self.scanner_tx.send(scan).is_err() {
            self.emit_error(CoreError::channel_closed("scanner"), session, request)
                .await;
            return;
        }
        state.pending = Some(PendingNavigation {
            generation,
            cancel,
            location,
            history_index,
            invalidated: false,
        });
    }

    fn resolve_destination(
        registry: &NodeRegistry,
        state: &NavigatorState,
        destination: Destination,
    ) -> Result<(LocationRef, Option<usize>), CoreError> {
        let (index, unavailable) = match destination {
            Destination::Location(location) => {
                let location = registry.resolve_location_ref(&location)?;
                let route = location.route();
                if matches!(route, LocationRoute::UnsupportedProvider { .. }) {
                    route.require_direct_path()?;
                }
                return Ok((LocationRef::from(&location), None));
            }
            Destination::Parent => {
                let parent = state
                    .current_location()
                    .and_then(local_parent)
                    .ok_or_else(|| {
                        CoreError::navigation_unavailable("Can't go up: no parent directory")
                    })?;
                return Ok((LocationRef::local(parent), None));
            }
            Destination::Back => (Some(state.history_index + 1), "Can't go back: no history"),
            Destination::Forward => (
                state.history_index.checked_sub(1),
                "Can't go forward: no forward history",
            ),
        };
        index
            .and_then(|index| {
                state
                    .history_location(index)
                    .map(|location| (location.clone(), Some(index)))
            })
            .ok_or_else(|| CoreError::navigation_unavailable(unavailable))
    }

    async fn finish_navigation(&mut self, result: NavigationResult) {
        let NavigationResult {
            key,
            generation,
            request,
            event,
            slot,
            delivered,
        } = result;
        if let Some(state) = self.sessions.get_mut(&key)
            && state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.generation == generation)
            && let Some(pending) = state.pending.take()
        {
            let loaded = matches!(
                event,
                Event::DirectoryLoaded { .. } | Event::DirectoryPageLoaded { .. }
            );
            let committed = if let Some(slot) = slot {
                slot.finish(&self.events, event, "navigation result").await && loaded
            } else {
                send_or_warn_async(&self.events, event, "navigation scan rejected").await;
                false
            };
            if committed {
                state.commit(pending, request);
            }
            Self::refresh_invalidated(&self.scanner_tx, key, state);
            if committed {
                self.emit_snapshot(key).await;
            }
        } else if let Some(slot) = slot {
            slot.finish_cancelled(&self.events).await;
        } else {
            send_or_warn_async(&self.events, event, "navigation scan rejected").await;
        }
        let _ = delivered.send(());
    }

    fn refresh_invalidated(
        scanner: &Sender<ScanCommand>,
        (session, view): NavigationView,
        state: &mut NavigatorState,
    ) {
        if !std::mem::take(&mut state.current_invalidated) {
            return;
        }
        let (Some(location), Some(refresh_of)) = (state.current_location(), state.listing_request)
        else {
            return;
        };
        send_or_warn(
            scanner,
            ScanCommand::WatchRefresh {
                refresh_of,
                location: location.clone(),
                session,
                view,
                pipeline: state.pipeline_config.clone(),
            },
            "trigger watched location refresh",
        );
    }

    async fn handle_command(&mut self, command: NavCommand) {
        match command {
            NavCommand::ForegroundScan(scan) => {
                match &scan {
                    ScanCommand::ScanLocation {
                        session,
                        view,
                        load,
                        ..
                    } if !load.is_continuation() => {
                        if let Some(state) = self.sessions.get_mut(&(*session, *view)) {
                            state.discard_pending();
                        }
                    }
                    ScanCommand::ScanLocation { .. } => {}
                    ScanCommand::Cancel(session, Some(view)) => {
                        if let Some(state) = self.sessions.get_mut(&(*session, *view)) {
                            state.discard_pending();
                        }
                    }
                    ScanCommand::Cancel(session, None) => {
                        for (&(owner, _), state) in &mut self.sessions {
                            if owner == *session {
                                state.discard_pending();
                            }
                        }
                    }
                    _ => {
                        tracing::warn!(?scan, "unexpected command in foreground scan queue");
                        return;
                    }
                }
                send_or_warn(&self.scanner_tx, scan, "foreground scan");
            }
            NavCommand::NavigateToLocation {
                view,
                session,
                location,
                request,
            } => {
                self.navigate((session, view), request, Destination::Location(location))
                    .await;
            }
            NavCommand::Back(session, request, view) => {
                self.navigate((session, view), request, Destination::Back)
                    .await;
            }
            NavCommand::Forward(session, request, view) => {
                self.navigate((session, view), request, Destination::Forward)
                    .await;
            }
            NavCommand::Up(session, request, view) => {
                self.navigate((session, view), request, Destination::Parent)
                    .await;
            }
            NavCommand::Refresh(session, request, view) => {
                let state = self.sessions.entry((session, view)).or_default();
                state.discard_pending();
                let Some(location) = state.current.clone() else {
                    self.emit_error(
                        CoreError::navigation_unavailable("Can't refresh: no current directory"),
                        session,
                        request,
                    )
                    .await;
                    return;
                };
                state.listing_request = Some(request);
                send_or_warn(
                    &self.scanner_tx,
                    ScanCommand::RefreshLocation {
                        view,
                        location,
                        session,
                        pipeline: state.pipeline_config.clone(),
                        load: DirectoryLoadOptions::default(),
                        request,
                    },
                    "trigger location refresh",
                );
            }
            NavCommand::SetPipeline {
                session,
                config,
                view,
            } => {
                let key = (session, view);
                self.sessions.entry(key).or_default().pipeline_config = config;
                self.emit_snapshot(key).await;
            }
            NavCommand::SetSelected {
                session,
                locations,
                view,
            } => {
                let key = (session, view);
                let state = self.sessions.entry(key).or_default();
                for location in locations {
                    if let Ok(resolved) = self.register.resolve_location_ref(&location) {
                        let normalized = LocationRef::from(&resolved);
                        state.selected.insert(normalized.identity(), normalized);
                    }
                }
                self.emit_snapshot(key).await;
            }
            NavCommand::GetState(session, view) => {
                let key = (session, view);
                self.sessions.entry(key).or_default();
                self.emit_snapshot(key).await;
            }
            NavCommand::Invalidate(location_ref) => {
                let Ok(location) = self.register.resolve_location_ref(&location_ref) else {
                    return;
                };
                let location_id = location.id();
                for (&key, state) in &mut self.sessions {
                    state.current_invalidated |= state
                        .current_location()
                        .is_some_and(|current| current.identity() == location_id);
                    // Refresh only the location the view keeps, so an outgoing refresh cannot
                    // invalidate the incoming listing's paging cursor.
                    if let Some(pending) = &mut state.pending {
                        pending.invalidated |= pending.location.identity() == location_id;
                    } else {
                        Self::refresh_invalidated(&self.scanner_tx, key, state);
                    }
                }
            }
            NavCommand::CloseView(key, done) => {
                self.sessions.remove(&key);
                send_or_warn(&done, Ok(()), "navigator view cleanup");
            }
            NavCommand::Close(session, done) => {
                self.sessions.retain(|(owner, _), _| *owner != session);
                send_or_warn(&done, Ok(()), "navigator Session cleanup");
            }
            NavCommand::RemoveSession(session) => {
                self.sessions.retain(|(owner, _), _| *owner != session);
            }
        }
    }
}

impl Actor for Navigator {
    async fn run(mut self) {
        loop {
            tokio::select! {
                biased;
                command = self.commands.recv_async() => match command {
                    Ok(command) => self.handle_command(command).await,
                    Err(_) => break,
                },
                Ok(result) = self.incoming_results.recv_async() => self.finish_navigation(result).await,
            }
        }
    }

    fn name(&self) -> &'static str {
        "navigator"
    }
}
