use super::*;
use crate::modules::search::SearchModule;
use crate::{RequestId, ViewId};

#[tokio::test]
async fn replacing_a_query_leaves_the_same_view_in_another_session_active() {
    let root = tempfile::tempdir().unwrap();
    let make_root = |name: &str| {
        let directory = root.path().join(name);
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join(format!("{name}.txt")), name).unwrap();
        directory
    };
    let old = make_root("old");
    let latest = make_root("latest");
    let other = make_root("other");

    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(SearchModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let other_session = create_session(&core, &events).await;
    let search = |path: &std::path::Path, query: &str, session| {
        let request = core.next_request_id();
        core.send(
            Command::Search {
                query: query.into(),
                root: LocationRef::local(path),
                session,
                request,
            }
            .in_view(ViewId(3)),
        )
        .unwrap();
        request
    };
    let result = |event: &Event, id: RequestId, owner, location: LocationRef| match event {
        Event::SearchResults {
            session: actual,
            request,
            complete: true,
            matches,
        } if *request == id && *actual == owner => {
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0].location, location);
            true
        }
        _ => false,
    };

    let (old_entered, mut old_release) = provider.hold(Call::List, &old);
    let (other_entered, other_release) = provider.hold(Call::List, &other);
    let stale = search(&old, "old", session);
    let independent = search(&other, "other", other_session);
    timeout(TIMEOUT, old_entered).await.unwrap().unwrap();
    timeout(TIMEOUT, other_entered).await.unwrap().unwrap();

    let replacement = search(&latest, "latest", session);
    timeout(TIMEOUT, old_release.closed()).await.unwrap();
    let reject_stale = |event: &Event| {
        assert!(!matches!(event, Event::SearchResults { request, .. } if *request == stale));
    };
    next_event(&events, |event| {
        reject_stale(event);
        result(
            event,
            replacement,
            session,
            LocationRef::local(latest.join("latest.txt")),
        )
    })
    .await;
    assert!(other_release.send(()).is_ok());
    next_event(&events, |event| {
        reject_stale(event);
        result(
            event,
            independent,
            other_session,
            LocationRef::local(other.join("other.txt")),
        )
    })
    .await;
}
