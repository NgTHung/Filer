//! # Navigation State
//!
//! This module stores the per-session navigation snapshot, history, pipeline,
//! and selection. It keeps only reconstructable `LocationRef` values so state
//! does not depend on registry-backed transient identity.
//!
//! ```
//! use filer_core::LocationRef;
//! use filer_core::modules::navigation::navigator::NavigatorState;
//!
//! let mut state = NavigatorState::new();
//! state.navigate_location(LocationRef::local("/tmp"));
//! assert!(state.current.is_some());
//! ```

use std::collections::VecDeque;
use std::path::PathBuf;

use rapidhash::RapidHashMap;
use serde::{Deserialize, Serialize};

use crate::actors::cancel::CancellationToken;
use crate::model::location::{LocationId, LocationRef, LocationRoute};
use crate::model::request::RequestId;
use crate::pipeline::{Pipeline, PipelineConfig};

/// Navigation state sent to clients after a state change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NavState {
    /// View whose navigation state changed.
    #[serde(default)]
    pub view: crate::ViewId,
    /// The current provider-aware location.
    #[serde(default)]
    pub current: Option<LocationRef>,
    /// Whether history contains a previous location.
    pub can_back: bool,
    /// Whether history contains a forward location.
    pub can_forward: bool,
    /// Whether the current direct-local location has a parent.
    pub can_up: bool,
    /// Current pipeline configuration.
    pub pipeline: PipelineConfig,
    /// Selected provider-aware locations.
    pub selected: Vec<LocationRef>,
}

impl Default for NavState {
    fn default() -> Self {
        Self {
            view: crate::ViewId::DEFAULT,
            current: None,
            can_back: false,
            can_forward: false,
            can_up: false,
            pipeline: PipelineConfig::with_default_sort(),
            selected: Vec::new(),
        }
    }
}

/// A single provider-aware history item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationEntry {
    pub(crate) location: LocationRef,
}

impl NavigationEntry {
    fn new(location: LocationRef) -> Self {
        Self { location }
    }
}

/// Per-session navigation state.
#[derive(Debug)]
pub struct NavigatorState {
    pub(crate) listing_request: Option<RequestId>,
    pub(super) pending: Option<PendingNavigation>,
    pub(super) current_invalidated: bool,
    /// Current provider-aware location.
    pub current: Option<LocationRef>,
    /// Navigation history stores complete provider-aware locations.
    pub history: VecDeque<NavigationEntry>,
    /// Current position in history, where zero means the newest entry.
    pub history_index: usize,
    /// Maximum number of history entries.
    pub history_limit: usize,
    /// Pipeline configuration.
    pub pipeline_config: PipelineConfig,
    /// Selection keyed by stable location identity.
    pub selected: RapidHashMap<LocationId, LocationRef>,
}

#[derive(Debug)]
pub(super) struct PendingNavigation {
    pub generation: RequestId,
    pub cancel: CancellationToken,
    pub location: LocationRef,
    pub history_index: Option<usize>,
    pub invalidated: bool,
}

impl NavigatorState {
    /// Create a state with the default history limit.
    pub fn new() -> Self {
        Self::with_history_limit(100)
    }

    /// Create a state with a custom history limit.
    pub fn with_history_limit(limit: usize) -> Self {
        let mut history = VecDeque::new();
        history.reserve_exact(limit);
        Self {
            listing_request: None,
            pending: None,
            current_invalidated: false,
            current: None,
            history,
            history_index: 0,
            history_limit: limit,
            pipeline_config: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            selected: RapidHashMap::default(),
        }
    }

    /// Build an executable pipeline from the current configuration.
    pub fn build_pipeline(&self) -> Pipeline {
        Pipeline::from_config(&self.pipeline_config)
    }

    /// Add a location to the navigation history.
    pub fn navigate_location(&mut self, location: LocationRef) {
        debug_assert!(self.history.len() >= self.history_index);
        if self.history_index != 0 {
            while self.history_index != 0 {
                self.history_index -= 1;
                self.history.pop_back();
            }
        }
        if self.history.len() == self.history_limit {
            self.history.pop_front();
        }
        self.history
            .push_back(NavigationEntry::new(location.clone()));
        self.current = Some(location);
    }

    /// Return the current location, if any.
    pub fn current_location(&self) -> Option<&LocationRef> {
        self.current.as_ref()
    }

    /// Move backward by `count` history entries.
    pub fn back(&mut self, count: usize) -> Option<LocationRef> {
        if count + self.history_index + 1 > self.history.len() || self.history.is_empty() {
            return None;
        }
        self.history_index += count;
        self.restore_history_entry()
    }

    /// Move forward by one history entry.
    pub fn forward(&mut self) -> Option<LocationRef> {
        if self.history_index == 0 {
            return None;
        }
        self.history_index -= 1;
        self.restore_history_entry()
    }

    /// Check whether a previous history entry exists.
    pub fn can_back(&self) -> bool {
        self.history.len() > self.history_index + 1
    }

    /// Check whether a forward history entry exists.
    pub fn can_forward(&self) -> bool {
        self.history_index != 0
    }

    /// Build the serializable state snapshot.
    pub fn snapshot(&self) -> NavState {
        let mut selected = self.selected.values().cloned().collect::<Vec<_>>();
        selected.sort_by_key(|location| location.identity().0);
        NavState {
            view: crate::ViewId::DEFAULT,
            current: self.current.clone(),
            can_back: self.can_back(),
            can_forward: self.can_forward(),
            can_up: self.current.as_ref().and_then(local_parent).is_some(),
            pipeline: self.pipeline_config.clone(),
            selected,
        }
    }

    fn restore_history_entry(&mut self) -> Option<LocationRef> {
        let location = self.history_location(self.history_index)?.clone();
        self.current = Some(location.clone());
        Some(location)
    }

    pub(super) fn history_location(&self, index: usize) -> Option<&LocationRef> {
        self.history
            .iter()
            .rev()
            .nth(index)
            .map(|entry| &entry.location)
    }

    pub(super) fn commit(&mut self, pending: PendingNavigation, request: RequestId) {
        self.current_invalidated = pending.invalidated;
        if let Some(index) = pending.history_index {
            self.history_index = index;
            self.current = Some(pending.location);
        } else {
            self.navigate_location(pending.location);
        }
        self.listing_request = Some(request);
    }

    pub(super) fn discard_pending(&mut self) {
        self.cancel_pending();
        self.current_invalidated = false;
    }

    pub(super) fn cancel_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.cancel.cancel();
        }
    }
}

impl Default for NavigatorState {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) fn local_parent(location: &LocationRef) -> Option<PathBuf> {
    let LocationRoute::DirectPath { mut path } = location.descriptor()?.route() else {
        return None;
    };
    (path.pop() && !path.as_os_str().is_empty()).then_some(path)
}
