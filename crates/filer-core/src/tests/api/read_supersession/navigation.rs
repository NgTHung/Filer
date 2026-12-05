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
