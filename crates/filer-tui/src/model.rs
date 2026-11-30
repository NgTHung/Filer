use std::{collections::VecDeque, time::Duration};

use filer_core::{
    DirectoryCursor, ErrorCode, Event, LocationRef, NodeEntry, PipelineConfig, RequestId,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunningState {
    #[default]
    Running,
    Quit,
}

#[derive(Debug, Default)]
pub enum DirectoryListing {
    #[default]
    Loading,
    Loaded(LoadedListing),
    Failed(String),
}

#[derive(Default)]
pub struct Model {
    pub current_state: RunningState,
    pub listing: DirectoryListing,
    pub nav: filer_core::modules::navigation::navigator::NavState,
    pub notices: Noticies,
    pub pending: Option<RequestId>,
    pub viewport: usize,
    pub pipeline: PipelineConfig,
}

impl Model {
    fn loaded(&self) -> Option<&LoadedListing> {
        match &self.listing {
            DirectoryListing::Loaded(listing) => Some(listing),
            DirectoryListing::Loading | DirectoryListing::Failed(_) => None,
        }
    }

    pub fn scroll_offset(&self) -> usize {
        self.loaded().map_or(0, |listing| listing.scroll)
    }

    pub fn cursor(&self) -> Option<&NodeEntry> {
        self.loaded()
            .and_then(|listing| listing.entries.get(listing.cursor))
    }

    pub fn visible_entries(&self) -> &[NodeEntry] {
        self.loaded().map_or(&[], |f| {
            let start = f.scroll.min(f.entries.len());
            let end = (start + self.viewport).min(f.entries.len());
            &f.entries[start..end]
        })
    }

    pub fn awaits_page(&self, request: RequestId) -> bool {
        self.loaded().is_some_and(|l| l.awaits(request))
    }
}

#[derive(Debug)]
pub enum Continuation {
    Complete,
    Available(DirectoryCursor),
    Requested(RequestId),
    Failed,
}

impl From<Option<DirectoryCursor>> for Continuation {
    fn from(next: Option<DirectoryCursor>) -> Self {
        next.map_or(Self::Complete, Self::Available)
    }
}

impl Continuation {
    /// Hands out the single-use cursor and records which request will answer it.
    pub fn take(&mut self, request: RequestId) -> Option<DirectoryCursor> {
        match std::mem::replace(self, Self::Requested(request)) {
            Self::Available(cursor) => Some(cursor),
            other => {
                *self = other;
                None
            }
        }
    }
}

#[derive(Debug)]
pub struct LoadedListing {
    pub parent: LocationRef,
    pub entries: Vec<NodeEntry>,
    pub total: Option<usize>,
    pub more: Continuation,
    pub cursor: usize,
    pub scroll: usize,
}

impl LoadedListing {
    pub fn settle(&mut self, viewport: usize) {
        let l = self.entries.len();
        let rows = viewport.max(1);

        self.cursor = self.cursor.min(l.saturating_sub(1));
        let lowest = (self.cursor + 1).saturating_sub(rows);
        self.scroll = self.scroll.min(self.cursor).max(lowest);
        self.scroll = self.scroll.min(l.saturating_sub(rows));
    }
    pub fn wants_next_page(&self, viewport: usize) -> bool {
        matches!(self.more, Continuation::Available(_))
            && self.cursor + viewport.max(1) >= self.entries.len()
    }

    pub fn first_page(
        parent: LocationRef,
        grp: filer_core::GroupedEntries,
        page: filer_core::DirectoryPageState,
    ) -> Self {
        Self {
            parent,
            entries: grp.groups.into_iter().flat_map(|f| f.nodes).collect(),
            total: page.total_count,
            more: page.next_cursor.into(),
            cursor: 0,
            scroll: 0,
        }
    }

    pub fn awaits(&self, request: RequestId) -> bool {
        matches!(self.more, Continuation::Requested(id) if id == request)
    }

    pub fn append(
        &mut self,
        request: RequestId,
        grp: filer_core::GroupedEntries,
        page: filer_core::DirectoryPageState,
    ) -> bool {
        if !self.awaits(request) {
            return false;
        }
        if page.start_index != self.entries.len() {
            tracing::warn!(target: "paging", "page starts at {}, expected {}", page.start_index, self.entries.len());
            self.more = Continuation::Failed;
            return true;
        }
        self.entries
            .extend(grp.groups.into_iter().flat_map(|f| f.nodes));
        self.total = page.total_count;
        self.more = page.next_cursor.into();
        true
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Quit,
    Core(Box<Event>),
    DismissNotice,
    ExpireNotice(u64),
    /// The terminal changed size, so the screen must be drawn again.
    Resize {
        width: u16,
        height: u16,
    },
    CursorUp,
    CursorDown,
    CursorFirst,
    CursorLast,
    PageUp,
    PageDown,
}

pub enum Effect {
    Core(Box<CoreEffect>),
    After(Duration, Message),
}

pub type Effects = Vec<Effect>;

pub enum CoreEffect {
    Navigate(LocationRef, RequestId),
    SetPipeline(filer_core::PipelineConfig),
    LoadPage {
        parent: LocationRef,
        cursor: DirectoryCursor,
        pipeline: PipelineConfig,
        request: RequestId,
    },
}

#[derive(Debug)]
pub struct Notice {
    pub id: u64,
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Noticies {
    items: VecDeque<Notice>,
    next_id: u64,
}

impl Noticies {
    pub const CAPACITY: usize = 5;

    pub fn push(&mut self, code: ErrorCode, message: String) -> u64 {
        if self.items.len() == Self::CAPACITY {
            self.items.pop_front();
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push_back(Notice { id, code, message });
        id
    }

    pub fn dismiss(&mut self, id: u64) {
        self.items.retain(|f| f.id != id);
    }

    pub fn current(&self) -> Option<&Notice> {
        self.items.front()
    }
}
