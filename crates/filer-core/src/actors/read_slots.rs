//! # Read slots
//!
//! Each actor owns its slots so replacing a read can stop only work that
//! produces the same view result. A worker holds its slot through publication;
//! dropping it also clears cancelled work when Session closure drops the future.
//!
//! ```
//! use filer_core::{Command, LocationRef, RequestId, ViewId};
//! use filer_core::model::session::SessionId;
//!
//! let request = Command::Navigate {
//!     location: LocationRef::local("/tmp"),
//!     session: SessionId::DEFAULT,
//!     request: RequestId::new(),
//! }.in_view(ViewId(1));
//! assert_eq!(request.key(), "navigate");
//! ```

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::oneshot;

use crate::actors::cancel::CancellationToken;
use crate::api::event_sink::EventSink;
use crate::model::session::SessionId;
use crate::utils::channel::send_or_warn_async;
use crate::{Event, RequestId, ViewId};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ReadKind {
    Primary,
    Continuation(RequestId),
    Metadata(RequestId),
    ExtendedMetadata(RequestId),
    WatchRefresh,
}

type ReadKey = (ViewId, ReadKind);
type Sessions = HashMap<SessionId, HashMap<ReadKey, ActiveRead>>;

struct ActiveRead {
    cancel: CancellationToken,
    finished: Option<oneshot::Sender<()>>,
}

#[derive(Clone, Default)]
pub(crate) struct ReadSlots(Arc<Mutex<Sessions>>);

pub(crate) struct ReadSlot {
    slots: ReadSlots,
    session: SessionId,
    key: ReadKey,
    pub(crate) cancel: CancellationToken,
}

impl ReadSlots {
    pub(crate) fn arm(&self, session: SessionId, view: ViewId, kind: ReadKind) -> ReadSlot {
        let key = (view, kind);
        let cancel = CancellationToken::new();
        let active = ActiveRead {
            cancel: cancel.clone(),
            finished: None,
        };
        if let Some(old) = self.lock().entry(session).or_default().insert(key, active) {
            old.cancel.cancel();
        }
        ReadSlot {
            slots: self.clone(),
            session,
            key,
            cancel,
        }
    }

    /// Watch refreshes wait for the foreground page before reading again.
    pub(crate) fn after_primary(
        &self,
        session: SessionId,
        view: ViewId,
    ) -> Option<oneshot::Receiver<()>> {
        let mut sessions = self.lock();
        let active = sessions
            .get_mut(&session)?
            .get_mut(&(view, ReadKind::Primary))?;
        let (done, finished) = oneshot::channel();
        active.finished = Some(done);
        Some(finished)
    }

    pub(crate) fn cancel_kind(&self, session: SessionId, view: ViewId, kind: ReadKind) {
        if let Some(active) = self
            .lock()
            .get(&session)
            .and_then(|views| views.get(&(view, kind)))
        {
            active.cancel.cancel();
        }
    }

    pub(crate) fn cancel(&self, session: SessionId, view: Option<ViewId>) {
        if let Some(reads) = self.lock().get(&session) {
            for ((active_view, _), active) in reads {
                if view.is_none_or(|view| view == *active_view) {
                    active.cancel.cancel();
                }
            }
        }
    }

    pub(crate) fn cancel_all(&self) {
        for reads in self.lock().values() {
            for active in reads.values() {
                active.cancel.cancel();
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Sessions> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl ReadSlot {
    pub(crate) fn is_current(&self) -> bool {
        !self.cancel.is_cancelled()
    }

    pub(crate) async fn send(&self, events: &EventSink, event: Event, context: &'static str) {
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => {}
            _ = send_or_warn_async(events, event, context) => {}
        }
    }

    pub(crate) fn is_latest(&self) -> bool {
        self.slots
            .lock()
            .get(&self.session)
            .and_then(|reads| reads.get(&self.key))
            .is_some_and(|active| active.cancel.same_instance(&self.cancel))
    }
}

impl Drop for ReadSlot {
    fn drop(&mut self) {
        let mut sessions = self.slots.lock();
        if let Some(reads) = sessions.get_mut(&self.session) {
            if reads
                .get(&self.key)
                .is_some_and(|active| active.cancel.same_instance(&self.cancel))
            {
                reads.remove(&self.key);
            }
            if reads.is_empty() {
                sessions.remove(&self.session);
            }
        }
    }
}
