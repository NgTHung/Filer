mod support;

use filer_tui::model::{Message, Model};
use filer_tui::update::update;
use filer_tui::view::{CURSOR_MARKER, truncate_to_width};

use support::{
    browsing, dir, file, numbered, opened, partial_page, render, resize, uncorrelated_error,
};

/// Renders at the size the model was told about, as the runtime does.
fn screen(model: &mut Model, width: u16, height: u16) -> Vec<String> {
    resize(model, width, height);
    render(model, width, height)
}

fn cursor_rows(lines: &[String]) -> Vec<&String> {
    lines
        .iter()
        .filter(|line| line.trim_start().starts_with(CURSOR_MARKER.trim_end()))
        .collect()
}

fn status_line(lines: &[String]) -> String {
    lines
        .last()
        .map(|line| line.to_lowercase())
        .unwrap_or_default()
}

#[test]
fn the_first_line_shows_the_folder_path() {
    let mut model = browsing(&[file("a.txt")], 10);

    let lines = screen(&mut model, 40, 10);

    assert!(lines[0].contains("/test"), "path line was {:?}", lines[0]);
}

#[test]
fn folders_end_with_a_slash_and_files_do_not() {
    let mut model = browsing(&[dir("src"), file("a.txt")], 10);

    let text = screen(&mut model, 40, 10).join("\n");

    assert!(text.contains("src/"));
    assert!(text.contains("a.txt"));
    assert!(!text.contains("a.txt/"));
}

#[test]
fn exactly_one_row_carries_the_cursor_marker() {
    let mut model = browsing(&numbered(0, 5), 10);
    update(&mut model, Message::CursorDown);

    let lines = screen(&mut model, 40, 10);
    let rows = cursor_rows(&lines);

    assert_eq!(rows.len(), 1, "cursor rows: {rows:?}");
    assert!(rows[0].contains("f001"));
}

#[test]
fn only_the_visible_range_is_drawn() {
    let mut model = browsing(&numbered(0, 30), 12);
    update(&mut model, Message::CursorLast);

    let text = screen(&mut model, 40, 12).join("\n");

    assert!(text.contains("f029"));
    assert!(!text.contains("f000"));
}

#[test]
fn the_status_line_shows_key_hints() {
    let mut model = browsing(&numbered(0, 3), 10);

    let lines = screen(&mut model, 60, 10);

    assert!(status_line(&lines).contains("quit"));
}

#[test]
fn the_status_line_shows_the_position_in_a_complete_listing() {
    let mut model = browsing(&numbered(0, 3), 10);
    update(&mut model, Message::CursorDown);

    let lines = screen(&mut model, 60, 10);

    assert!(status_line(&lines).contains("2/3"));
}

#[test]
fn a_partial_listing_is_reported_as_partial() {
    let (mut model, _) = opened(|request| partial_page(request, &numbered(0, 256)), 10);

    let status = status_line(&screen(&mut model, 60, 10));

    assert!(status.contains("1/256+"), "status was {status:?}");
}

#[test]
fn the_status_line_says_when_the_folder_is_loading() {
    let mut model = Model::default();

    let lines = screen(&mut model, 60, 10);

    assert!(status_line(&lines).contains("loading"));
}

#[test]
fn a_notice_replaces_the_hints_on_the_status_line() {
    let mut model = browsing(&numbered(0, 3), 10);
    update(&mut model, support::core(uncorrelated_error()));

    let lines = screen(&mut model, 60, 10);

    assert!(status_line(&lines).contains("permission denied"));
}

#[test]
fn an_empty_folder_says_so() {
    let mut model = browsing(&[], 10);

    let text = screen(&mut model, 40, 10).join("\n").to_lowercase();

    assert!(text.contains("empty"));
    assert!(cursor_rows(&screen(&mut model, 40, 10)).is_empty());
}

#[test]
fn a_long_name_is_cut_with_an_ellipsis_on_a_narrow_terminal() {
    let mut model = browsing(&[file("a-very-long-file-name.txt")], 10);

    let lines = screen(&mut model, 16, 10);
    let rows = cursor_rows(&lines);

    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains('…'), "row was {:?}", rows[0]);
}

#[test]
fn a_cut_folder_name_keeps_its_slash() {
    let mut model = browsing(&[dir("a-very-long-folder-name")], 10);

    let lines = screen(&mut model, 16, 10);
    let rows = cursor_rows(&lines);

    assert_eq!(rows.len(), 1);
    assert!(rows[0].trim_end().ends_with("…/"), "row was {:?}", rows[0]);
}

#[test]
fn unicode_names_render_whole_when_they_fit() {
    let mut model = browsing(&[file("tài liệu.md"), file("日本語.txt")], 10);

    let text = screen(&mut model, 40, 10).join("\n");

    assert!(text.contains("tài liệu.md"));
    assert!(text.contains("日本語.txt"));
}

#[test]
fn truncation_leaves_short_text_alone() {
    assert_eq!(truncate_to_width("abc", 5), "abc");
    assert_eq!(truncate_to_width("abcde", 5), "abcde");
}

#[test]
fn truncation_counts_display_width_not_characters() {
    // Each CJK character is two columns wide, so five columns fit two of them and the ellipsis.
    assert_eq!(truncate_to_width("日本語", 5), "日本…");
    assert_eq!(truncate_to_width("日本語", 4), "日…");
    assert_eq!(truncate_to_width("tài liệu.md", 6), "tài l…");
}

#[test]
fn truncation_to_one_column_leaves_only_the_ellipsis() {
    assert_eq!(truncate_to_width("abc", 1), "…");
    assert_eq!(truncate_to_width("日本", 1), "…");
}
