use super::*;
use crate::ViewId;
use crate::modules::operations::OperationsModule;
use crate::modules::search::SearchModule;

#[tokio::test]
async fn view_and_session_cleanup_leave_an_accepted_copy_running() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    let destination = root.path().join("destination");
    for path in [&first, &second, &destination] {
        std::fs::create_dir(path).unwrap();
    }
    let source = root.path().join("source.txt");
    std::fs::write(&source, "accepted contents").unwrap();

    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(ScanModule::new(provider.clone()));
    core.load(OperationsModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let operation = core.next_operation_id();
    let (copy_entered, copy_release) = provider.hold(Call::Copy, &source);
    core.send(Command::Copy {
        sources: vec![LocationRef::local(&source)],
        destination: LocationRef::local(&destination),
        session,
        request: core.next_request_id(),
        operation,
    })
    .unwrap();
    next_event(&events, |event| matches!(event, Event::OperationAccepted { operation: actual, .. } if *actual == operation)).await;
    timeout(TIMEOUT, copy_entered).await.unwrap().unwrap();

    let scan = |path: &std::path::Path, view| {
        let (entered, release) = provider.hold(Call::List, path);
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
        (entered, release, request)
    };
    let (first_entered, mut first_release, first_id) = scan(&first, ViewId(1));
    let (second_entered, mut second_release, second_id) = scan(&second, ViewId(2));
    timeout(TIMEOUT, first_entered).await.unwrap().unwrap();
    timeout(TIMEOUT, second_entered).await.unwrap().unwrap();

    core.send(Command::CancelScan { session }.in_view(ViewId(1)))
        .unwrap();
    timeout(TIMEOUT, first_release.closed()).await.unwrap();
    assert!(!second_release.is_closed());
    assert!(!copy_release.is_closed());

    let close = core.next_request_id();
    core.send(Command::CloseView {
        session,
        view: ViewId(1),
        request: close,
    })
    .unwrap();
    let mut pending = std::collections::HashSet::from([first_id, second_id]);
    next_event(&events, |event| {
        if let Some((owner, request)) = read_terminal(event) {
            assert_eq!((owner, request), (session, first_id));
            assert!(pending.remove(&request));
            assert_cancelled(event);
        }
        matches!(event, Event::ViewClosed { request, .. } if *request == close)
    })
    .await;
    assert!(!second_release.is_closed());
    assert!(!copy_release.is_closed());

    core.send(Command::DestroySession(session)).unwrap();
    timeout(TIMEOUT, second_release.closed()).await.unwrap();
    assert!(copy_release.send(()).is_ok());
    let mut copied = false;
    loop {
        match next_event(&events, |_| true).await {
            Event::SessionDestroyed(actual) if actual == session => break,
            Event::OperationComplete {
                operation_id,
                success: true,
                ..
            } if operation_id == operation => copied = true,
            event => {
                if let Some((owner, request)) = read_terminal(&event) {
                    assert_eq!(owner, session);
                    assert!(
                        pending.remove(&request),
                        "duplicate or unexpected result: {event:?}"
                    );
                    assert_cancelled(&event);
                }
            }
        }
    }
    assert!(copied);
    assert!(
        pending.is_empty(),
        "missing cancellation events: {pending:?}"
    );
    assert_eq!(
        std::fs::read_to_string(destination.join("source.txt")).unwrap(),
        "accepted contents"
    );
}

#[tokio::test]
async fn session_close_settles_metadata_and_search_but_preserves_a_completed_read() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("entry.txt");
    let unknown = root.path().join("entry.unknown-extension");
    std::fs::write(&file, "contents").unwrap();
    std::fs::write(&unknown, "contents").unwrap();
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(PreviewModule::new(provider.clone()));
    core.load(SearchModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;

    let finished = core.next_request_id();
    let metadata = |request| Command::LoadMetadata {
        location: LocationRef::local(&file),
        session,
        request,
    };
    core.send(metadata(finished)).unwrap();
    let result = next_event(&events, |event| {
        read_terminal(event) == Some((session, finished))
    })
    .await;
    assert!(matches!(result, Event::MetadataLoaded { .. }));

    let requests = [
        core.next_request_id(),
        core.next_request_id(),
        core.next_request_id(),
    ];
    let reads = [
        (Call::Metadata, file.as_path(), metadata(requests[0])),
        (
            Call::Preview,
            unknown.as_path(),
            Command::LoadExtendedMetadata {
                location: LocationRef::local(&unknown),
                session,
                request: requests[1],
            },
        ),
        (
            Call::List,
            root.path(),
            Command::Search {
                query: "entry".into(),
                root: LocationRef::local(root.path()),
                session,
                request: requests[2],
            },
        ),
    ];
    let mut releases = Vec::new();
    for (call, path, command) in reads {
        let (entered, release) = provider.hold(call, path);
        core.send(command).unwrap();
        timeout(TIMEOUT, entered).await.unwrap().unwrap();
        releases.push(release);
    }
    core.send(Command::DestroySession(session)).unwrap();

    let mut pending = std::collections::HashSet::from(requests);
    loop {
        let event = next_event(&events, |_| true).await;
        if matches!(event, Event::SessionDestroyed(owner) if owner == session) {
            break;
        }
        if let Some((owner, request)) = read_terminal(&event) {
            assert_eq!(owner, session);
            assert!(
                pending.remove(&request),
                "duplicate or unexpected result: {event:?}"
            );
            assert_cancelled(&event);
        }
    }
    assert!(
        pending.is_empty(),
        "missing cancellation events: {pending:?}"
    );
    assert!(releases.iter().all(|release| release.is_closed()));
}

#[tokio::test]
async fn a_provider_panic_reports_one_read_failure_and_preserves_shutdown_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(ScanModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let request = core.next_request_id();
    let (entered, release) = provider.hold(Call::OpenListing, root.path());
    core.send(Command::Scan {
        location: LocationRef::local(root.path()),
        session,
        pipeline: Default::default(),
        load: DirectoryLoadOptions::page(1),
        request,
    })
    .unwrap();
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    // Abandoning a live gate makes the provider panic on its next poll.
    drop(release);
    let event = next_event(&events, |event| read_terminal(event).is_some()).await;
    assert_eq!(read_terminal(&event), Some((session, request)));
    assert!(
        matches!(
            event,
            Event::Error {
                code: crate::ErrorCode::ActorFailed,
                ..
            }
        ),
        "{event:?}"
    );
    core.send(Command::DestroySession(session)).unwrap();
    next_event(&events, |event| {
        assert!(
            read_terminal(event).is_none(),
            "duplicate terminal: {event:?}"
        );
        matches!(event, Event::SessionDestroyed(owner) if *owner == session)
    })
    .await;
    let error = core.shutdown().await.unwrap_err();
    assert_eq!(error.code(), crate::ErrorCode::ActorFailed);
    assert!(
        error.to_string().contains("provider gate abandoned"),
        "{error}"
    );
}
