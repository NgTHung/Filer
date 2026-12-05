use crate::errors::{CoreError, ErrorCode, ErrorContext, ErrorKind, ErrorTarget};
use crate::model::directory::{DirectoryLoadState, DirectoryPageState};
use crate::model::location::LocationRef;
use crate::model::node::{NodeEntry, NodeMeta};
use crate::model::operation::{OperationId, OperationKind};
use crate::model::progress::{ProgressScope, ProgressSnapshot};
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::modules::git_decorations::{FileDecoration, FileDecorationInvalidation};
use crate::modules::navigation::navigator::NavState;
use crate::pipeline::GroupedEntries;
use crate::{ExtendedMetadata, PreviewData, model::fs_change::FsChangeKind};

/// Events from Core to UI.
///
/// Read events use provider-aware locations as their sole addressing contract.
#[derive(Debug, Clone)]
pub enum Event {
    /// Location-native directory contents loaded with provider-aware locations.
    DirectoryLoaded {
        parent: LocationRef,
        groups: GroupedEntries,
        load: DirectoryLoadState,
        session: SessionId,
        request: RequestId,
    },

    /// Location-native directory page loaded with provider-aware locations.
    DirectoryPageLoaded {
        parent: LocationRef,
        groups: GroupedEntries,
        page: DirectoryPageState,
        session: SessionId,
        request: RequestId,
        /// View whose directory is being listed.
        view: ViewId,
        /// Foreground navigation request that a watch refresh updates.
        refresh_of: Option<RequestId>,
    },

    /// Generic progress update for scan, operation, and future long-running tasks.
    ProgressUpdated {
        scope: ProgressScope,
        snapshot: ProgressSnapshot,
    },

    /// Location-native search results by `NodeEntry`.
    SearchResults {
        matches: Vec<NodeEntry>,
        complete: bool,
        session: SessionId,
        request: RequestId,
    },

    /// Location-native filesystem change.
    FsChanged {
        location: LocationRef,
        kind: FsChangeKind,
        session: SessionId,
    },

    /// The validated operation owns a slot in its Session's mutation queue.
    OperationAccepted {
        session: SessionId,
        request: RequestId,
        operation: OperationId,
        kind: OperationKind,
    },

    /// The operation has reached the front of its Session's mutation queue.
    OperationStarted {
        session: SessionId,
        request: RequestId,
        operation: OperationId,
        kind: OperationKind,
    },

    /// Location-native operation completion by affected locations.
    OperationComplete {
        operation_id: OperationId,
        operation: OperationKind,
        success: bool,
        affected: Vec<LocationRef>,
        session: SessionId,
    },

    /// A terminal operation halted this Session's mutation queue.
    OperationQueuePaused {
        session: SessionId,
        failed: OperationId,
        queued: Vec<OperationId>,
    },

    /// Snapshot for inspection or acknowledgement of a continue or cancel decision.
    OperationQueueState {
        session: SessionId,
        request: RequestId,
        running: Option<OperationId>,
        paused_on: Option<OperationId>,
        queued: Vec<OperationId>,
    },

    /// Error occurred
    Error {
        kind: ErrorKind,
        code: ErrorCode,
        target: Option<ErrorTarget>,
        context: Option<Box<ErrorContext>>,
        message: String,
        recoverable: bool,
        session: SessionId,
        request: Option<RequestId>,
        operation: Option<OperationId>,
        /// Known changes from an accepted operation. An empty list can also
        /// mean the provider could not confirm partial changes.
        affected: Option<Vec<LocationRef>>,
    },

    /// Location-native metadata result.
    MetadataLoaded {
        location: LocationRef,
        meta: NodeMeta,
        session: SessionId,
        request: RequestId,
    },

    /// Location-native extended metadata result.
    ExtendedMetadataLoaded {
        location: LocationRef,
        extended: ExtendedMetadata,
        session: SessionId,
        request: RequestId,
    },

    /// Semantic file decorations produced by an in-process extension.
    FileDecorationsUpdated {
        decorations: Vec<FileDecoration>,
        session: SessionId,
        request: RequestId,
    },

    /// Locations whose previously emitted decorations are no longer current.
    FileDecorationsInvalidated {
        invalidation: FileDecorationInvalidation,
        session: SessionId,
        request: RequestId,
    },

    /// Location-native preview result.
    PreviewReady {
        location: LocationRef,
        preview: PreviewData,
        session: SessionId,
        request: RequestId,
    },

    /// Location-native preview failure.
    PreviewFailed {
        location: LocationRef,
        reason: String,
        session: SessionId,
        request: RequestId,
    },

    /// The session created for the matching handshake request.
    SessionCreated {
        session: SessionId,
        request: RequestId,
    },

    /// The Session has settled accepted mutations and released its resources.
    SessionDestroyed(SessionId),

    /// Core has released navigation state and signalled cancellation of the view's reads.
    ViewClosed {
        session: SessionId,
        view: ViewId,
        request: RequestId,
    },

    CurrentNavigateState {
        session: SessionId,
        state: NavState,
    },
}

impl Event {
    /// Create an `Event::Error` from a [`CoreError`] and session.
    pub fn from_error(err: CoreError, session: SessionId) -> Self {
        Self::from_correlated_error(err, session, None, None)
    }

    pub(crate) fn from_correlated_error(
        err: CoreError,
        session: SessionId,
        request: Option<RequestId>,
        operation: Option<OperationId>,
    ) -> Self {
        Self::error_event(err, session, request, operation, None)
    }

    fn error_event(
        err: CoreError,
        session: SessionId,
        request: Option<RequestId>,
        operation: Option<OperationId>,
        affected: Option<Vec<LocationRef>>,
    ) -> Self {
        err.emit_trace();
        Event::Error {
            kind: err.kind(),
            code: err.code(),
            target: err.target().cloned(),
            context: err.context().cloned().map(Box::new),
            message: err.to_string(),
            recoverable: err.recoverable(),
            session,
            request,
            operation,
            affected,
        }
    }

    pub fn from_request_error(err: CoreError, session: SessionId, request: RequestId) -> Self {
        Self::from_correlated_error(err, session, Some(request), None)
    }

    pub fn from_operation_error(
        err: CoreError,
        session: SessionId,
        request: RequestId,
        operation: OperationId,
    ) -> Self {
        Self::from_correlated_error(err, session, Some(request), Some(operation))
    }

    pub(crate) fn from_operation_failure(
        err: CoreError,
        session: SessionId,
        request: RequestId,
        operation: OperationId,
        affected: Vec<LocationRef>,
    ) -> Self {
        Self::error_event(err, session, Some(request), Some(operation), Some(affected))
    }
}
