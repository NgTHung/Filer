//! # Read slots
//!
//! Each actor owns its slots so replacing a read can stop only work that
//! produces the same view result. The worker holds its slot until it publishes
//! its result or Session closure drops its future.
//!
//! Scopes can be replaceable by purpose or independent of one another. A
//! waiting refresh observes the foreground slot leaving, so its provider
//! listing can start even if the foreground request ends in an error.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rapidhash::RapidHashMap;
use tokio::sync::oneshot;

use crate::actors::cancel::CancellationToken;
use crate::api::event_sink::EventSink;
use crate::model::session::SessionId;
use crate::utils::channel::send_or_warn_async;
use crate::{Event, ViewId};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ReadKind {
    Primary,
    Metadata,
    ExtendedMetadata,
    Independent(u64),
    WatchRefresh,
}

impl ReadKind {
    /// Give independent work a slot even when callers reuse a correlation ID.
    pub(crate) fn independent() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self::Independent(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

type ReadKey = (SessionId, ViewId, ReadKind);
type Slots = RapidHashMap<ReadKey, ActiveRead>;

struct ActiveRead {
    cancel: CancellationToken,
    finished: Option<oneshot::Sender<()>>,
}

#[derive(Clone, Default)]
pub(crate) struct ReadSlots(Arc<Mutex<Slots>>);

pub(crate) struct ReadSlot {
    slots: ReadSlots,
    key: ReadKey,
    pub(crate) cancel: CancellationToken,
}

impl ReadSlots {
    pub(crate) fn arm(&self, session: SessionId, view: ViewId, kind: ReadKind) -> ReadSlot {
        let key = (session, view, kind);
        let cancel = CancellationToken::new();
        let active = ActiveRead {
            cancel: cancel.clone(),
            finished: None,
        };
        if let Some(old) = self.lock().insert(key, active) {
            old.cancel.cancel();
        }
        ReadSlot {
            slots: self.clone(),
            key,
            cancel,
        }
    }

    /// Release a waiting refresh when the foreground read leaves its slot,
    /// including when the foreground read fails.
    pub(crate) fn after_primary(
        &self,
        session: SessionId,
        view: ViewId,
    ) -> Option<oneshot::Receiver<()>> {
        let mut slots = self.lock();
        let active = slots.get_mut(&(session, view, ReadKind::Primary))?;
        let (done, finished) = oneshot::channel();
        active.finished = Some(done);
        Some(finished)
    }

    pub(crate) fn cancel_kind(&self, session: SessionId, view: ViewId, kind: ReadKind) {
        if let Some(active) = self.lock().get(&(session, view, kind)) {
            active.cancel.cancel();
        }
    }

    pub(crate) fn cancel(&self, session: SessionId, view: Option<ViewId>) {
        for (&(owner, active_view, _), active) in self.lock().iter() {
            if owner == session && view.is_none_or(|view| view == active_view) {
                active.cancel.cancel();
            }
        }
    }

    pub(crate) fn close_view(&self, session: SessionId, view: ViewId) {
        self.lock().retain(|&(owner, active_view, _), slot| {
            let keep = owner != session || active_view != view;
            if !keep {
                slot.cancel.cancel();
            }
            keep
        });
    }

    pub(crate) fn cancel_all(&self) {
        for active in self.lock().values() {
            active.cancel.cancel();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Slots> {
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
            .get(&self.key)
            .is_some_and(|active| active.cancel.same_instance(&self.cancel))
    }
}

impl Drop for ReadSlot {
    fn drop(&mut self) {
        let mut slots = self.slots.lock();
        if slots
            .get(&self.key)
            .is_some_and(|active| active.cancel.same_instance(&self.cancel))
        {
            slots.remove(&self.key);
        }
    }
}
