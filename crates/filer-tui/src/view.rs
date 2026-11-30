//! # View
//!
//! Draws the model as one path line, the visible entries, and one status line.
//! The view only reads the model: `update` has already settled the cursor and
//! scroll offset, so drawing touches the visible rows and nothing else, which
//! keeps a frame cheap however long the folder is.
//!
//! Names are cut by terminal display width rather than by character count,
//! because CJK characters take two columns and combining marks take none.
//!
//! ```
//! use filer_tui::view::truncate_to_width;
//!
//! assert_eq!(truncate_to_width("日本語", 5), "日本…");
//! ```

use std::borrow::Cow;

use filer_core::NodeEntry;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::layout;
use crate::model::{Continuation, DirectoryListing, LoadedListing, Model};

/// Marks the cursor row in text, so it stays visible without color.
pub const CURSOR_MARKER: &str = "> ";
const ROW_INDENT: &str = "  ";
const ELLIPSIS: &str = "…";
const LIST_HINTS: &str = "q quit  j/k move  g/G ends";
const QUIT_HINT: &str = "q quit";

pub fn draw(model: &Model, frame: &mut Frame<'_>) {
    let [path, body, status] = layout::split(frame.area());

    frame.render_widget(path_line(model, path.width), path);
    match &model.listing {
        DirectoryListing::Loading => {}
        DirectoryListing::Loaded(listing) => draw_entries(model, listing, frame, body),
        DirectoryListing::Failed(message) => frame.render_widget(
            Paragraph::new(message.as_str())
                .red()
                .wrap(Wrap { trim: true }),
            body,
        ),
    }
    frame.render_widget(status_line(model), status);
}

/// Cuts `text` to at most `width` columns, ending it with `…` when cut.
pub fn truncate_to_width(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }
    let Some(budget) = width.checked_sub(ELLIPSIS.width()) else {
        return Cow::Borrowed("");
    };
    let kept = fitting_bytes(text.chars(), budget);
    Cow::Owned(format!("{}{ELLIPSIS}", &text[..kept]))
}

/// Cuts the start of `text` instead, because a path's last folder matters most.
fn truncate_start_to_width(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }
    let Some(budget) = width.checked_sub(ELLIPSIS.width()) else {
        return Cow::Borrowed("");
    };
    let kept = fitting_bytes(text.chars().rev(), budget);
    // A combining mark whose base was cut would attach to the ellipsis instead.
    let tail = text[text.len() - kept..].trim_start_matches(|c: char| c.width() == Some(0));
    Cow::Owned(format!("{ELLIPSIS}{tail}"))
}

/// Byte length of the leading `chars` that fit in `budget` columns.
fn fitting_bytes(chars: impl Iterator<Item = char>, budget: usize) -> usize {
    let mut used = 0;
    chars
        .take_while(|c| {
            used += c.width().unwrap_or(0);
            used <= budget
        })
        .map(char::len_utf8)
        .sum()
}

fn path_line(model: &Model, width: u16) -> Line<'_> {
    let location = match &model.listing {
        DirectoryListing::Loaded(listing) => Some(&listing.parent),
        DirectoryListing::Loading | DirectoryListing::Failed(_) => model.nav.current.as_ref(),
    };
    // An id-only reference carries no path to show.
    let Some(descriptor) = location.and_then(|location| location.descriptor()) else {
        return Line::default();
    };
    let path = truncate_start_to_width(&descriptor.display(), usize::from(width)).into_owned();
    Line::from(path).bold()
}

fn draw_entries(model: &Model, listing: &LoadedListing, frame: &mut Frame<'_>, area: Rect) {
    let visible = model.visible_entries();
    if visible.is_empty() {
        frame.render_widget(Line::from("empty folder").dim(), area);
        return;
    }
    let name_width = usize::from(area.width).saturating_sub(CURSOR_MARKER.width());
    let rows: Vec<Line<'_>> = visible
        .iter()
        .enumerate()
        .map(|(row, entry)| {
            let is_cursor = listing.scroll + row == listing.cursor;
            entry_line(entry, name_width, is_cursor)
        })
        .collect();
    frame.render_widget(Paragraph::new(rows), area);
}

fn entry_line(entry: &NodeEntry, width: usize, is_cursor: bool) -> Line<'_> {
    let name = if entry.is_dir() {
        // The slash is the folder marker, so it survives truncation.
        let cut = truncate_to_width(&entry.name, width.saturating_sub(1));
        Span::from(format!("{cut}/")).blue()
    } else {
        Span::from(truncate_to_width(&entry.name, width))
    };
    if is_cursor {
        Line::from(vec![Span::from(CURSOR_MARKER).bold(), name]).reversed()
    } else {
        Line::from(vec![Span::from(ROW_INDENT), name])
    }
}

fn status_line(model: &Model) -> Line<'_> {
    if let Some(notice) = model.notices.current() {
        return Line::from(vec![
            Span::from(notice.message.as_str()).yellow(),
            Span::from("  esc dismiss").dim(),
        ]);
    }
    let (state, hints) = match &model.listing {
        DirectoryListing::Loading => (Cow::Borrowed("loading…"), QUIT_HINT),
        DirectoryListing::Failed(_) => (Cow::Borrowed("error"), QUIT_HINT),
        DirectoryListing::Loaded(listing) if listing.entries.is_empty() => {
            (Cow::Borrowed("0 entries"), QUIT_HINT)
        }
        DirectoryListing::Loaded(listing) => (Cow::Owned(position(listing)), LIST_HINTS),
    };
    Line::from(vec![
        Span::from(state),
        Span::from("  "),
        Span::from(hints).dim(),
    ])
}

/// The cursor's place among the loaded rows, marked `+` while more remain.
fn position(listing: &LoadedListing) -> String {
    let at = listing.cursor + 1;
    let loaded = listing.entries.len();
    match listing.more {
        Continuation::Complete => format!("{at}/{loaded}"),
        Continuation::Available(_) => format!("{at}/{loaded}+"),
        Continuation::Requested(_) => format!("{at}/{loaded}+ loading more"),
        Continuation::Failed => format!("{at}/{loaded}+ incomplete"),
    }
}
