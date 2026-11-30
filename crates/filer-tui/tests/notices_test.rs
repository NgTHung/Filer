use filer_core::ErrorCode;
use filer_tui::model::Noticies;

fn push(notices: &mut Noticies, message: &str) -> u64 {
    notices.push(ErrorCode::PermissionDenied, message.to_string())
}

#[test]
fn the_oldest_notice_is_shown_first() {
    let mut notices = Noticies::default();
    push(&mut notices, "first");
    push(&mut notices, "second");

    assert_eq!(notices.current().map(|n| n.message.as_str()), Some("first"));
}

#[test]
fn every_notice_gets_a_distinct_id() {
    let mut notices = Noticies::default();
    let first = push(&mut notices, "first");
    let second = push(&mut notices, "second");

    assert_ne!(first, second);
}

#[test]
fn dismissing_by_id_leaves_the_others() {
    let mut notices = Noticies::default();
    let first = push(&mut notices, "first");
    push(&mut notices, "second");

    notices.dismiss(first);

    assert_eq!(
        notices.current().map(|n| n.message.as_str()),
        Some("second")
    );
}

#[test]
fn dismissing_an_unknown_id_changes_nothing() {
    let mut notices = Noticies::default();
    let first = push(&mut notices, "first");

    notices.dismiss(first + 100);

    assert_eq!(notices.current().map(|n| n.id), Some(first));
}

#[test]
fn a_full_queue_drops_the_oldest_notice() {
    let mut notices = Noticies::default();
    for index in 0..=Noticies::CAPACITY {
        push(&mut notices, &format!("notice {index}"));
    }

    assert_eq!(
        notices.current().map(|n| n.message.as_str()),
        Some("notice 1")
    );
}
