use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::model::session::SessionId;
use crate::vfs::watch::{FsChange, WatchHandle, WatchProvider};
use crate::{
    Capabilities, CoreError, Event, FsProvider, LocalFs, NodeEntry, ProviderCx, RequestId,
};
use tokio::sync::oneshot;
use tokio::time::timeout;

pub const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Call {
    Copy,
    List,
    Metadata,
    Preview,
}

pub fn read_terminal(event: &Event) -> Option<(SessionId, RequestId)> {
    match event {
        Event::DirectoryLoaded {
            session, request, ..
        }
        | Event::DirectoryPageLoaded {
            session, request, ..
        }
        | Event::PreviewReady {
            session, request, ..
        }
        | Event::PreviewFailed {
            session, request, ..
        }
        | Event::MetadataLoaded {
            session, request, ..
        }
        | Event::ExtendedMetadataLoaded {
            session, request, ..
        }
        | Event::SearchResults {
            session,
            request,
            complete: true,
            ..
        }
        | Event::FileDecorationsUpdated {
            session, request, ..
        }
        | Event::Error {
            session,
            request: Some(request),
            operation: None,
            ..
        } => Some((*session, *request)),
        _ => None,
    }
}

pub fn assert_cancelled(event: &Event) {
    assert!(
        matches!(
            event,
            Event::Error {
                code: crate::ErrorCode::Cancelled,
                ..
            }
        ),
        "{event:?}"
    );
}

#[derive(Default)]
pub struct GatedProvider {
    local: LocalFs,
    gates: Mutex<HashMap<(Call, PathBuf), Gate>>,
}

struct Gate {
    entered: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

impl GatedProvider {
    pub fn hold(&self, call: Call, path: &Path) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, wait) = oneshot::channel();
        let (resume, release) = oneshot::channel();
        let previous = self
            .gates
            .lock()
            .unwrap()
            .insert((call, path.to_owned()), Gate { entered, release });
        assert!(previous.is_none());
        (wait, resume)
    }

    async fn wait(&self, call: Call, path: &Path) {
        let gate = self.gates.lock().unwrap().remove(&(call, path.to_owned()));
        if let Some(gate) = gate {
            gate.entered.send(()).unwrap();
            gate.release.await.unwrap();
        }
    }
}

#[async_trait::async_trait]
impl FsProvider for GatedProvider {
    fn scheme(&self) -> &'static str {
        self.local.scheme()
    }

    fn capabilities(&self) -> Capabilities {
        self.local.capabilities()
    }

    async fn list(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<Vec<NodeEntry>, CoreError> {
        self.wait(Call::List, path).await;
        self.local.list(path, cx).await
    }

    async fn metadata(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<NodeEntry, CoreError> {
        self.wait(Call::Metadata, path).await;
        self.local.metadata(path, cx).await
    }

    async fn exists(&self, path: &Path, cx: &ProviderCx<'_>) -> Result<bool, CoreError> {
        self.local.exists(path, cx).await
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
        self.wait(Call::Preview, path).await;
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

    async fn copy(&self, src: &Path, dst: &Path, cx: &ProviderCx<'_>) -> Result<(), CoreError> {
        self.wait(Call::Copy, src).await;
        self.local.copy(src, dst, cx).await
    }
}

pub struct InjectedWatch(pub flume::Sender<flume::Sender<FsChange>>);

struct TestWatchHandle;
impl WatchHandle for TestWatchHandle {}

#[async_trait::async_trait]
impl WatchProvider for InjectedWatch {
    async fn watch(
        &self,
        _path: &Path,
        tx: flume::Sender<FsChange>,
    ) -> Result<Box<dyn WatchHandle>, CoreError> {
        self.0.send(tx).unwrap();
        Ok(Box::new(TestWatchHandle))
    }

    async fn unwatch(&self, _path: &Path) -> Result<(), CoreError> {
        Ok(())
    }
}

pub async fn next_event(
    events: &flume::Receiver<Event>,
    mut matches: impl FnMut(&Event) -> bool,
) -> Event {
    timeout(TIMEOUT, async {
        loop {
            let event = events.recv_async().await.unwrap();
            if matches(&event) {
                return event;
            }
        }
    })
    .await
    .expect("expected event was not delivered")
}
