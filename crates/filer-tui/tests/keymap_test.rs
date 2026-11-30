use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use filer_tui::model::Message;
use filer_tui::utils::{keymap, terminal_message};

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

#[test]
fn a_key_event_goes_through_the_keymap() {
    let event = Event::Key(press(KeyCode::Char('q')));

    assert!(matches!(terminal_message(event), Some(Message::Quit)));
}

#[test]
fn resize_becomes_a_message_so_the_screen_redraws() {
    assert!(matches!(
        terminal_message(Event::Resize(120, 40)),
        Some(Message::Resize {
            width: 120,
            height: 40
        })
    ));
}

#[test]
fn mouse_and_focus_events_do_nothing() {
    let click = Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 1,
        row: 1,
        modifiers: KeyModifiers::NONE,
    });

    assert!(terminal_message(click).is_none());
    assert!(terminal_message(Event::FocusGained).is_none());
}

#[test]
fn vim_keys_and_arrows_move_the_cursor() {
    for (code, expected) in [
        (KeyCode::Char('j'), "down"),
        (KeyCode::Down, "down"),
        (KeyCode::Char('k'), "up"),
        (KeyCode::Up, "up"),
        (KeyCode::Home, "first"),
        (KeyCode::End, "last"),
        (KeyCode::PageDown, "page down"),
        (KeyCode::PageUp, "page up"),
    ] {
        let actual = match keymap(press(code)) {
            Some(Message::CursorDown) => "down",
            Some(Message::CursorUp) => "up",
            Some(Message::CursorFirst) => "first",
            Some(Message::CursorLast) => "last",
            Some(Message::PageDown) => "page down",
            Some(Message::PageUp) => "page up",
            _ => "nothing",
        };
        assert_eq!(actual, expected, "{code:?}");
    }
}

#[test]
fn g_jumps_to_the_top_and_shift_g_to_the_bottom() {
    assert!(matches!(
        keymap(press(KeyCode::Char('g'))),
        Some(Message::CursorFirst)
    ));
    assert!(matches!(
        keymap(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::SHIFT)),
        Some(Message::CursorLast)
    ));
}
