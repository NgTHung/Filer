//! # Transfer operations
//!
//! This module runs copy and move work outside the actor dispatch loop. Both
//! handlers use the shared provider context, event, and cache lifecycle.
//!
//! ```
//! use filer_core::model::session::SessionId;
//! use filer_core::modules::operations::operator::{OperationEventMode, OpsCommand};
//! use filer_core::{Location, LocationRef, OperationId, RequestId};
//!
//! let source = LocationRef::from_location(&Location::local("/tmp/source"));
//! let destination = LocationRef::from_location(&Location::local("/tmp/destination"));
//! let command = OpsCommand::Copy {
//!     sources: vec![source],
//!     destination,
//!     event_mode: OperationEventMode::Location,
//!     session: SessionId(1),
//!     request: RequestId(2),
//!     operation: OperationId(3),
//! };
//! assert!(matches!(command, OpsCommand::Copy { .. }));
//! ```

use std::path::{Path, PathBuf};

use crate::model::node::NodeKind;
use crate::{CoreError, LocationRef, ProgressStatus};

use super::execution::Execution;
use super::preflight::validated_targets;
use super::support::{invalidate_subtree_cache, is_cross_device};
use super::target::path_location;

impl Execution<'_> {
    pub(super) async fn transfer(
        &mut self,
        sources: &[PathBuf],
        destination: &Path,
        moving: bool,
    ) -> Result<(), CoreError> {
        let fs = self.provider();
        let targets = validated_targets(fs, sources, destination, &self.cx).await?;
        for (index, (source, target)) in sources.iter().zip(targets).enumerate() {
            if moving {
                if let Err(error) = self.move_target(source, target).await {
                    // Per-file progress can advance while the current source is still intact.
                    self.affected
                        .extend(sources[..index].iter().cloned().map(path_location));
                    return Err(error);
                }
            } else {
                self.copy_target(source, target, false).await?;
            }
        }
        Ok(())
    }

    async fn move_target(&mut self, source: &Path, target: PathBuf) -> Result<(), CoreError> {
        self.destructive_attempted = true;
        let fs = self.provider();
        match self.write(fs.rename(source, &target, &self.cx)).await {
            Ok(()) => {
                self.record_target(target);
                self.done += 1;
            }
            Err(error) if is_cross_device(&error) => {
                self.copy_target(source, target, true).await?;
                self.write(self.provider().delete(source, &self.cx)).await?;
            }
            Err(error) => return Err(error),
        }
        self.invalidate_removed(source);
        Ok(())
    }

    async fn copy_target(
        &mut self,
        source: &Path,
        target: PathBuf,
        moving: bool,
    ) -> Result<(), CoreError> {
        let fs = self.provider();
        let meta = self
            .cx
            .race(fs.scheme(), fs.metadata(source, &self.cx))
            .await?;
        if meta.is_dir() {
            if moving {
                // An existing tree can contain aliases to files we are about to remove.
                self.require_missing(source, &target).await?;
            }
            self.write(fs.mkdir(&target, &self.cx)).await?;
            let done_before_copy = self.done;
            let result = self.copy_children(source, &target, moving).await;
            invalidate_subtree_cache(&self.executor.cache, &target);
            self.record_target(target);
            result?;
            if moving && self.done == done_before_copy {
                self.done += 1;
            }
        } else {
            self.write(fs.copy(source, &target, &self.cx)).await?;
            self.record_target(target);
            self.done += 1;
        }
        Ok(())
    }

    async fn copy_children(
        &mut self,
        source: &Path,
        target: &Path,
        moving: bool,
    ) -> Result<(), CoreError> {
        let fs = self.provider();
        let listing = if moving {
            fs.list_for_move(source, &self.cx)
        } else {
            fs.list(source, &self.cx)
        };
        let entries = self.cx.race(fs.scheme(), listing).await?;
        for entry in entries {
            let name = entry
                .location
                .descriptor()
                .and_then(crate::LocationDescriptor::as_local_path)
                .and_then(Path::file_name)
                .unwrap_or_else(|| entry.name.as_ref());
            if Path::new(name).file_name() != Some(name) {
                return Err(CoreError::invalid_data(
                    "Expected a single transfer entry name",
                ));
            }
            let source = source.join(name);
            let target = target.join(name);
            if moving {
                if matches!(entry.kind, NodeKind::Symlink { .. }) {
                    return Err(CoreError::unsupported_operation(format!(
                        "Cannot preserve symbolic link in cross-device move: {}",
                        source.display()
                    )));
                }
                // Distinct source names can alias one destination on a different filesystem.
                self.require_missing(&source, &target).await?;
            }
            let fs = self.provider();
            if entry.is_dir() {
                self.write(fs.mkdir(&target, &self.cx)).await?;
                Box::pin(self.copy_children(&source, &target, moving)).await?;
            } else {
                self.write(fs.copy(&source, &target, &self.cx)).await?;
                self.done += 1;
                let current = LocationRef::local(target);
                self.progress(ProgressStatus::Running, Some(current)).await;
            }
        }
        Ok(())
    }
}
