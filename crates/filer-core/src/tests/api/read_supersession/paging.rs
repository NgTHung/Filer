use super::*;
use crate::{DirectoryPageState, RequestId};

#[tokio::test]
async fn a_running_continuation_can_overlap_another_valid_chain() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a");
    let b = root.path().join("b");
    for path in [&a, &b] {
        std::fs::create_dir(path).unwrap();
        std::fs::write(path.join("first.txt"), "").unwrap();
        std::fs::write(path.join("second.txt"), "").unwrap();
    }
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(ScanModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let scan = |path: &std::path::Path, load| {
        let request = core.next_request_id();
        core.send(Command::Scan {
            location: LocationRef::local(path),
            session,
            pipeline: Default::default(),
            load,
            request,
        })
        .unwrap();
        request
    };

    let a_first = scan(&a, DirectoryLoadOptions::page(1));
    let cursor = page(&events, a_first, 0).await.next_cursor.unwrap();
    let (entered, release) = provider.hold(Call::List, &a);
    let a_next = scan(&a, DirectoryLoadOptions::page_after(1, cursor));
    timeout(TIMEOUT, entered).await.unwrap().unwrap();

    let b_first = scan(&b, DirectoryLoadOptions::page(1));
    let cursor = page(&events, b_first, 0).await.next_cursor.unwrap();
    let b_next = scan(&b, DirectoryLoadOptions::page_after(1, cursor));
    assert!(page(&events, b_next, 1).await.complete);

    assert!(release.send(()).is_ok());
    assert!(page(&events, a_next, 1).await.complete);
}

async fn page(events: &flume::Receiver<Event>, id: RequestId, start: usize) -> DirectoryPageState {
    let event = next_event(events, |event| match event {
        Event::DirectoryPageLoaded { request, .. } => *request == id,
        Event::Error {
            request: Some(request),
            ..
        } if *request == id => {
            panic!("directory read failed: {event:?}");
        }
        _ => false,
    })
    .await;
    let Event::DirectoryPageLoaded { page, .. } = event else {
        unreachable!()
    };
    assert_eq!(page.start_index, start);
    assert_eq!(page.page_count, 1);
    page
}

#[derive(Clone, Copy)]
enum Stop {
    Cancel,
    Replace,
    Close,
}

async fn interrupt_page(call: Call, stop: Stop) {
    let root = tempfile::tempdir().unwrap();
    let provider = Arc::new(GatedProvider::default());
    let core = FilerCore::new();
    core.load(ScanModule::new(provider.clone()));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let scan = || {
        let request = core.next_request_id();
        core.send(Command::Scan {
            location: LocationRef::local(root.path()),
            session,
            pipeline: Default::default(),
            load: DirectoryLoadOptions::page(1),
            request,
        })
        .unwrap();
        request
    };
    let (entered, mut release) = provider.hold(call, root.path());
    let first = scan();
    timeout(TIMEOUT, entered).await.unwrap().unwrap();
    let mut replacement = None;
    match stop {
        Stop::Cancel => core.send(Command::CancelScan { session }).unwrap(),
        Stop::Replace => replacement = Some(scan()),
        Stop::Close => core.send(Command::DestroySession(session)).unwrap(),
    }
    timeout(TIMEOUT, release.closed())
        .await
        .expect("provider call survived cancellation");

    let mut cancelled = false;
    loop {
        let event = next_event(&events, |event| {
            read_terminal(event).is_some() || matches!(event, Event::SessionDestroyed(_))
        })
        .await;
        if let Event::SessionDestroyed(owner) = event {
            assert_eq!(owner, session);
            assert!(cancelled && replacement.is_none());
            break;
        }
        let (owner, request) = read_terminal(&event).unwrap();
        assert_eq!(owner, session);
        if request == first {
            assert!(!cancelled, "duplicate terminal: {event:?}");
            assert_cancelled(&event);
            cancelled = true;
        } else {
            assert_eq!(replacement.take(), Some(request));
            assert!(matches!(event, Event::DirectoryPageLoaded { .. }));
        }
        if cancelled && replacement.is_none() && !matches!(stop, Stop::Close) {
            core.send(Command::DestroySession(session)).unwrap();
        }
    }
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn stalled_listing_open_releases_on_cancel_replacement_and_close() {
    for stop in [Stop::Cancel, Stop::Replace, Stop::Close] {
        interrupt_page(Call::OpenListing, stop).await;
    }
}

#[tokio::test]
async fn stalled_batch_releases_on_cancel_replacement_and_close() {
    for stop in [Stop::Cancel, Stop::Replace, Stop::Close] {
        interrupt_page(Call::NextBatch, stop).await;
    }
}
