//! # Cache admission
//!
//! Reserve space for the incoming entry before eviction so an entry that
//! cannot fit leaves the cache intact.
//!
//! ```
//! use filer_core::services::dir_cache::DirCache;
//! use filer_core::{ListingOptions, Location};
//!
//! let mut cache = DirCache::new(0);
//! cache.put(Location::local("/tmp"), ListingOptions::fast(), Vec::new());
//! assert!(cache.is_empty());
//! ```

pub(super) fn remaining_capacity(budget: usize, entry_size: usize) -> Option<usize> {
    if budget == 0 {
        return None;
    }
    budget.checked_sub(entry_size)
}
