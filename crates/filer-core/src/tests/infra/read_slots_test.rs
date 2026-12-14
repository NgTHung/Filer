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

#[tokio::test]
async fn a_panic_after_delivery_cannot_add_a_second_terminal() {
    let work = crate::actors::WorkTracker::new();
    let session = SessionId::new();
    let request = RequestId::new();
    let slot = ReadSlots::default().arm(
        session,
        ViewId(1),
        ReadKind::Primary,
        request,
        Default::default(),
    );
    let (sender, receiver) = flume::unbounded();
    slot.spawn(&work, &sender.into(), |slot, events| async move {
        let result =
            Event::from_request_error(CoreError::timed_out("provider timed out"), session, request);
        slot.finish(&events, result, "test read result").await;
        panic!("after delivery");
    })
    .await;
    let event = tokio::time::timeout(Duration::from_secs(3), receiver.recv_async())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        event,
        Event::Error {
            code: ErrorCode::TimedOut,
            ..
        }
    ));
    assert_eq!(
        work.shutdown().await.unwrap_err().code(),
        ErrorCode::ActorFailed
    );
    assert!(
        !slot.cancel().is_cancelled(),
        "shutdown retained a failed worker"
    );
    assert!(receiver.is_empty());
}

#[tokio::test]
async fn a_read_refused_during_session_close_is_cancelled_once() {
    use crate::api::session_manager::SessionManager;
    use crate::model::registry::NodeRegistry;

    let work = crate::actors::WorkTracker::new();
    let (sender, receiver) = flume::unbounded();
    let sessions = SessionManager::new(NodeRegistry::new());
    let session = sessions.create_session(sender.clone());
    sessions.begin_close(session).unwrap();
    work.set_sessions(sessions);
    let request = RequestId::new();
    let slot = ReadSlots::default().arm(
        session,
        ViewId(1),
        ReadKind::Primary,
        request,
        Default::default(),
    );
    slot.spawn(&work, &sender.into(), |_, _| async {
        panic!("refused read ran")
    })
    .await;
    let event = receiver.try_recv().unwrap();
    assert!(
        matches!(event, Event::Error { code: ErrorCode::Cancelled, session: owner, request: Some(actual), .. } if owner == session && actual == request)
    );
    assert!(receiver.is_empty());
}
