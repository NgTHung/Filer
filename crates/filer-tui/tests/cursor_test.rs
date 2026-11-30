mod support;

use filer_core::RequestId;
use filer_tui::model::{Message, Model};
use filer_tui::update::update;

use support::{browsing, core, file, numbered, page_loaded, resize};

fn cursor_name(model: &Model) -> Option<&str> {
    model.cursor().map(|entry| entry.name.as_str())
}

fn cursor_is_visible(model: &Model) -> bool {
    let Some(cursor) = model.cursor() else {
        return false;
    };
    model
        .visible_entries()
        .iter()
        .any(|entry| entry.location == cursor.location)
}

fn press(model: &mut Model, message: Message, times: usize) {
    for _ in 0..times {
        update(model, message.clone());
    }
}

#[test]
fn the_cursor_starts_on_the_first_entry() {
    let model = browsing(&numbered(0, 3), 24);

    assert_eq!(cursor_name(&model), Some("f000"));
    assert_eq!(model.scroll_offset(), 0);
}

#[test]
fn down_and_up_move_one_entry() {
    let mut model = browsing(&numbered(0, 3), 24);

    update(&mut model, Message::CursorDown);
    assert_eq!(cursor_name(&model), Some("f001"));

    update(&mut model, Message::CursorUp);
    assert_eq!(cursor_name(&model), Some("f000"));
}

#[test]
fn the_cursor_stops_at_both_ends() {
    let mut model = browsing(&numbered(0, 3), 24);

    update(&mut model, Message::CursorUp);
    assert_eq!(cursor_name(&model), Some("f000"));

    press(&mut model, Message::CursorDown, 10);
    assert_eq!(cursor_name(&model), Some("f002"));
}

#[test]
fn first_and_last_jump_to_the_ends() {
    let mut model = browsing(&numbered(0, 30), 12);

    update(&mut model, Message::CursorLast);
    assert_eq!(cursor_name(&model), Some("f029"));

    update(&mut model, Message::CursorFirst);
    assert_eq!(cursor_name(&model), Some("f000"));
    assert_eq!(model.scroll_offset(), 0);
}

#[test]
fn moving_down_scrolls_to_keep_the_cursor_visible() {
    let mut model = browsing(&numbered(0, 30), 12);
    let rows = model.visible_entries().len();
    assert!(
        rows > 0 && rows < 30,
        "a 12 row terminal shows part of 30 rows"
    );

    for _ in 0..29 {
        update(&mut model, Message::CursorDown);
        assert!(cursor_is_visible(&model), "cursor left the screen");
    }

    assert!(model.scroll_offset() > 0);
    assert_eq!(
        model.visible_entries().last().map(|e| e.name.as_str()),
        Some("f029")
    );
}

#[test]
fn moving_back_up_scrolls_back() {
    let mut model = browsing(&numbered(0, 30), 12);
    update(&mut model, Message::CursorLast);

    for _ in 0..29 {
        update(&mut model, Message::CursorUp);
        assert!(cursor_is_visible(&model), "cursor left the screen");
    }

    assert_eq!(model.scroll_offset(), 0);
}

#[test]
fn page_down_and_up_move_by_a_screen() {
    let mut model = browsing(&numbered(0, 30), 12);
    let rows = model.visible_entries().len();

    update(&mut model, Message::PageDown);
    assert_eq!(cursor_name(&model), Some(format!("f{rows:03}").as_str()));
    assert!(cursor_is_visible(&model));

    update(&mut model, Message::PageUp);
    assert_eq!(cursor_name(&model), Some("f000"));
    assert!(cursor_is_visible(&model));
}

#[test]
fn paging_stops_at_both_ends() {
    let mut model = browsing(&numbered(0, 30), 12);

    update(&mut model, Message::PageUp);
    assert_eq!(cursor_name(&model), Some("f000"));

    press(&mut model, Message::PageDown, 10);
    assert_eq!(cursor_name(&model), Some("f029"));
}

#[test]
fn shrinking_the_terminal_keeps_the_cursor_visible() {
    let mut model = browsing(&numbered(0, 30), 40);
    press(&mut model, Message::CursorDown, 25);

    resize(&mut model, 80, 12);

    assert_eq!(cursor_name(&model), Some("f025"));
    assert!(cursor_is_visible(&model));
}

#[test]
fn growing_the_terminal_shows_more_rows() {
    let mut model = browsing(&numbered(0, 30), 12);
    let small = model.visible_entries().len();

    resize(&mut model, 80, 24);

    assert!(model.visible_entries().len() > small);
    assert!(cursor_is_visible(&model));
}

#[test]
fn resize_returns_no_effects_for_a_complete_listing() {
    let mut model = browsing(&numbered(0, 30), 12);

    assert!(resize(&mut model, 80, 24).is_empty());
}

#[test]
fn rows_stay_in_the_order_core_sent() {
    let model = browsing(&[file("b"), file("c"), file("a")], 24);

    let names: Vec<&str> = model
        .visible_entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["b", "c", "a"]);
}

#[test]
fn moving_before_the_first_page_does_nothing() {
    let mut model = Model::default();
    resize(&mut model, 80, 24);

    for message in [
        Message::CursorDown,
        Message::CursorUp,
        Message::CursorLast,
        Message::PageDown,
    ] {
        assert!(update(&mut model, message).is_empty());
    }
    assert!(model.cursor().is_none());
}

#[test]
fn an_empty_folder_has_no_cursor() {
    let mut model = browsing(&[], 24);

    update(&mut model, Message::CursorDown);
    update(&mut model, Message::CursorLast);

    assert!(model.cursor().is_none());
    assert!(model.visible_entries().is_empty());
}

#[test]
fn a_new_listing_puts_the_cursor_on_its_first_entry() {
    let mut model = browsing(&numbered(0, 30), 12);
    update(&mut model, Message::CursorLast);
    let next = RequestId::new();
    model.pending = Some(next);

    update(&mut model, core(page_loaded(next, &[file("x"), file("y")])));

    assert_eq!(cursor_name(&model), Some("x"));
    assert_eq!(model.scroll_offset(), 0);
}
