//! # Test support
//!
//! Builders for the core events and rows the TUI reacts to. Tests build events
//! directly instead of running a core, so every builder here produces plain data
//! with the same shape core sends.
//!
//! ```ignore
//! let event = support::page_loaded(RequestId::new(), &[support::file("a.txt")]);
//! ```

#![allow(dead_code)]

use filer_core::model::node::NodeKind;
use filer_core::model::session::SessionId;
use filer_core::pipeline::EntryGroup;
use filer_core::{
    CoreError, DirectoryCursor, DirectoryPageState, Event, GroupedEntries, LocationRef, NodeEntry,
    RequestId,
};
use filer_tui::model::{CoreEffect, Effect, Effects, Message, Model};
use filer_tui::update::update;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use unicode_width::UnicodeWidthStr;

pub const ROOT: &str = "/test";

pub fn file(name: &str) -> NodeEntry {
    NodeEntry::from_location_ref(
        LocationRef::local(format!("{ROOT}/{name}")),
        name,
        NodeKind::File { extension: None },
    )
}

pub fn dir(name: &str) -> NodeEntry {
    NodeEntry::from_location_ref(
        LocationRef::local(format!("{ROOT}/{name}")),
        name,
        NodeKind::Directory {
            children_count: None,
        },
    )
}

/// Files named `f000`, `f001`, and so on, starting at `start`.
pub fn numbered(start: usize, count: usize) -> Vec<NodeEntry> {
    (start..start + count)
        .map(|index| file(&format!("f{index:03}")))
        .collect()
}

/// A page of `ROOT` answering `request`, with the paging state core reports.
pub fn page(request: RequestId, entries: &[NodeEntry], page: DirectoryPageState) -> Event {
    Event::DirectoryPageLoaded {
        parent: LocationRef::local(ROOT),
        groups: GroupedEntries {
            groups: vec![EntryGroup {
                label: String::new(),
                nodes: entries.to_vec(),
                order: 0,
            }],
            total_count: entries.len(),
        },
        page,
        session: SessionId::new(),
        request,
        view: filer_core::ViewId::DEFAULT,
        refresh_of: None,
    }
}

/// A complete single-page listing of `ROOT`, answering `request`.
pub fn page_loaded(request: RequestId, entries: &[NodeEntry]) -> Event {
    let state = DirectoryPageState::complete(entries.len(), Some(entries.len()));
    page(request, entries, state)
}

/// The first page of a listing that has more rows behind it.
pub fn partial_page(request: RequestId, entries: &[NodeEntry]) -> Event {
    let state = DirectoryPageState::partial(entries.len(), None, next_cursor());
    page(request, entries, state)
}

/// A later page whose first row sits at `start_index` in the whole listing.
pub fn continuation_page(
    request: RequestId,
    entries: &[NodeEntry],
    start_index: usize,
    more: bool,
) -> Event {
    let state = if more {
        DirectoryPageState::partial(entries.len(), None, next_cursor())
    } else {
        DirectoryPageState::complete(entries.len(), Some(start_index + entries.len()))
    };
    page(request, entries, state.with_window(start_index))
}

fn next_cursor() -> DirectoryCursor {
    DirectoryCursor("next".to_string())
}

/// The core effects in `effects`, unboxed so tests can match on them.
pub fn core_effects(effects: &Effects) -> Vec<&CoreEffect> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Core(core) => Some(core.as_ref()),
            Effect::After(..) => None,
        })
        .collect()
}

/// Tells the model the terminal size, as the runtime does on resize.
pub fn resize(model: &mut Model, width: u16, height: u16) -> Effects {
    update(model, Message::Resize { width, height })
}

/// A model showing `first_page` in an 80 column terminal of `height` rows,
/// plus the effects the page itself produced.
pub fn opened(first_page: impl FnOnce(RequestId) -> Event, height: u16) -> (Model, Effects) {
    let request = RequestId::new();
    let mut model = Model {
        pending: Some(request),
        ..Model::default()
    };
    resize(&mut model, 80, height);
    let effects = update(&mut model, core(first_page(request)));
    (model, effects)
}

/// A model showing a complete listing of `entries`.
pub fn browsing(entries: &[NodeEntry], height: u16) -> Model {
    opened(|request| page_loaded(request, entries), height).0
}

/// A permission error core reports for `request`.
pub fn request_error(request: RequestId) -> Event {
    Event::from_request_error(
        CoreError::permission_denied(ROOT),
        SessionId::new(),
        request,
    )
}

/// An error core reports without a request, such as a watcher failure.
pub fn uncorrelated_error() -> Event {
    Event::from_error(CoreError::permission_denied(ROOT), SessionId::new())
}

pub fn core(event: Event) -> Message {
    Message::Core(Box::new(event))
}

/// Draws `model` into an in-memory terminal and returns the screen as lines.
pub fn render(model: &filer_tui::model::Model, width: u16, height: u16) -> Vec<String> {
    let mut terminal = match Terminal::new(TestBackend::new(width, height)) {
        Ok(terminal) => terminal,
        Err(error) => panic!("test backend never fails to start: {error}"),
    };
    if let Err(error) = terminal.draw(|frame| filer_tui::view::draw(model, frame)) {
        panic!("test backend never fails to draw: {error}");
    }
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            let mut line = String::new();
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                line.push_str(symbol);
                // A wide character fills the next cell too, which holds only padding.
                x += u16::try_from(symbol.width().max(1)).unwrap_or(1);
            }
            line
        })
        .collect()
}
