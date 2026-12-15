//! # Listing Detail
//!
//! Public scans over LocalFs exercise both provider reads and cached rows,
//! because fast rows omit the metadata that some transforms consume.
//!
//! ```
//! use filer_core::{DirectoryLoadOptions, ListingOptions};
//! let load = DirectoryLoadOptions::unbounded(ListingOptions::fast());
//! assert_eq!(load.listing, ListingOptions::fast());
//! ```

mod support;

use std::fs::{self, FileTimes};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use filer_core::model::session::SessionId;
use filer_core::modules::scan::ScanModule;
use filer_core::pipeline::sort::{SortField, SortOrder};
use filer_core::pipeline::{FilterConfig, GroupBy};
use filer_core::services::dir_cache::{DirCache, SharedDirCache};
use filer_core::{
    Command, DirectoryLoadOptions, DirectoryLoadState, Event, FilerCore, GroupedEntries,
    ListingOptions, LocalFs, Location, LocationId, LocationRef, PipelineConfig,
};

const EVENT_TIMEOUT: Duration = Duration::from_secs(5);

struct Scans {
    core: FilerCore,
    events: flume::Receiver<Event>,
    session: SessionId,
    location: LocationRef,
}

impl Scans {
    async fn new(path: &Path, cache: Option<SharedDirCache>) -> Self {
        let core = FilerCore::new();
        let provider = Arc::new(LocalFs::new());
        core.load(match cache {
            Some(cache) => ScanModule::with_cache(provider, cache),
            None => ScanModule::new(provider),
        });
        let events = core.event_receiver();
        let session = support::create_session(&core, &events, EVENT_TIMEOUT).await;
        Self {
            core,
            events,
            session,
            location: LocationRef::local(path),
        }
    }

    async fn scan(&self, pipeline: &PipelineConfig, load: DirectoryLoadOptions) -> Event {
        let request = self.core.next_request_id();
        self.core
            .send(Command::Scan {
                location: self.location.clone(),
                session: self.session,
                pipeline: pipeline.clone(),
                load,
                request,
            })
            .unwrap();

        let deadline = tokio::time::Instant::now() + EVENT_TIMEOUT;
        loop {
            let event = tokio::time::timeout_at(deadline, self.events.recv_async())
                .await
                .expect("scan should finish before timeout")
                .expect("event channel should stay open");
            match event {
                Event::DirectoryLoaded {
                    request: loaded, ..
                }
                | Event::DirectoryPageLoaded {
                    request: loaded, ..
                } if loaded == request => {
                    return event;
                }
                Event::Error {
                    message,
                    request: Some(failed),
                    ..
                } if failed == request => panic!("scan failed: {message}"),
                _ => {}
            }
        }
    }

    async fn snapshot(
        &self,
        config: &PipelineConfig,
        options: DirectoryLoadOptions,
    ) -> (GroupedEntries, DirectoryLoadState) {
        match self.scan(config, options).await {
            Event::DirectoryLoaded { groups, load, .. } => (groups, load),
            other => panic!("expected a snapshot, got {other:?}"),
        }
    }

    async fn pages(&self, config: &PipelineConfig) -> Vec<(String, LocationId)> {
        let mut rows = Vec::new();
        let mut options = DirectoryLoadOptions::page(1);
        for _ in 0..4 {
            let Event::DirectoryPageLoaded { groups, page, .. } = self.scan(config, options).await
            else {
                panic!("expected a page");
            };
            assert_eq!(page.start_index, rows.len());
            rows.extend(rows_in(groups));
            match page.next_cursor {
                Some(cursor) => options = DirectoryLoadOptions::page_after(1, cursor),
                None => {
                    assert!(page.complete);
                    assert_eq!(page.total_count, Some(rows.len()));
                    return rows;
                }
            }
        }
        panic!("fixture paging did not terminate");
    }
}

fn rows_in(groups: GroupedEntries) -> Vec<(String, LocationId)> {
    groups
        .groups
        .into_iter()
        .flat_map(|group| {
            group
                .nodes
                .into_iter()
                .map(move |row| (group.label.clone(), row.location.identity()))
        })
        .collect()
}

fn row(path: &Path, name: &str, group: &str) -> (String, LocationId) {
    (group.to_owned(), Location::local(path.join(name)).id())
}

fn size_filter(min_size: Option<u64>, max_size: Option<u64>) -> PipelineConfig {
    PipelineConfig::default().filter(FilterConfig {
        min_size,
        max_size,
        ..Default::default()
    })
}

#[tokio::test]
async fn fast_local_scans_use_metadata_for_transforms_in_every_load_mode() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(86400);
    let today = SystemTime::now() - Duration::from_secs(4 * 3600);
    for (name, size, modified) in [
        ("z-middle.txt", 100, old),
        ("a-big.txt", 12_000, today),
        ("m-small.txt", 10, old + Duration::from_secs(3600)),
    ] {
        fs::write(path.join(name), vec![b'x'; size]).unwrap();
        fs::File::options()
            .write(true)
            .open(path.join(name))
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
    }

    let scans = Scans::new(path, None).await;
    let plain = |name| row(path, name, "");
    let cases = [
        (
            "min size",
            size_filter(Some(50), None),
            vec![plain("a-big.txt"), plain("z-middle.txt")],
        ),
        (
            "max size",
            size_filter(None, Some(100)),
            vec![plain("m-small.txt"), plain("z-middle.txt")],
        ),
        (
            "size sort",
            PipelineConfig::default().sort(SortField::Size, SortOrder::Ascending, false),
            vec![
                plain("m-small.txt"),
                plain("z-middle.txt"),
                plain("a-big.txt"),
            ],
        ),
        (
            "modified sort",
            PipelineConfig::default().sort(SortField::Modified, SortOrder::Ascending, false),
            vec![
                plain("z-middle.txt"),
                plain("m-small.txt"),
                plain("a-big.txt"),
            ],
        ),
        (
            "size groups",
            PipelineConfig::default().group_by(GroupBy::Size),
            vec![
                row(path, "m-small.txt", "Tiny (< 10 KB)"),
                row(path, "z-middle.txt", "Tiny (< 10 KB)"),
                row(path, "a-big.txt", "Small (10 KB - 1 MB)"),
            ],
        ),
        (
            "date groups",
            PipelineConfig::default().group_by(GroupBy::Date),
            vec![
                row(path, "a-big.txt", "Today"),
                row(path, "m-small.txt", "Older"),
                row(path, "z-middle.txt", "Older"),
            ],
        ),
    ];

    for (label, config, expected) in cases {
        let (bounded, load) = scans
            .snapshot(&config, DirectoryLoadOptions::bounded(1))
            .await;
        assert_eq!(
            load,
            DirectoryLoadState::from_counts(1, expected.len()),
            "{label}"
        );
        assert_eq!(rows_in(bounded), expected[..1], "{label} bounded");

        let (unbounded, load) = scans
            .snapshot(
                &config,
                DirectoryLoadOptions::unbounded(ListingOptions::fast()),
            )
            .await;
        assert_eq!(
            load,
            DirectoryLoadState::complete(expected.len()),
            "{label}"
        );
        assert_eq!(rows_in(unbounded), expected, "{label} unbounded");
        assert_eq!(scans.pages(&config).await, expected, "{label} pages");
    }

    scans.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn metadata_scans_miss_a_fast_cache_entry_and_share_the_metadata_entry() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    fs::write(path.join("b.txt"), [b'x'; 100]).unwrap();
    let cache = Arc::new(Mutex::new(DirCache::new(1024 * 1024)));
    let scans = Scans::new(path, Some(cache.clone())).await;
    let fast = DirectoryLoadOptions::unbounded(ListingOptions::fast());
    let identity = PipelineConfig::default().sort(SortField::Name, SortOrder::Ascending, true);
    let detailed = size_filter(Some(50), None);

    let (initial, _) = scans.snapshot(&identity, fast.clone()).await;
    assert_eq!(initial.total_count, 1);
    assert_eq!(initial.groups[0].nodes[0].size, 0);
    assert!(initial.groups[0].nodes[0].modified.is_none());

    fs::write(path.join("a.txt"), [b'x'; 100]).unwrap();
    let expected = [row(path, "a.txt", ""), row(path, "b.txt", "")];
    let (bounded, _) = scans
        .snapshot(&detailed, DirectoryLoadOptions::bounded(1))
        .await;
    assert_eq!(rows_in(bounded), expected[..1]);
    assert_eq!(cache.lock().unwrap().len(), 1);
    assert_eq!(scans.pages(&detailed).await, expected);

    let (metadata, _) = scans.snapshot(&detailed, fast.clone()).await;
    assert_eq!(rows_in(metadata), expected);
    assert_eq!(cache.lock().unwrap().len(), 2);

    // A fresh provider read sees the deletion, while each cache key keeps its own rows.
    fs::remove_file(path.join("a.txt")).unwrap();
    let (bounded, _) = scans
        .snapshot(&detailed, DirectoryLoadOptions::bounded(1))
        .await;
    assert_eq!(rows_in(bounded), expected[..1]);
    let (unbounded, _) = scans.snapshot(&detailed, fast.clone()).await;
    assert_eq!(rows_in(unbounded), expected);
    assert_eq!(scans.pages(&detailed).await, expected);

    let (identity_rows, _) = scans.snapshot(&identity, fast).await;
    assert_eq!(identity_rows.groups[0].nodes[0].size, 0);
    assert_eq!(rows_in(identity_rows), expected[1..]);
    assert_eq!(scans.pages(&identity).await, expected[1..]);

    scans.core.shutdown().await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn local_scan_preserves_non_utf8_paths_and_hides_dotfiles() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let directory = tempfile::tempdir().unwrap();
    let hidden = directory
        .path()
        .join(OsStr::from_bytes(b".secret-\xff.txt"));
    let visible = directory.path().join(OsStr::from_bytes(b"report-\xfe.txt"));
    fs::write(&hidden, b"hidden").unwrap();
    fs::write(&visible, b"visible").unwrap();

    let scans = Scans::new(directory.path(), None).await;
    let sorted = PipelineConfig::default().sort(SortField::Name, SortOrder::Ascending, false);
    for listing in [ListingOptions::fast(), ListingOptions::metadata()] {
        let config = sorted.clone().show_hidden(true);
        let (groups, load) = scans
            .snapshot(&config, DirectoryLoadOptions::unbounded(listing))
            .await;
        assert_eq!(load, DirectoryLoadState::complete(2));
        let entries = &groups.groups[0].nodes;
        assert_eq!(entries.len(), 2);
        for (entry, (name, path, is_hidden)) in entries.iter().zip([
            (".secret-\u{fffd}.txt", &hidden, true),
            ("report-\u{fffd}.txt", &visible, false),
        ]) {
            assert_eq!(entry.name, name, "{listing:?}");
            assert_eq!(
                entry.location.descriptor().unwrap().as_local_path(),
                Some(path.as_path())
            );
            assert_eq!(entry.meta.hidden, is_hidden, "{listing:?} {path:?}");
        }

        let config = sorted.clone().show_hidden(false);
        let (groups, load) = scans
            .snapshot(&config, DirectoryLoadOptions::unbounded(listing))
            .await;
        assert_eq!(load, DirectoryLoadState::complete(1));
        assert_eq!(
            rows_in(groups),
            [(String::new(), Location::local(&visible).id())]
        );
    }

    scans.core.shutdown().await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn sorted_pages_return_each_non_utf8_path_with_the_same_display_name() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join(OsStr::from_bytes(b"report-\xfe.txt"));
    let second = directory.path().join(OsStr::from_bytes(b"report-\xff.txt"));
    fs::write(&second, b"second").unwrap();
    fs::write(&first, b"first").unwrap();

    let scans = Scans::new(directory.path(), None).await;
    let config = PipelineConfig::default().sort(SortField::Name, SortOrder::Ascending, false);
    let mut cursor = None;
    for (index, path) in [&first, &second].into_iter().enumerate() {
        let options = match cursor.take() {
            Some(cursor) => DirectoryLoadOptions::page_after(1, cursor),
            None => DirectoryLoadOptions::page(1),
        };
        let Event::DirectoryPageLoaded { groups, page, .. } = scans.scan(&config, options).await
        else {
            panic!("expected a page");
        };
        assert_eq!(page.start_index, index);
        assert_eq!(groups.total_count, 1);
        let entry = &groups.groups[0].nodes[0];
        assert_eq!(entry.name, "report-\u{fffd}.txt");
        assert_eq!(
            entry.location.descriptor().unwrap().as_local_path(),
            Some(path.as_path())
        );

        cursor = page.next_cursor;
        assert_eq!(page.complete, index == 1);
        assert_eq!(cursor.is_some(), index == 0);
    }

    scans.core.shutdown().await.unwrap();
}
