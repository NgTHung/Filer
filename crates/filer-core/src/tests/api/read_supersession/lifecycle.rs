use super::*;
use crate::ViewId;
use crate::modules::operations::OperationsModule;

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
    next_event(
        &events,
        |event| matches!(event, Event::ViewClosed { request, .. } if *request == close),
    )
    .await;
    assert!(!second_release.is_closed());
    assert!(!copy_release.is_closed());

    core.send(Command::DestroySession(session)).unwrap();
    timeout(TIMEOUT, second_release.closed()).await.unwrap();
    assert!(copy_release.send(()).is_ok());
    next_event(&events, |event| {
        assert!(!matches!(event, Event::SessionDestroyed(actual) if *actual == session));
        assert!(!matches!(event, Event::DirectoryPageLoaded { request, .. } if *request == first_id || *request == second_id));
        matches!(event, Event::OperationComplete { operation_id, success: true, .. } if *operation_id == operation)
    }).await;
    next_event(
        &events,
        |event| matches!(event, Event::SessionDestroyed(actual) if *actual == session),
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(destination.join("source.txt")).unwrap(),
        "accepted contents"
    );
}
