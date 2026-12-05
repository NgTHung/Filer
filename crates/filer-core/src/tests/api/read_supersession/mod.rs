//! # Read supersession
//!
//! Provider and event barriers let competing reads overlap through the public
//! command channel without depending on filesystem speed.

use std::sync::Arc;

use crate::model::fs_change::FsChangeKind;
use crate::modules::navigation::NavigationModule;
use crate::modules::navigation::navigator::NavCommand;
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

use support::{Call, GatedProvider, InjectedWatch, TIMEOUT, next_event};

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
async fn a_watched_change_refreshes_after_the_pending_navigation_page() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let location = LocationRef::local(path);
    let provider = Arc::new(GatedProvider::default());
    let scan = ScanModule::new(provider.clone());
    let nav = NavigationModule::new(scan.sender());
    let nav_tx = nav.sender();
    let (watch_tx, watch_rx) = flume::bounded(1);
    let watch = WatchModule::with_refresh(Arc::new(InjectedWatch(watch_tx)), nav.sender());
    let core = FilerCore::new();
    core.load(scan);
    core.load(nav);
    core.load(watch);
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let other_session = create_session(&core, &events).await;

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
    let (entered, release) = provider.hold(Call::List, path);
    let request = core.next_request_id();
    core.send(Command::Navigate {
        location,
        session,
        request,
    })
    .unwrap();
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let is_state = |event: &Event| matches!(event, Event::CurrentNavigateState { session: actual, .. } if *actual == session);
    next_event(&events, is_state).await;
    for file in ["first.txt", "second.txt"] {
        changes
            .send(FsChange {
                path: path.join(file),
                kind: FsChangeKind::Created,
            })
            .unwrap();
        next_event(
            &events,
            |event| matches!(event, Event::FsChanged { session: actual, .. } if *actual == session),
        )
        .await;
    }
    // The second change fences the first invalidation on the navigator channel.
    nav_tx
        .send(NavCommand::GetState(session, Default::default()))
        .unwrap();
    next_event(&events, is_state).await;
    let fence = core.next_request_id();
    core.send(Command::Scan {
        location: LocationRef::local(path),
        session: other_session,
        pipeline: Default::default(),
        load: DirectoryLoadOptions::default(),
        request: fence,
    })
    .unwrap();
    next_event(
        &events,
        |event| {
            assert!(!matches!(event, Event::DirectoryPageLoaded { session: actual, .. } if *actual == session), "a refresh completed while the client listing was held");
            matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == fence)
        },
    )
    .await;
    let _ = release.send(());
    let is_page = |event: &Event| matches!(event, Event::DirectoryPageLoaded { session: actual, .. } if *actual == session);
    let first = next_event(&events, is_page).await;
    assert!(
        matches!(first, Event::DirectoryPageLoaded { request: actual, .. } if actual == request),
        "{first:?}"
    );
    let refresh = next_event(&events, is_page).await;
    assert!(
        matches!(refresh, Event::DirectoryPageLoaded { request: actual, .. } if actual != request),
        "{refresh:?}"
    );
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
    next_event(&events, |event| {
        assert!(!is_preview(event, stale));
        is_preview(event, replacement)
    })
    .await;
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
