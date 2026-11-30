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
    CoreError, DirectoryPageState, Event, GroupedEntries, LocationRef, NodeEntry, RequestId,
};
use filer_tui::model::Message;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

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

/// A complete single-page listing of `ROOT`, answering `request`.
pub fn page_loaded(request: RequestId, entries: &[NodeEntry]) -> Event {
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
        page: DirectoryPageState::complete(entries.len(), Some(entries.len())),
        session: SessionId::new(),
        request,
    }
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
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}
