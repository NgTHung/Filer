use std::future::Future;
use std::task::{Context, Waker};

use crate::ViewId;
use crate::actors::read_slots::{ReadKind, ReadSlots};
use crate::model::session::SessionId;

#[test]
fn a_refresh_waits_for_its_own_foreground_slot() {
    let slots = ReadSlots::default();
    let session = SessionId::new();
    let view = ViewId(1);
    let foreground = slots.arm(session, view, ReadKind::Primary);
    let other = slots.arm(session, ViewId(2), ReadKind::Primary);

    let finished = slots.after_primary(session, view).unwrap();
    let mut finished = std::pin::pin!(finished);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(finished.as_mut().poll(&mut cx).is_pending());
    drop(other);
    assert!(finished.as_mut().poll(&mut cx).is_pending());
    drop(foreground);
    assert!(finished.as_mut().poll(&mut cx).is_ready());
}
