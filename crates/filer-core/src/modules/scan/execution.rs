//! # Scan execution inputs
//!
//! These inputs keep a scan's target, event correlation, and borrowed runtime
//! resources together as work moves from dispatch to result emission.
//!
//! ```
//! use filer_core::LocationRef;
//! let parent = LocationRef::local("/tmp");
//! assert!(parent.descriptor().is_some());
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::actors::read_slots::ReadSlot;
use crate::api::event_sink::EventSink;
use crate::api::events::Event;
use crate::model::directory::{DirectoryLoadOptions, DirectoryLoadState, DirectoryPageResult};
use crate::model::location::{LocationId, LocationRef};
use crate::model::progress::{
    ProgressPhase, ProgressScope, ProgressSnapshot, ProgressStatus, ProgressTarget, ProgressUnit,
};
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::modules::navigation::navigator::NavigationScan;
use crate::pipeline::{FilterConfig, GroupedEntries, Pipeline, PipelineConfig, effective_listing};
use crate::services::dir_cache::SharedDirCache;
use crate::utils::channel::send_or_warn_async;
use crate::vfs::provider::FsProvider;

use super::paging::PagingSessions;

mod cache;
mod full;
mod paged;
mod segmented;

pub(super) use cache::{CacheScan, invalidate_cache, scan_cached};
pub(super) use full::{FullScan, scan_full};
pub(super) use paged::{PagedScan, scan_page};
pub(super) use segmented::scan_segmented_location;

pub(super) struct ScanTarget {
    pub path: PathBuf,
    pub parent_location: LocationRef,
    pub parent_location_id: Option<LocationId>,
}

#[derive(Clone, Copy)]
pub(super) struct ScanEvents<'a> {
    pub events: &'a EventSink,
    pub slot: &'a ReadSlot,
    pub session: SessionId,
    pub request: RequestId,
    pub view: ViewId,
    pub refresh_of: Option<RequestId>,
    pub completion: Option<&'a NavigationScan>,
}

pub(super) struct ScanResources<'a> {
    pub provider: &'a Arc<dyn FsProvider>,
    pub cache: Option<&'a SharedDirCache>,
    pub paging: &'a PagingSessions,
}

pub(super) async fn scan_directory(
    resources: ScanResources<'_>,
    scan_events: ScanEvents<'_>,
    target: ScanTarget,
    mut pipeline_config: PipelineConfig,
    mut load_options: DirectoryLoadOptions,
    refresh: bool,
) {
    load_options.listing = effective_listing(&pipeline_config, load_options.listing);
    if !load_options.is_paged()
        && pipeline_config.group.is_none()
        && pipeline_config
            .filter
            .as_ref()
            .is_some_and(FilterConfig::has_size_bounds)
    {
        // Size-filtered pages use default name order when no sort is specified.
        pipeline_config.sort.get_or_insert_default();
    }
    let ScanResources {
        provider,
        cache,
        paging,
    } = resources;
    let session = scan_events.session;
    let cancel = scan_events.slot.cancel();
    let ScanTarget {
        path,
        parent_location,
        parent_location_id,
    } = target;
    let path = path.as_path();
    let cache_scan = CacheScan {
        cache,
        paging,
        cancel,
        events: scan_events,
        path,
        parent_location: &parent_location,
        parent_location_id,
        pipeline_config: &pipeline_config,
        load_options: &load_options,
    };
    if refresh {
        invalidate_cache(&cache_scan);
    }

    scan_events
        .progress(ProgressSnapshot::new(
            ProgressStatus::Started,
            ProgressPhase::Loading,
            ProgressUnit::Step,
            0,
            None,
            scan_target(path, Some(&parent_location)),
        ))
        .await;

    scan_events
        .progress(ProgressSnapshot::new(
            ProgressStatus::Running,
            ProgressPhase::CacheLookup,
            ProgressUnit::Step,
            0,
            None,
            scan_target(path, Some(&parent_location)),
        ))
        .await;
    if scan_cached(&cache_scan).await {
        return;
    }

    tracing::trace!(path = %path.display(), session = %session, "Directory scan cache miss, listing provider");
    scan_events
        .progress(ProgressSnapshot::new(
            ProgressStatus::Running,
            ProgressPhase::Loading,
            ProgressUnit::Entry,
            0,
            None,
            scan_target(path, Some(&parent_location)),
        ))
        .await;

    if let Some(page_request) = load_options.page_request() {
        scan_page(PagedScan {
            provider: provider.as_ref(),
            cache,
            paging,
            cancel,
            events: scan_events,
            path,
            parent_location: &parent_location,
            parent_location_id,
            pipeline_config: &pipeline_config,
            page_request,
        })
        .await;
        return;
    }

    scan_full(FullScan {
        provider: provider.as_ref(),
        cancel,
        cache,
        events: scan_events,
        path,
        parent_location: &parent_location,
        parent_location_id,
        pipeline_config: &pipeline_config,
        load_options: &load_options,
    })
    .await;
}

pub(super) async fn emit_page_result(
    scan_events: ScanEvents<'_>,
    path: &Path,
    parent_location: LocationRef,
    page: DirectoryPageResult,
    pipeline_config: &PipelineConfig,
    context: &'static str,
) {
    let ScanEvents {
        session, request, ..
    } = scan_events;
    let page_state = page.state.clone();
    scan_events
        .progress(ProgressSnapshot::new(
            ProgressStatus::Running,
            ProgressPhase::Processing,
            ProgressUnit::Entry,
            page_state.page_count,
            page_state.total_count,
            scan_target(path, Some(&parent_location)),
        ))
        .await;
    if !scan_events.is_current() {
        return;
    }

    let groups = Pipeline::from_config(pipeline_config).execute_grouped(page.entries);
    scan_events
        .progress(ProgressSnapshot::new(
            ProgressStatus::Running,
            ProgressPhase::Emitting,
            ProgressUnit::Entry,
            page_state.page_count,
            page_state.total_count,
            scan_target(path, Some(&parent_location)),
        ))
        .await;
    scan_events
        .send(
            Event::DirectoryPageLoaded {
                parent: parent_location.clone(),
                groups,
                page: page_state.clone(),
                session,
                request,
                view: scan_events.view,
                refresh_of: scan_events.refresh_of,
            },
            context,
        )
        .await;
    scan_events
        .progress(ProgressSnapshot::new(
            ProgressStatus::Completed,
            ProgressPhase::Finalizing,
            ProgressUnit::Entry,
            page_state.page_count,
            page_state.total_count,
            scan_target(path, Some(&parent_location)),
        ))
        .await;
}

impl ScanEvents<'_> {
    fn is_current(self) -> bool {
        self.slot.is_current()
    }

    async fn progress(self, snapshot: ProgressSnapshot) {
        if self.is_current()
            || (snapshot.status == ProgressStatus::Cancelled && self.slot.is_latest())
        {
            send_or_warn_async(
                self.events,
                Event::ProgressUpdated {
                    scope: ProgressScope::scan(self.session, self.request),
                    snapshot,
                },
                "scan progress",
            )
            .await;
        }
    }

    async fn send(self, event: Event, context: &'static str) {
        if let Some(completion) = self.completion {
            completion
                .complete(self.request, event, Some(self.slot.clone()))
                .await;
        } else {
            self.slot.finish(self.events, event, context).await;
        }
    }

    async fn cancelled(self) {
        if self.is_current() {
            self.send(self.slot.cancelled_event(), "scan cancelled by provider")
                .await;
        }
    }
}

pub(super) fn scan_target(path: &Path, location: Option<&LocationRef>) -> Option<ProgressTarget> {
    location
        .cloned()
        .map(ProgressTarget::Location)
        .or_else(|| Some(ProgressTarget::Path(path.to_path_buf())))
}

pub(super) fn limited_entries(
    mut grouped: GroupedEntries,
    limit: Option<usize>,
) -> (GroupedEntries, DirectoryLoadState) {
    let total_count = grouped.total_count;
    let Some(limit) = limit else {
        return (grouped, DirectoryLoadState::complete(total_count));
    };

    let mut remaining = limit;
    let mut loaded_count = 0;
    let mut groups = Vec::new();
    for mut group in grouped.groups {
        if remaining == 0 {
            break;
        }
        if group.nodes.len() > remaining {
            group.nodes.truncate(remaining);
        }
        let group_count = group.nodes.len();
        if group_count > 0 {
            loaded_count += group_count;
            remaining -= group_count;
            groups.push(group);
        }
    }
    grouped.groups = groups;
    grouped.total_count = loaded_count;
    (
        grouped,
        DirectoryLoadState::from_counts(loaded_count, total_count),
    )
}
