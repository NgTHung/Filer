use super::*;
use crate::ViewId;

#[tokio::test]
async fn navigation_replaces_its_view_and_refresh_uses_that_views_location() {
    let root = tempfile::tempdir().unwrap();
    let make_dir = |name: &str| {
        let path = root.path().join(name);
        std::fs::create_dir(&path).unwrap();
        path
    };
    let a = make_dir("a");
    let b = make_dir("b");
    let c = make_dir("c");
    let provider = Arc::new(GatedProvider::default());
    let scan = ScanModule::new(provider.clone());
    let nav = NavigationModule::new(scan.sender());
    let core = FilerCore::new();
    core.load(scan);
    core.load(nav);
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let navigate = |path: &std::path::Path, view| {
        let request = core.next_request_id();
        core.send(
            Command::Navigate {
                location: LocationRef::local(path),
                session,
                request,
            }
            .in_view(view),
        )
        .unwrap();
        request
    };

    let (entered, mut release) = provider.hold(Call::List, &a);
    let stale = navigate(&a, ViewId(1));
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let other = navigate(&b, ViewId(2));
    next_event(
        &events,
        |event| matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == other),
    )
    .await;
    assert!(!release.is_closed());

    let replacement = navigate(&c, ViewId(1));
    timeout(TIMEOUT, release.closed()).await.unwrap();
    next_event(&events, |event| {
        assert!(!matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == stale));
        matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == replacement)
    })
    .await;

    let request = core.next_request_id();
    core.send(Command::Refresh { session, request }.in_view(ViewId(2)))
        .unwrap();
    let result = next_event(&events, |event| {
        matches!(event, Event::DirectoryPageLoaded { request: actual, .. } if *actual == request)
    }).await;
    assert!(
        matches!(result, Event::DirectoryPageLoaded { parent, .. } if parent == LocationRef::local(&b))
    );
}

#[tokio::test]
async fn closing_a_view_stops_its_listing_and_releases_its_navigation_state() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let location = LocationRef::local(path);
    let WatchedView {
        provider,
        core,
        events,
        session,
        changes,
    } = watched_view(&location).await;

    let closed = ViewId(1);
    let open = ViewId(2);
    let navigate = |view| {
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
    let open_request = navigate(open);
    next_event(&events, |event| matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == open_request)).await;
    let (entered, mut release) = provider.hold(Call::List, path);
    let abandoned = navigate(closed);
    timeout(TIMEOUT, entered).await.unwrap().unwrap();

    let close = core.next_request_id();
    core.send(Command::CloseView {
        session,
        view: closed,
        request: close,
    })
    .unwrap();
    next_event(&events, |event| {
        matches!(event, Event::ViewClosed { session: owner, view, request }
        if *owner == session && *view == closed && *request == close)
    })
    .await;
    timeout(TIMEOUT, release.closed()).await.unwrap();

    let refresh = core.next_request_id();
    core.send(
        Command::Refresh {
            session,
            request: refresh,
        }
        .in_view(closed),
    )
    .unwrap();
    next_event(&events, |event| matches!(event, Event::Error { code: crate::ErrorCode::NavigationUnavailable, request: Some(request), .. }
        if *request == refresh)).await;

    changes
        .send(FsChange {
            path: path.join("entry.txt"),
            kind: FsChangeKind::Created,
        })
        .unwrap();
    next_event(&events, |event| {
        if let Event::DirectoryPageLoaded {
            view,
            request,
            refresh_of,
            ..
        } = event
        {
            assert_ne!(*view, closed);
            assert_ne!(*request, abandoned);
            assert_eq!(*refresh_of, Some(open_request));
            return true;
        }
        false
    })
    .await;
}

#[tokio::test]
async fn a_manual_refresh_supersedes_a_watch_refresh_without_an_unknown_request_error() {
    let root = tempfile::tempdir().unwrap();
    let location = LocationRef::local(root.path());
    let WatchedView {
        provider,
        core,
        events,
        session,
        changes,
    } = watched_view(&location).await;
    let first = core.next_request_id();
    core.send(Command::Navigate {
        location,
        session,
        request: first,
    })
    .unwrap();
    next_event(
        &events,
        |event| matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == first),
    )
    .await;

    let (entered, mut release) = provider.hold(Call::List, root.path());
    changes
        .send(FsChange {
            path: root.path().join("changed"),
            kind: FsChangeKind::Created,
        })
        .unwrap();
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let manual = core.next_request_id();
    core.send(Command::Refresh {
        session,
        request: manual,
    })
    .unwrap();
    timeout(TIMEOUT, release.closed()).await.unwrap();

    let event = next_event(&events, |event| read_terminal(event).is_some()).await;
    assert!(
        matches!(event, Event::DirectoryPageLoaded { request, refresh_of: None, .. } if request == manual),
        "{event:?}"
    );
    core.send(Command::DestroySession(session)).unwrap();
    next_event(&events, |event| {
        assert!(
            read_terminal(event).is_none(),
            "unexpected terminal: {event:?}"
        );
        matches!(event, Event::SessionDestroyed(owner) if *owner == session)
    })
    .await;
}
