//! # Read slots
//!
//! Each actor owns its slots so replacing a read can stop only work that
//! produces the same view result. The worker holds its slot until it publishes
//! its terminal event. The slot commits one event before awaiting queue
//! capacity so cancellation and backpressure cannot cause a second result.
//!
//! Scopes can be replaceable by purpose or independent of one another. A
//! waiting refresh observes the foreground slot leaving, so its provider
//! listing can start even if the foreground request ends in an error.
//!
//! ```
//! use filer_core::{Command, ViewId};
//! use filer_core::model::session::SessionId;
//! let cancel = Command::CancelScan { session: SessionId::DEFAULT }.in_view(ViewId(2));
//! assert!(matches!(cancel, Command::InView { view: ViewId(2), .. }));
//! ```

use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Poll;

use rapidhash::RapidHashMap;
use tokio::sync::oneshot;

use crate::actors::WorkTracker;
use crate::actors::cancel::CancellationToken;
use crate::api::event_sink::EventSink;
use crate::model::session::SessionId;
use crate::utils::channel::send_or_warn_async;
use crate::{CoreError, ErrorCode, Event, RequestId, ViewId};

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

#[derive(Clone)]
pub(crate) struct ReadSlot(Arc<ReadState>);

struct ReadState {
    slots: ReadSlots,
    key: ReadKey,
    cancel: CancellationToken,
    request: RequestId,
    settled: AtomicBool,
}

impl ReadSlots {
    pub(crate) fn arm(
        &self,
        session: SessionId,
        view: ViewId,
        kind: ReadKind,
        request: RequestId,
        cancel: CancellationToken,
    ) -> ReadSlot {
        let key = (session, view, kind);
        let active = ActiveRead {
            cancel: cancel.clone(),
            finished: None,
        };
        if let Some(old) = self.lock().insert(key, active) {
            old.cancel.cancel();
        }
        ReadSlot(Arc::new(ReadState {
            slots: self.clone(),
            key,
            cancel,
            request,
            settled: AtomicBool::new(false),
        }))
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
    pub(crate) fn cancel(&self) -> &CancellationToken {
        &self.0.cancel
    }

    pub(crate) fn is_current(&self) -> bool {
        !self.cancel().is_cancelled()
    }

    pub(crate) async fn spawn<F>(
        &self,
        work: &WorkTracker,
        events: &EventSink,
        run: impl FnOnce(ReadSlot, EventSink) -> F,
    ) where
        F: Future<Output = ()> + Send + 'static,
    {
        let slot = self.clone();
        let sink = events.clone();
        let future = run(slot.clone(), sink.clone());
        if !work.spawn_read(self.0.key.0, self.cancel().clone(), async move {
            let outcome = run_worker(future).await;
            if let Err(panic) = outcome {
                let error = CoreError::actor("read worker", "Read worker panicked");
                let event = Event::from_request_error(error, slot.0.key.0, slot.0.request);
                slot.finish(&sink, event, "read worker panic").await;
                // Preserve the original shutdown diagnostic after settling the client request.
                resume_unwind(panic);
            }
            slot.settle(&sink, None, "settle read worker").await;
        }) {
            self.finish_cancelled(events).await;
        }
    }

    pub(crate) async fn send_partial(
        &self,
        events: &EventSink,
        event: Event,
        context: &'static str,
    ) {
        tokio::select! {
            biased;
            _ = self.cancel().cancelled() => {}
            _ = send_or_warn_async(events, event, context) => {}
        }
    }

    pub(crate) async fn finish(
        &self,
        events: &EventSink,
        event: Event,
        context: &'static str,
    ) -> bool {
        self.settle(events, Some(event), context).await
    }

    pub(crate) async fn finish_cancelled(&self, events: &EventSink) {
        self.cancel().cancel();
        self.settle(events, None, "emit read cancellation").await;
    }

    pub(crate) fn cancelled_event(&self) -> Event {
        Event::from_request_error(CoreError::cancelled(), self.0.key.0, self.0.request)
    }

    async fn settle(
        &self,
        events: &EventSink,
        event: Option<Event>,
        context: &'static str,
    ) -> bool {
        if self.0.settled.swap(true, Ordering::AcqRel) {
            return false;
        }
        let (event, completed) = match event {
            Some(event) if self.is_current() => (event, true),
            _ if !self.is_current() => (self.cancelled_event(), false),
            _ => (
                Event::from_request_error(
                    CoreError::actor("read worker", "Read ended without producing a result"),
                    self.0.key.0,
                    self.0.request,
                ),
                false,
            ),
        };
        // A watch refresh has no client waiting on its Core-generated request ID.
        if self.0.key.2 == ReadKind::WatchRefresh
            && matches!(
                event,
                Event::Error {
                    code: ErrorCode::Cancelled,
                    ..
                }
            )
        {
            return false;
        }
        match events.send_async(event).await {
            Ok(()) => completed,
            Err(error) => {
                tracing::warn!(%error, context, request = %self.0.request, "read event delivery failed");
                false
            }
        }
    }

    pub(crate) fn is_latest(&self) -> bool {
        self.0
            .slots
            .lock()
            .get(&self.0.key)
            .is_some_and(|active| active.cancel.same_instance(self.cancel()))
    }
}

async fn run_worker(future: impl Future<Output = ()>) -> std::thread::Result<()> {
    tokio::pin!(future);
    // A panicking future is discarded without polling it again.
    poll_fn(
        |cx| match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(poll) => poll.map(Ok),
            Err(panic) => Poll::Ready(Err(panic)),
        },
    )
    .await
}

impl Drop for ReadState {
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
