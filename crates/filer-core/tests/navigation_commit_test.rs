use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use filer_core::model::directory::DEFAULT_DIRECTORY_PAGE_SIZE;
use filer_core::model::progress::ProgressStatus;
use filer_core::model::session::SessionId;
use filer_core::modules::navigation::NavigationModule;
use filer_core::modules::navigation::navigator::{NavCommand, NavState};
use filer_core::modules::scan::ScanModule;
use filer_core::{
    Capabilities, Command, CoreError, DirectoryLoadOptions, ErrorCode, Event, FilerCore,
    FsProvider, LocationRef, NodeEntry, PipelineConfig, ProviderCx, RequestId, ViewId,
};
use flume::{Receiver, Sender};
use tokio::sync::Notify;
use tokio::time::{Instant, timeout, timeout_at};

mod support;

const TIMEOUT: Duration = Duration::from_secs(2);

async fn event_matching<T>(
    events: &Receiver<Event>,
    mut matches: impl FnMut(Event) -> Option<T>,
) -> T {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match timeout_at(deadline, events.recv_async()).await {
            Ok(Ok(event)) => {
                if let Some(value) = matches(event) {
                    return value;
                }
            }
            other => panic!("expected matching event, got {other:?}"),
        }
    }
}

fn listing(
    event: &Event,
    session: SessionId,
    request: RequestId,
) -> Option<Result<LocationRef, ErrorCode>> {
    match event {
        Event::DirectoryPageLoaded {
            session: owner,
            request: loaded,
            parent,
            ..
        }
        | Event::DirectoryLoaded {
            session: owner,
            request: loaded,
            parent,
            ..
        } if *owner == session && *loaded == request => Some(Ok(parent.clone())),
        Event::Error {
            session: owner,
            request: Some(failed),
            code,
            ..
        } if *owner == session && *failed == request => Some(Err(*code)),
        _ => None,
    }
}

async fn directory_result(
    events: &Receiver<Event>,
    session: SessionId,
    request: RequestId,
) -> Result<LocationRef, ErrorCode> {
    event_matching(events, |event| listing(&event, session, request)).await
}

async fn snapshot(events: &Receiver<Event>, session: SessionId) -> NavState {
    event_matching(events, |event| match event {
        Event::CurrentNavigateState {
            session: owner,
            state,
        } if owner == session => Some(state),
        _ => None,
    })
    .await
}

fn navigate(core: &FilerCore, session: SessionId, path: impl AsRef<Path>) -> RequestId {
    let request = core.next_request_id();
    core.send(Command::Navigate {
        session,
        request,
        location: LocationRef::local(path.as_ref()),
    })
    .unwrap();
    request
}

fn build_core(provider: Arc<dyn FsProvider>) -> (FilerCore, Sender<NavCommand>) {
    let core = FilerCore::new();
    let scan = ScanModule::new(provider);
    let nav = NavigationModule::new(scan.sender());
    let nav_commands = nav.sender();
    core.load(nav);
    core.load(scan);
    (core, nav_commands)
}

#[tokio::test]
async fn refresh_keeps_the_current_directory_after_a_missing_target() {
    let temp = tempfile::tempdir().unwrap();
    let current = LocationRef::local(temp.path());
    let missing = LocationRef::local(temp.path().join("missing"));
    let core = FilerCore::with_defaults();
    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;

    let request = core.next_request_id();
    core.send(Command::Navigate {
        location: current.clone(),
        session,
        request,
    })
    .unwrap();
    assert_eq!(
        directory_result(&events, session, request).await,
        Ok(current.clone())
    );

    let request = core.next_request_id();
    core.send(Command::Navigate {
        location: missing,
        session,
        request,
    })
    .unwrap();
    assert_eq!(
        directory_result(&events, session, request).await,
        Err(ErrorCode::PathNotFound)
    );

    let request = core.next_request_id();
    core.send(Command::Refresh { session, request }).unwrap();
    assert_eq!(
        directory_result(&events, session, request).await,
        Ok(current)
    );
}

#[derive(Default)]
struct NavigationProvider {
    denied: Mutex<Option<PathBuf>>,
    entered: Notify,
    release: Notify,
    slow_entries: Vec<NodeEntry>,
    slow_started: AtomicBool,
}

#[async_trait]
impl FsProvider for NavigationProvider {
    fn scheme(&self) -> &'static str {
        "file"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            read: true,
            write: false,
            watch: false,
            search: false,
        }
    }

    async fn list(&self, path: &Path, _: &ProviderCx<'_>) -> Result<Vec<NodeEntry>, CoreError> {
        let slow = path == Path::new("/slow");
        if slow && !self.slow_started.swap(true, Ordering::Relaxed) {
            self.entered.notify_one();
            self.release.notified().await;
        }
        if self.denied.lock().unwrap().as_deref() == Some(path) {
            return Err(CoreError::permission_denied(path));
        }
        Ok(if slow {
            self.slow_entries.clone()
        } else {
            Vec::new()
        })
    }

    async fn read(&self, path: &Path, _: &ProviderCx<'_>) -> Result<Vec<u8>, CoreError> {
        Err(CoreError::not_found(path))
    }

    async fn read_range(
        &self,
        path: &Path,
        _: u64,
        _: u64,
        _: &ProviderCx<'_>,
    ) -> Result<Vec<u8>, CoreError> {
        Err(CoreError::not_found(path))
    }

    async fn exists(&self, _: &Path, _: &ProviderCx<'_>) -> Result<bool, CoreError> {
        Ok(true)
    }

    async fn metadata(&self, path: &Path, _: &ProviderCx<'_>) -> Result<NodeEntry, CoreError> {
        Err(CoreError::not_found(path))
    }
}

#[tokio::test]
async fn permission_errors_preserve_both_history_directions() {
    let provider = Arc::new(NavigationProvider::default());
    let (core, _) = build_core(provider.clone());
    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;

    for path in ["/first", "/parent/current"] {
        let request = navigate(&core, session, path);
        assert_eq!(
            directory_result(&events, session, request).await,
            Ok(LocationRef::local(path))
        );
    }

    for (target, current, command) in [
        (
            "/first",
            "/parent/current",
            Command::NavigateBack {
                session,
                request: core.next_request_id(),
            },
        ),
        (
            "/parent",
            "/parent/current",
            Command::NavigateUp {
                session,
                request: core.next_request_id(),
            },
        ),
        (
            "/denied",
            "/first",
            Command::Navigate {
                session,
                request: core.next_request_id(),
                location: LocationRef::local("/denied"),
            },
        ),
        (
            "/parent/current",
            "/first",
            Command::NavigateForward {
                session,
                request: core.next_request_id(),
            },
        ),
    ] {
        if matches!(command, Command::Navigate { .. }) {
            *provider.denied.lock().unwrap() = None;
            let request = core.next_request_id();
            core.send(Command::NavigateBack { session, request })
                .unwrap();
            assert_eq!(
                directory_result(&events, session, request).await,
                Ok(LocationRef::local("/first"))
            );
        }
        let request = command.request_id().unwrap();
        *provider.denied.lock().unwrap() = Some(target.into());
        core.send(command).unwrap();
        assert_eq!(
            directory_result(&events, session, request).await,
            Err(ErrorCode::PermissionDenied)
        );

        let request = core.next_request_id();
        core.send(Command::Refresh { session, request }).unwrap();
        assert_eq!(
            directory_result(&events, session, request).await,
            Ok(LocationRef::local(current))
        );
    }

    *provider.denied.lock().unwrap() = None;
    let request = core.next_request_id();
    core.send(Command::NavigateForward { session, request })
        .unwrap();
    assert_eq!(
        directory_result(&events, session, request).await,
        Ok(LocationRef::local("/parent/current"))
    );
}

#[tokio::test]
async fn parent_navigation_stops_at_absolute_and_relative_roots() {
    let provider = support::provider::MemoryProvider::directories(false);
    let (core, _) = build_core(Arc::new(provider.clone()));
    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;

    for path in [std::path::MAIN_SEPARATOR_STR, "tests"] {
        let request = navigate(&core, session, path);
        assert_eq!(
            directory_result(&events, session, request).await,
            Ok(LocationRef::local(path))
        );
        assert!(!snapshot(&events, session).await.can_up);

        let request = core.next_request_id();
        core.send(Command::NavigateUp { session, request }).unwrap();
        assert_eq!(
            directory_result(&events, session, request).await,
            Err(ErrorCode::NavigationUnavailable)
        );
    }
    assert!(
        provider
            .get_list_calls()
            .iter()
            .all(|path| !path.as_os_str().is_empty())
    );
}

#[tokio::test]
async fn navigation_snapshot_waits_for_the_correlated_listing() {
    let provider = Arc::new(NavigationProvider::default());
    let (core, _) = build_core(provider.clone());
    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;

    let request = navigate(&core, session, "/slow");
    timeout(TIMEOUT, provider.entered.notified()).await.unwrap();

    let config = PipelineConfig::with_default_sort();
    core.send(Command::SetPipeline {
        session,
        config: config.clone(),
    })
    .unwrap();
    let pending = event_matching(&events, |event| match event {
        Event::CurrentNavigateState {
            session: owner,
            state,
        } if owner == session => {
            assert_eq!(state.current, None);
            (state.pipeline == config).then_some(state)
        }
        _ => None,
    })
    .await;
    assert!(!pending.can_back);

    provider.release.notify_one();
    let result = event_matching(&events, |event| {
        assert!(
            !matches!(event, Event::CurrentNavigateState { session: owner, .. } if owner == session)
        );
        listing(&event, session, request)
    })
    .await;
    assert_eq!(result, Ok(LocationRef::local("/slow")));
    assert_eq!(
        snapshot(&events, session).await.current,
        Some(LocationRef::local("/slow"))
    );
}

#[tokio::test]
async fn superseded_navigation_cannot_commit_a_later_success() {
    let provider = Arc::new(NavigationProvider::default());
    let (core, _) = build_core(provider.clone());
    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;

    let slow = navigate(&core, session, "/slow");
    timeout(TIMEOUT, provider.entered.notified()).await.unwrap();
    let request = core.next_request_id();
    core.send(Command::NavigateBack { session, request })
        .unwrap();
    let mut cancelled = false;
    let result = event_matching(&events, |event| {
        if let Some(result) = listing(&event, session, slow) {
            assert_eq!(result, Err(ErrorCode::Cancelled));
            assert!(!cancelled, "duplicate navigation terminal result");
            cancelled = true;
        }
        listing(&event, session, request)
    })
    .await;
    assert_eq!(result, Err(ErrorCode::NavigationUnavailable));
    if !cancelled {
        assert_eq!(
            directory_result(&events, session, slow).await,
            Err(ErrorCode::Cancelled)
        );
    }

    let request = navigate(&core, session, "/next");
    assert_eq!(
        directory_result(&events, session, request).await,
        Ok(LocationRef::local("/next"))
    );
    let request = core.next_request_id();
    core.send(Command::NavigateBack { session, request })
        .unwrap();
    assert_eq!(
        directory_result(&events, session, request).await,
        Err(ErrorCode::NavigationUnavailable)
    );
}

#[tokio::test]
async fn a_newer_initial_scan_supersedes_navigation_in_the_same_view() {
    let provider = Arc::new(NavigationProvider::default());
    let (core, _) = build_core(provider.clone());
    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;

    let stale = navigate(&core, session, "/slow");
    timeout(TIMEOUT, provider.entered.notified()).await.unwrap();
    let scan = core.next_request_id();
    core.send(Command::Scan {
        location: LocationRef::local("/second"),
        session,
        request: scan,
        load: DirectoryLoadOptions::default(),
        pipeline: PipelineConfig::new(),
    })
    .unwrap();

    let mut cancelled = false;
    let result = event_matching(&events, |event| {
        if let Some(result) = listing(&event, session, stale) {
            assert_eq!(result, Err(ErrorCode::Cancelled));
            assert!(!cancelled, "duplicate navigation terminal result");
            cancelled = true;
        }
        listing(&event, session, scan)
    })
    .await;
    assert_eq!(result, Ok(LocationRef::local("/second")));
    if !cancelled {
        assert_eq!(
            directory_result(&events, session, stale).await,
            Err(ErrorCode::Cancelled)
        );
    }

    core.send(Command::SetPipeline {
        session,
        config: PipelineConfig::with_default_sort(),
    })
    .unwrap();
    assert_eq!(snapshot(&events, session).await.current, None);
}

#[tokio::test]
async fn a_watch_change_to_the_previous_location_preserves_the_new_cursor() {
    let provider = Arc::new(NavigationProvider {
        slow_entries: (0..=DEFAULT_DIRECTORY_PAGE_SIZE)
            .map(|index| support::nodes::file(&format!("entry-{index}.txt"), "/slow", 0))
            .collect(),
        ..NavigationProvider::default()
    });
    let (core, nav_commands) = build_core(provider.clone());

    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;
    let current = navigate(&core, session, "/current");
    assert_eq!(
        directory_result(&events, session, current).await,
        Ok(LocationRef::local("/current"))
    );
    snapshot(&events, session).await;

    let pending = navigate(&core, session, "/slow");
    timeout(TIMEOUT, provider.entered.notified()).await.unwrap();
    nav_commands
        .send(NavCommand::Invalidate(LocationRef::local("/current")))
        .unwrap();
    nav_commands
        .send(NavCommand::GetState(session, ViewId::DEFAULT))
        .unwrap();
    assert_eq!(
        snapshot(&events, session).await.current,
        Some(LocationRef::local("/current"))
    );

    provider.release.notify_one();
    let mut first_page = None;
    event_matching(&events, |event| match event {
        Event::DirectoryPageLoaded { request, page, .. } if request == pending => {
            first_page = Some(page);
            None
        }
        Event::ProgressUpdated { scope, snapshot }
            if scope.request == Some(pending) && snapshot.status == ProgressStatus::Completed =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    let cursor = first_page.unwrap().next_cursor.unwrap();

    let request = core.next_request_id();
    core.send(Command::Scan {
        location: LocationRef::local("/slow"),
        session,
        request,
        load: DirectoryLoadOptions::page_after(DEFAULT_DIRECTORY_PAGE_SIZE, cursor),
        pipeline: PipelineConfig::new(),
    })
    .unwrap();
    assert_eq!(
        directory_result(&events, session, request).await,
        Ok(LocationRef::local("/slow"))
    );
}

#[tokio::test]
async fn a_watch_change_refreshes_the_location_retained_after_navigation_fails() {
    let provider = Arc::new(NavigationProvider::default());
    let (core, nav_commands) = build_core(provider.clone());

    let events = core.event_receiver();
    let session = support::create_session(&core, &events, TIMEOUT).await;
    let current = navigate(&core, session, "/current");
    assert_eq!(
        directory_result(&events, session, current).await,
        Ok(LocationRef::local("/current"))
    );
    snapshot(&events, session).await;

    let pending = navigate(&core, session, "/slow");
    timeout(TIMEOUT, provider.entered.notified()).await.unwrap();
    nav_commands
        .send(NavCommand::Invalidate(LocationRef::local("/current")))
        .unwrap();
    nav_commands
        .send(NavCommand::GetState(session, ViewId::DEFAULT))
        .unwrap();
    assert_eq!(
        snapshot(&events, session).await.current,
        Some(LocationRef::local("/current"))
    );

    *provider.denied.lock().unwrap() = Some("/slow".into());
    provider.release.notify_one();
    assert_eq!(
        directory_result(&events, session, pending).await,
        Err(ErrorCode::PermissionDenied)
    );
    let refreshed = event_matching(&events, |event| match event {
        Event::DirectoryPageLoaded {
            parent,
            refresh_of: Some(origin),
            ..
        } if origin == current => Some(parent),
        _ => None,
    })
    .await;
    assert_eq!(refreshed, LocationRef::local("/current"));
}
