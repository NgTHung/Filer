use super::*;
use crate::modules::git_decorations::{
    GitDecorationRequest, GitDecorationTarget, GitDecorationsModule, GitStatusBackend,
    GitStatusResult,
};
use crate::{CancelSignal, CoreError, ViewId};
use std::path::Path;
use tokio::sync::oneshot;

struct LateGitBackend {
    held: std::path::PathBuf,
    entered: flume::Sender<(CancelSignal, oneshot::Sender<()>)>,
    returned: flume::Sender<()>,
}

#[async_trait::async_trait]
impl GitStatusBackend for LateGitBackend {
    async fn status(
        &self,
        parent: &Path,
        _visible: &[GitDecorationTarget],
        cancel: &CancelSignal,
    ) -> Result<GitStatusResult, CoreError> {
        if parent == self.held {
            let (release, resume) = oneshot::channel();
            self.entered.send((cancel.clone(), release)).unwrap();
            tokio::select! {
                result = resume => result.unwrap(),
                _ = cancel.cancelled() => {}
            }
            self.returned.send(()).unwrap();
        }
        Ok(GitStatusResult {
            repository: None,
            decorations: Vec::new(),
        })
    }
}

#[tokio::test]
async fn git_replaces_only_its_own_view_and_rejects_a_late_result() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a");
    let b = root.path().join("b");
    let (entered, status) = flume::unbounded();
    let (returned, backend_done) = flume::unbounded();
    let core = FilerCore::new();
    core.load(GitDecorationsModule::with_backend(Arc::new(
        LateGitBackend {
            held: a.clone(),
            entered,
            returned,
        },
    )));
    let events = core.event_receiver();
    let session = create_session(&core, &events).await;
    let send_status = |path: &Path, view| {
        let request = core.next_request_id();
        core.send(
            Command::Extension {
                key: "git.status".into(),
                payload: Arc::new(GitDecorationRequest {
                    parent: LocationRef::local(path),
                    visible: Vec::new(),
                    request,
                }),
                session,
            }
            .in_view(view),
        )
        .unwrap();
        request
    };
    let is_result = |event: &Event, id| matches!(event, Event::FileDecorationsUpdated { request, session: actual, .. } if *request == id && *actual == session);

    let first = send_status(&a, ViewId(1));
    let (cancel, release) = timeout(TIMEOUT, status.recv_async())
        .await
        .unwrap()
        .unwrap();
    let second = send_status(&b, ViewId(2));
    next_event(&events, |event| is_result(event, second)).await;
    assert!(!cancel.is_cancelled());
    release.send(()).unwrap();
    next_event(&events, |event| is_result(event, first)).await;
    backend_done.try_recv().unwrap();

    let stale = send_status(&a, ViewId(1));
    let (cancel, release) = timeout(TIMEOUT, status.recv_async())
        .await
        .unwrap()
        .unwrap();
    let replacement = send_status(&b, ViewId(1));
    timeout(TIMEOUT, cancel.cancelled()).await.unwrap();
    timeout(TIMEOUT, backend_done.recv_async())
        .await
        .unwrap()
        .unwrap();
    assert!(release.is_closed());
    let mut pending = std::collections::HashSet::from([stale, replacement]);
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
            assert!(is_result(&event, replacement), "{event:?}");
        }
    }

    let closing = send_status(&a, ViewId(1));
    let (_cancel, _release) = timeout(TIMEOUT, status.recv_async())
        .await
        .unwrap()
        .unwrap();
    core.send(Command::DestroySession(session)).unwrap();
    let event = next_event(&events, |event| {
        read_terminal(event).is_some() || matches!(event, Event::SessionDestroyed(_))
    })
    .await;
    assert_eq!(read_terminal(&event), Some((session, closing)));
    assert_cancelled(&event);
    let event = next_event(&events, |event| {
        read_terminal(event).is_some() || matches!(event, Event::SessionDestroyed(_))
    })
    .await;
    assert!(
        matches!(event, Event::SessionDestroyed(owner) if owner == session),
        "{event:?}"
    );
}
