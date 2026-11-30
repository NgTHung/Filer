use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use filer_tui::model::Message;
use filer_tui::utils::keymap;

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn q_in_either_case_quits() {
    assert!(matches!(
        keymap(press(KeyCode::Char('q'))),
        Some(Message::Quit)
    ));
    assert!(matches!(
        keymap(KeyEvent::new(KeyCode::Char('Q'), KeyModifiers::SHIFT)),
        Some(Message::Quit)
    ));
}

#[test]
fn esc_dismisses_the_current_notice() {
    assert!(matches!(
        keymap(press(KeyCode::Esc)),
        Some(Message::DismissNotice)
    ));
}

#[test]
fn key_release_does_nothing() {
    let release = KeyEvent::new_with_kind_and_state(
        KeyCode::Char('q'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
        KeyEventState::NONE,
    );
    assert!(keymap(release).is_none());
}

#[test]
fn unmapped_keys_do_nothing() {
    assert!(keymap(press(KeyCode::Char('z'))).is_none());
    assert!(keymap(press(KeyCode::F(5))).is_none());
}
