use std::{collections::VecDeque, time::Duration};

use filer_core::{ErrorCode, Event, RequestId};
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
    Loaded {
        parent: filer_core::LocationRef,
        entries: Vec<filer_core::NodeEntry>,
        next_cursor: Option<filer_core::DirectoryCursor>,
    },
    Failed(String),
}

#[derive(Default)]
pub struct Model {
    pub current_state: RunningState,
    pub listing: DirectoryListing,
    pub nav: filer_core::modules::navigation::navigator::NavState,
    pub notices: Noticies,
    pub pending: Option<RequestId>,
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
}

pub enum Effect {
    Core(CoreEffect),
    After(Duration, Message),
}

pub type Effects = Vec<Effect>;

pub enum CoreEffect {
    Navigate(filer_core::LocationRef, RequestId),
    SetPipeline(filer_core::PipelineConfig),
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
