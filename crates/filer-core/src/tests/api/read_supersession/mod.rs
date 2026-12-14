//! # Read supersession
//!
//! Provider and event barriers let competing reads overlap through the public
//! command channel without depending on filesystem speed.

use std::sync::Arc;

use crate::model::fs_change::FsChangeKind;
use crate::modules::navigation::NavigationModule;
use crate::modules::preview::PreviewModule;
use crate::modules::scan::ScanModule;
use crate::modules::watch::WatchModule;
use crate::services::mime::DetectionStrategy;
use crate::vfs::watch::FsChange;
use crate::{Command, DirectoryLoadOptions, Event, FilerCore, LocationRef, PreviewOptions};
use tokio::time::timeout;

mod git;
mod lifecycle;
mod navigation;
mod paging;
mod search;
mod support;

use support::{
    Call, GatedProvider, InjectedWatch, TIMEOUT, assert_cancelled, next_event, read_terminal,
};

#[tokio::test]
async fn preview_and_metadata_can_complete_in_either_order() {
    for held in [Call::Metadata, Call::Preview] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("file.txt");
        std::fs::write(&path, "contents").unwrap();
        let provider = Arc::new(GatedProvider::default());
        let core = FilerCore::new();
        core.load(PreviewModule::new(provider.clone()));
        let events = core.event_receiver();
        let session = create_session(&core, &events).await;
        let preview_id = core.next_request_id();
        let metadata_id = core.next_request_id();
        let preview = Command::LoadPreview {
            location: LocationRef::local(&path),
            options: Some(PreviewOptions {
                detection_strategy: DetectionStrategy::MagicBytes,
                ..PreviewOptions::default()
            }),
            session,
            request: preview_id,
        };
        let metadata = Command::LoadMetadata {
            location: LocationRef::local(&path),
            session,
            request: metadata_id,
        };
        let (entered, release) = provider.hold(held, &path);
        let (first, second) = if held == Call::Metadata {
            (metadata, preview)
        } else {
            (preview, metadata)
        };
        let first_id = first.request_id().unwrap();
        let second_id = second.request_id().unwrap();
        let matches = |event: &Event, id| match event {
            Event::PreviewReady {
                session: actual,
                request,
                ..
            } => *actual == session && *request == id && id == preview_id,
            Event::MetadataLoaded {
                session: actual,
                request,
                ..
            } => *actual == session && *request == id && id == metadata_id,
            _ => false,
        };
        core.send(first).unwrap();
        timeout(TIMEOUT, entered).await.unwrap().unwrap();
        core.send(second).unwrap();
        next_event(&events, |event| matches(event, second_id)).await;
        assert!(
            release.send(()).is_ok(),
            "the second read cancelled the first"
        );
        next_event(&events, |event| matches(event, first_id)).await;
    }
}

#[tokio::test]
async fn a_watched_change_refreshes_each_view_after_its_pending_navigation_page() {
    use crate::pipeline::config::FilterConfig;
    use crate::{PipelineConfig, RequestId, ViewId};

    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    std::fs::write(path.join("entry.txt"), "").unwrap();
    std::fs::write(path.join("entry.rs"), "").unwrap();
    let location = LocationRef::local(path);
    let WatchedView {
        provider,
        core,
        events,
        session,
        changes,
    } = watched_view(&location).await;

    let navigate = |view, extension: &str| {
        core.send(
            Command::SetPipeline {
                session,
                config: PipelineConfig::new()
                    .filter(FilterConfig::only_extensions(vec![extension.into()])),
            }
            .in_view(view),
        )
        .unwrap();
        let request = core.next_request_id();
        core.send(
            Command::Navigate {
                location: location.clone(),
                session,
                request,
            }
            .in_view(view),
        )
        .unwrap();
        request
    };
    let rust = ViewId(1);
    let text = ViewId(2);
    let rust_request = navigate(rust, "rs");
    next_event(&events, |event| {
        matches!(event, Event::DirectoryPageLoaded {
        view, request, refresh_of: None, ..
    } if *view == rust && *request == rust_request)
    })
    .await;

    let (entered, release) = provider.hold(Call::List, path);
    let text_request = navigate(text, "txt");
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    changes
        .send(FsChange {
            path: path.join("entry.txt"),
            kind: FsChangeKind::Modified,
        })
        .unwrap();
    next_event(
        &events,
        |event| matches!(event, Event::FsChanged { session: actual, .. } if *actual == session),
    )
    .await;

    let verify_refresh = |event: Event, expected_view, origin: RequestId, name: &str| {
        let Event::DirectoryPageLoaded {
            view,
            request,
            refresh_of,
            groups,
            parent,
            ..
        } = event
        else {
            panic!("expected a directory page");
        };
        assert_eq!(view, expected_view);
        assert_eq!(parent, location);
        assert_eq!(refresh_of, Some(origin));
        assert_ne!(request, origin);
        let names: Vec<_> = groups
            .groups
            .iter()
            .flat_map(|group| &group.nodes)
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, [name]);
    };

    // A completed refresh in the other view fences the watch invalidation while
    // the text view is held.
    let is_page = |event: &Event| matches!(event, Event::DirectoryPageLoaded { .. });
    let rust_refresh = next_event(&events, is_page).await;
    verify_refresh(rust_refresh, rust, rust_request, "entry.rs");
    assert!(release.send(()).is_ok());

    let original = next_event(&events, is_page).await;
    assert!(
        matches!(original, Event::DirectoryPageLoaded {
        view, request, refresh_of: None, ..
    } if view == text && request == text_request),
        "{original:?}"
    );
    let text_refresh = next_event(&events, is_page).await;
    verify_refresh(text_refresh, text, text_request, "entry.txt");
}

struct WatchedView {
    provider: Arc<GatedProvider>,
    core: FilerCore,
    events: flume::Receiver<Event>,
    session: crate::model::session::SessionId,
    changes: flume::Sender<FsChange>,
}

async fn watched_view(location: &LocationRef) -> WatchedView {
    let provider = Arc::new(GatedProvider::default());
    let scan = ScanModule::new(provider.clone());
    let nav = NavigationModule::new(scan.sender());
    let (watch_tx, watch_rx) = flume::bounded(1);
    let watch = WatchModule::with_refresh(Arc::new(InjectedWatch(watch_tx)), nav.sender());
    let core = FilerCore::new();
    core.load(scan);
    core.load(nav);
    core.load(watch);
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;

    core.send(Command::Watch {
        location: location.clone(),
        session,
        request: core.next_request_id(),
    })
    .unwrap();
    let changes = timeout(TIMEOUT, watch_rx.recv_async())
        .await
        .unwrap()
        .unwrap();
    WatchedView {
        provider,
        core,
        events,
        session,
        changes,
    }
}

async fn create_session(
    core: &FilerCore,
    events: &flume::Receiver<Event>,
) -> crate::model::session::SessionId {
    let request = core.next_request_id();
    core.send(Command::Handshake { request }).unwrap();
    let Event::SessionCreated { session, .. } =
        next_event(events, |event| matches!(event, Event::SessionCreated { request: actual, .. } if *actual == request)).await
    else { unreachable!() };
    session
}

#[tokio::test]
async fn a_second_scan_view_leaves_the_first_listing_active() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a");
    let b = root.path().join("b");
    std::fs::create_dir(&a).unwrap();
    std::fs::create_dir(&b).unwrap();

    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(ScanModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let (entered, release) = provider.hold(Call::List, &a);
    let send_scan = |path: &std::path::Path, view| {
        let request = core.next_request_id();
        core.send(
            Command::Scan {
                location: LocationRef::local(path),
                session,
                pipeline: Default::default(),
                load: DirectoryLoadOptions::default(),
                request,
            }
            .in_view(view),
        )
        .unwrap();
        request
    };

    let first = send_scan(&a, crate::ViewId(1));
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let second = send_scan(&b, crate::ViewId(2));
    next_event(
        &events,
        |event| matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == second),
    )
    .await;
    assert!(
        release.send(()).is_ok(),
        "the second view cancelled the first"
    );
    next_event(
        &events,
        |event| matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == first),
    )
    .await;
}

#[tokio::test]
async fn two_metadata_requests_in_the_same_view_are_independent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("target");
    std::fs::write(&path, "contents").unwrap();
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(PreviewModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let metadata = || {
        let request = core.next_request_id();
        core.send(Command::LoadMetadata {
            location: LocationRef::local(&path),
            session,
            request,
        })
        .unwrap();
        request
    };
    let (entered, release) = provider.hold(Call::Metadata, &path);
    let first = metadata();
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let second = metadata();
    let is_metadata = |event: &Event, id| matches!(event, Event::MetadataLoaded { request, .. } if *request == id);
    next_event(&events, |event| is_metadata(event, second)).await;
    assert!(release.send(()).is_ok());
    next_event(&events, |event| is_metadata(event, first)).await;
}

#[tokio::test]
async fn a_new_preview_replaces_only_the_preview_in_its_view() {
    let root = tempfile::tempdir().unwrap();
    let make_file = |name: &str| {
        let path = root.path().join(name);
        std::fs::write(&path, "contents").unwrap();
        path
    };
    let a = make_file("a.txt");
    let b = make_file("b.txt");
    let c = make_file("c.txt");
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(PreviewModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let preview = |path: &std::path::Path, view| {
        let request = core.next_request_id();
        core.send(
            Command::LoadPreview {
                location: LocationRef::local(path),
                options: Some(PreviewOptions {
                    detection_strategy: DetectionStrategy::MagicBytes,
                    ..PreviewOptions::default()
                }),
                session,
                request,
            }
            .in_view(crate::ViewId(view)),
        )
        .unwrap();
        request
    };
    let is_preview =
        |event: &Event, id| matches!(event, Event::PreviewReady { request, .. } if *request == id);
    let (entered, mut release) = provider.hold(Call::Preview, &a);
    let stale = preview(&a, 1);
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let independent = preview(&b, 2);
    next_event(&events, |event| is_preview(event, independent)).await;
    assert!(!release.is_closed());

    let replacement = preview(&c, 1);
    timeout(TIMEOUT, release.closed()).await.unwrap();
    let mut pending = [stale, replacement]
        .into_iter()
        .collect::<std::collections::HashSet<_>>();
    while !pending.is_empty() {
        let event = next_event(&events, |event| read_terminal(event).is_some()).await;
        let (owner, request) = read_terminal(&event).unwrap();
        assert_eq!(owner, session);
        assert!(
            pending.remove(&request),
            "duplicate or unexpected result: {event:?}"
        );
        if request == stale {
            assert_cancelled(&event);
        } else {
            assert!(is_preview(&event, replacement), "{event:?}");
        }
    }
}

#[tokio::test]
async fn scoped_metadata_replaces_older_work_in_the_same_view() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("entry.txt");
    std::fs::write(&path, "metadata").unwrap();
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(PreviewModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let send = |view| {
        let request = core.next_request_id();
        core.send(
            Command::LoadMetadata {
                session,
                location: LocationRef::local(&path),
                request,
            }
            .in_view(view),
        )
        .unwrap();
        request
    };

    let (entered, mut release) = provider.hold(Call::Metadata, &path);
    let stale = send(crate::ViewId(1));
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let (entered, independent_release) = provider.hold(Call::Metadata, &path);
    let independent = send(crate::ViewId(2));
    timeout(TIMEOUT, entered).await.unwrap().unwrap();

    let replacement = send(crate::ViewId(1));
    next_event(
        &events,
        |event| matches!(event, Event::MetadataLoaded { request, .. } if *request == replacement),
    )
    .await;
    timeout(TIMEOUT, release.closed())
        .await
        .expect("prior metadata read should be cancelled");
    independent_release.send(()).unwrap();
    next_event(&events, |event| {
        assert!(!matches!(event, Event::MetadataLoaded { request, .. } if *request == stale));
        matches!(event, Event::MetadataLoaded { request, .. } if *request == independent)
    })
    .await;
}
