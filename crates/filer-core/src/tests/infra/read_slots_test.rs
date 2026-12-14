use std::future::Future;
use std::task::{Context, Waker};
use std::time::Duration;

use crate::actors::read_slots::{ReadKind, ReadSlots};
use crate::model::session::SessionId;
use crate::{CoreError, ErrorCode, Event, RequestId, ViewId};

#[test]
fn a_refresh_waits_for_its_own_foreground_slot() {
    let slots = ReadSlots::default();
    let session = SessionId::new();
    let view = ViewId(1);
    let arm = |view| {
        slots.arm(
            session,
            view,
            ReadKind::Primary,
            RequestId::new(),
            Default::default(),
        )
    };
    let foreground = arm(view);
    let other = arm(ViewId(2));

    let finished = slots.after_primary(session, view).unwrap();
    let mut finished = std::pin::pin!(finished);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(finished.as_mut().poll(&mut cx).is_pending());
    drop(other);
    assert!(finished.as_mut().poll(&mut cx).is_pending());
    drop(foreground);
    assert!(finished.as_mut().poll(&mut cx).is_ready());
}

#[tokio::test]
async fn cancellation_cannot_replace_a_result_waiting_for_event_capacity() {
    let slots = ReadSlots::default();
    let session = SessionId::new();
    let request = RequestId::new();
    let slot = slots.arm(
        session,
        ViewId(1),
        ReadKind::Primary,
        request,
        Default::default(),
    );
    let (sender, receiver) = flume::bounded(0);
    let events = sender.into();
    let result =
        Event::from_request_error(CoreError::timed_out("provider timed out"), session, request);
    let mut finish = std::pin::pin!(slot.finish(&events, result, "test read result"));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(finish.as_mut().poll(&mut cx).is_pending());

    let (published, event) = tokio::time::timeout(Duration::from_secs(3), async {
        slot.finish_cancelled(&events).await;
        tokio::join!(finish, receiver.recv_async())
    })
    .await
    .unwrap();
    assert!(published);
    assert!(
        matches!(event.unwrap(), Event::Error { code: ErrorCode::TimedOut, session: owner, request: Some(actual), .. } if owner == session && actual == request)
    );
    assert!(receiver.is_empty());
}
