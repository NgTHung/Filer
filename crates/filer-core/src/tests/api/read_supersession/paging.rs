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
