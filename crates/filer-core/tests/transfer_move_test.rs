use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use filer_core::modules::operations::OperationsModule;
use filer_core::services::dir_cache::{DirCache, SharedDirCache};
use filer_core::{
    Capabilities, Command, CoreError, ErrorCode, Event, FilerCore, FsProvider, ListingOptions,
    LocalFs, Location, LocationRef, NodeEntry, OperationId, OperationKind, ProgressStatus,
    ProviderCx, RequestId,
};
use tokio::sync::Notify;
use tokio::time::timeout;

mod support;

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct CrossDeviceProvider {
    local: LocalFs,
    interruption: Option<ErrorCode>,
    copying: Notify,
    deletes: Mutex<Vec<PathBuf>>,
}

#[async_trait::async_trait]
impl FsProvider for CrossDeviceProvider {
    fn scheme(&self) -> &'static str {
        self.local.scheme()
    }

    fn capabilities(&self) -> Capabilities {
        self.local.capabilities()
    }

    async fn list(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<Vec<NodeEntry>, CoreError> {
        let mut entries = self.local.list(path, cx).await?;
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    async fn metadata(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<NodeEntry, CoreError> {
        self.local.metadata(path, cx).await
    }

    async fn exists(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<bool, CoreError> {
        self.local.exists(path, cx).await
    }

    async fn mutation_target_exists(
        &self,
        path: &Path,
        cx: &ProviderCx<'_>,
    ) -> Result<bool, CoreError> {
        self.local.mutation_target_exists(path, cx).await
    }

    async fn read(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<Vec<u8>, CoreError> {
        self.local.read(path, cx).await
    }

    async fn read_range(
        &self,
        path: &Path,
        offset: u64,
        length: u64,
        cx: &ProviderCx<'_>,
    ) -> Result<Vec<u8>, CoreError> {
        self.local.read_range(path, offset, length, cx).await
    }

    async fn preflight_transfer(
        &self,
        src: &Path,
        dst: &Path,
        cx: &ProviderCx<'_>,
    ) -> Result<(), CoreError> {
        self.local.preflight_transfer(src, dst, cx).await
    }

    fn mutation_futures_can_be_dropped(&self) -> bool {
        self.local.mutation_futures_can_be_dropped()
    }

    async fn rename(&self, src: &Path, _dst: &Path, _cx: &ProviderCx<'_>) -> Result<(), CoreError> {
        Err(CoreError::from_io_error(
            io::Error::from(ErrorKind::CrossesDevices),
            src.to_path_buf(),
        ))
    }

    async fn copy(&self, src: &Path, dst: &Path, cx: &ProviderCx<'_>) -> Result<(), CoreError> {
        if src.file_name().is_some_and(|name| name == "second.txt") {
            match self.interruption {
                Some(ErrorCode::IoFailed) => {
                    return Err(CoreError::io(dst, "injected copy failure"));
                }
                Some(ErrorCode::Cancelled) => {
                    self.copying.notify_one();
                    cx.cancel.unwrap().cancelled().await;
                    return Err(CoreError::cancelled());
                }
                _ => {}
            }
        }
        self.local.copy(src, dst, cx).await
    }

    async fn mkdir(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<(), CoreError> {
        self.local.mkdir(path, cx).await
    }

    async fn delete(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<(), CoreError> {
        self.deletes.lock().unwrap().push(path.to_path_buf());
        self.local.delete(path, cx).await
    }
}

fn create_tree(root: &Path) -> PathBuf {
    let source = root.join("source");
    std::fs::create_dir_all(source.join("nested")).unwrap();
    std::fs::create_dir(source.join("empty")).unwrap();
    std::fs::write(source.join("nested/first.txt"), b"first").unwrap();
    std::fs::write(source.join("nested/second.txt"), b"second").unwrap();
    source
}

fn assert_tree(root: &Path) {
    assert_eq!(
        std::fs::read(root.join("nested/first.txt")).unwrap(),
        b"first"
    );
    assert_eq!(
        std::fs::read(root.join("nested/second.txt")).unwrap(),
        b"second"
    );
    assert!(root.join("empty").is_dir());
}

async fn start_move(
    core: &FilerCore,
    events: &flume::Receiver<Event>,
    sources: &[&Path],
    destination: &Path,
) -> Command {
    let command = Command::Move {
        session: support::create_session(core, events, TIMEOUT).await,
        request: RequestId::new(),
        operation: OperationId::new(),
        sources: sources
            .iter()
            .map(|&path| LocationRef::local(path))
            .collect(),
        destination: LocationRef::local(destination),
    };
    core.send(command.clone()).unwrap();
    command
}

async fn terminal(events: &flume::Receiver<Event>, command: &Command) -> Event {
    timeout(TIMEOUT, async {
        loop {
            let event = events.recv_async().await.unwrap();
            match event {
                Event::ProgressUpdated {
                    ref scope,
                    ref snapshot,
                } => {
                    assert_eq!(Some(scope.session), command.session_id());
                    assert_eq!(scope.request, command.request_id());
                    assert_eq!(scope.operation, command.operation_id());
                    assert!(matches!(
                        snapshot.status,
                        ProgressStatus::Running
                            | ProgressStatus::Completed
                            | ProgressStatus::Cancelled
                    ));
                }
                Event::Error {
                    session,
                    request,
                    operation,
                    ..
                } => {
                    assert_eq!(Some(session), command.session_id());
                    assert_eq!(request, command.request_id());
                    assert_eq!(operation, command.operation_id());
                    return event;
                }
                Event::OperationComplete {
                    session,
                    operation_id,
                    ..
                } => {
                    assert_eq!(Some(session), command.session_id());
                    assert_eq!(Some(operation_id), command.operation_id());
                    return event;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap()
}

async fn assert_move_completed(core: &FilerCore, source: &Path, destination: &Path) {
    let events = core.event_receiver();
    let command = start_move(core, &events, &[source], destination).await;
    let target = destination.join("source");
    let event = terminal(&events, &command).await;
    assert!(
        matches!(event, Event::OperationComplete {
        operation: OperationKind::Move, success: true, ref affected, ..
    } if *affected == [LocationRef::local(&target)]),
        "{event:?}"
    );
    assert_tree(&target);
    assert!(!source.exists());
}

#[tokio::test]
async fn provider_cross_device_move_copies_the_tree_and_invalidates_both_sides() {
    let root = tempfile::tempdir().unwrap();
    let source = create_tree(root.path());
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    let cache: SharedDirCache = Arc::new(Mutex::new(DirCache::new(64 * 1024)));
    let cached_paths = [
        root.path().to_path_buf(),
        source.join("nested"),
        destination.clone(),
        destination.join("source/nested"),
    ];
    for path in &cached_paths {
        cache
            .lock()
            .unwrap()
            .put(Location::local(path), ListingOptions::default(), vec![]);
    }
    let provider = Arc::new(CrossDeviceProvider::default());
    let core = FilerCore::new();
    core.load(OperationsModule::with_cache(
        provider.clone(),
        cache.clone(),
    ));

    assert_move_completed(&core, &source, &destination).await;
    assert_eq!(*provider.deletes.lock().unwrap(), [source]);
    assert!(cache.lock().unwrap().is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn failed_directory_copy_reports_the_destination_and_only_previously_removed_sources() {
    assert_interrupted_move(ErrorCode::IoFailed).await;
}

#[tokio::test]
async fn cancelled_directory_copy_preserves_the_source_and_reports_partial_destination() {
    assert_interrupted_move(ErrorCode::Cancelled).await;
}

#[cfg(unix)]
#[tokio::test]
async fn cross_device_directory_move_preserves_a_tree_containing_a_symlink() {
    let root = tempfile::tempdir().unwrap();
    let source = create_tree(root.path());
    let link = source.join("nested/link.txt");
    std::os::unix::fs::symlink("first.txt", &link).unwrap();
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    let provider = Arc::new(CrossDeviceProvider::default());
    let core = FilerCore::new();
    core.load(OperationsModule::new(provider.clone()));
    let events = core.event_receiver();
    let command = start_move(&core, &events, &[&source], &destination).await;

    let event = terminal(&events, &command).await;
    assert!(
        matches!(event, Event::Error {
            code: ErrorCode::UnsupportedOperation, affected: Some(ref affected), ..
        } if *affected == [LocationRef::local(destination.join("source"))]),
        "{event:?}"
    );
    assert_tree(&source);
    assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("first.txt"));
    assert!(provider.deletes.lock().unwrap().is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn cross_device_directory_move_rejects_an_existing_target_tree() {
    let root = tempfile::tempdir().unwrap();
    let source = create_tree(root.path());
    let destination = root.path().join("destination");
    let target = destination.join("source");
    std::fs::create_dir_all(target.join("nested")).unwrap();
    std::fs::hard_link(
        source.join("nested/first.txt"),
        target.join("nested/first.txt"),
    )
    .unwrap();
    let provider = Arc::new(CrossDeviceProvider::default());
    let core = FilerCore::new();
    core.load(OperationsModule::new(provider.clone()));
    let events = core.event_receiver();
    let command = start_move(&core, &events, &[&source], &destination).await;

    let event = terminal(&events, &command).await;
    assert!(
        matches!(event, Event::Error {
            code: ErrorCode::Collision, affected: Some(ref affected), ..
        } if affected.is_empty()),
        "{event:?}"
    );
    assert_tree(&source);
    assert!(provider.deletes.lock().unwrap().is_empty());
    assert!(!target.join("empty").exists());
    core.shutdown().await.unwrap();
}

async fn assert_interrupted_move(code: ErrorCode) {
    let root = tempfile::tempdir().unwrap();
    let source = create_tree(root.path());
    let preceding = root.path().join("preceding.txt");
    std::fs::write(&preceding, b"preceding").unwrap();
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    let target = destination.join("source");
    let provider = Arc::new(CrossDeviceProvider {
        interruption: Some(code),
        ..Default::default()
    });
    let core = FilerCore::new();
    core.load(OperationsModule::new(provider.clone()));
    let events = core.event_receiver();
    let command = start_move(&core, &events, &[&preceding, &source], &destination).await;
    let result = terminal(&events, &command);
    tokio::pin!(result);
    if code == ErrorCode::Cancelled {
        tokio::select! {
            event = &mut result => panic!("move ended before nested copy could be cancelled: {event:?}"),
            _ = provider.copying.notified() => {}
        }
        core.send(Command::CancelOperation {
            session: command.session_id().unwrap(),
            operation: command.operation_id().unwrap(),
        })
        .unwrap();
    }

    let event = result.await;
    assert!(
        matches!(event, Event::Error {
            code: actual, affected: Some(ref affected), ..
        } if actual == code && *affected == [
            LocationRef::local(destination.join("preceding.txt")),
            LocationRef::local(&target),
            LocationRef::local(&preceding),
        ]),
        "{event:?}"
    );
    assert_eq!(*provider.deletes.lock().unwrap(), [preceding]);
    assert_tree(&source);
    assert_eq!(
        std::fs::read(target.join("nested/first.txt")).unwrap(),
        b"first"
    );
    assert!(!target.join("nested/second.txt").exists());
    core.shutdown().await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn local_move_copies_a_directory_across_real_mounts() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let root = tempfile::tempdir().unwrap();
    let Ok(destination) = tempfile::tempdir_in("/dev/shm") else {
        eprintln!("Skipping cross-device move test because /dev/shm is unavailable");
        return;
    };
    let probe = root.path().join("rename-probe");
    std::fs::create_dir(&probe).unwrap();
    match std::fs::rename(&probe, destination.path().join("rename-probe")) {
        Err(error) if error.kind() == ErrorKind::CrossesDevices => {}
        Ok(()) => {
            eprintln!(
                "Skipping cross-device move test because rename succeeded across the test directories"
            );
            return;
        }
        Err(error) => panic!("unexpected rename probe failure: {error}"),
    }

    let source = create_tree(root.path());
    let hidden = Path::new(OsStr::from_bytes(b".native-\xff"));
    std::fs::write(source.join("nested").join(hidden), b"native file").unwrap();
    let core = FilerCore::new();
    core.load(OperationsModule::new(Arc::new(LocalFs::new())));
    assert_move_completed(&core, &source, destination.path()).await;
    assert_eq!(
        std::fs::read(destination.path().join("source/nested").join(hidden)).unwrap(),
        b"native file"
    );
    core.shutdown().await.unwrap();
}
