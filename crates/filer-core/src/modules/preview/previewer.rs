use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flume::Receiver;

use crate::actors::read_slots::{ReadKind, ReadSlots};
use crate::actors::{Actor, WorkTracker};
use crate::api::event_sink::EventSink;
use crate::api::events::Event;
use crate::model::location::{LocationRef, LocationRoute};
use crate::model::registry::NodeRegistry;
use crate::model::request::{RequestId, ViewId};
use crate::model::session::SessionId;
use crate::services::mime::{MAGIC_BYTE_WINDOW, MimeDetector};
use crate::services::preview::PreviewCache;
use crate::utils::channel::{send_or_warn, send_or_warn_async};
use crate::vfs::context::ProviderCx;
use crate::vfs::provider::FsProvider;
use crate::{MetadataRegistry, PreviewOptions, PreviewRegistry};

/// Commands for previewer actor
#[derive(Debug, Clone)]
pub enum PreviewCommand {
    #[doc(hidden)]
    Close(SessionId, crate::api::module::CloseAck),
    /// Generate preview for a file
    Generate {
        location: LocationRef,
        options: Option<PreviewOptions>,
        event_mode: PreviewEventMode,
        session: SessionId,
        request: RequestId,
    },
    /// Load basic metadata (NodeMeta) for a file
    LoadMetadata {
        location: LocationRef,
        event_mode: PreviewEventMode,
        session: SessionId,
        request: RequestId,
    },
    /// Load extended metadata (EXIF, ID3, page count…) for a file
    LoadExtendedMetadata {
        location: LocationRef,
        event_mode: PreviewEventMode,
        session: SessionId,
        request: RequestId,
    },
    #[doc(hidden)]
    Scoped {
        view: ViewId,
        command: Box<PreviewCommand>,
    },
    /// Cancel all ongoing work for a session
    Cancel(SessionId),
    /// Drop all cached previews
    ClearCache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewEventMode {
    Location,
}

/// Previewer actor — generates file previews and extracts metadata.
///
/// Each view has one replaceable preview. Metadata requests run independently.
pub struct Previewer {
    commands: Receiver<PreviewCommand>,
    events: EventSink,
    preview_registry: Arc<PreviewRegistry>,
    metadata_registry: Arc<MetadataRegistry>,
    cache: Arc<Mutex<PreviewCache>>,
    provider: Arc<dyn FsProvider>,
    registry: NodeRegistry,
    reads: ReadSlots,
    work: WorkTracker,
}

impl Previewer {
    pub fn new<E: Into<EventSink>>(
        commands: Receiver<PreviewCommand>,
        events: E,
        provider: Arc<dyn FsProvider>,
        registry: NodeRegistry,
    ) -> Self {
        Self {
            commands,
            events: events.into(),
            preview_registry: Arc::new(PreviewRegistry::with_defaults()),
            metadata_registry: Arc::new(MetadataRegistry::with_defaults()),
            cache: Arc::new(Mutex::new(PreviewCache::new(
                64 * 1024 * 1024,
                Duration::from_secs(300),
            ))),
            provider,
            registry,
            reads: ReadSlots::default(),
            work: WorkTracker::new(),
        }
    }

    pub fn with_components<E: Into<EventSink>>(
        commands: Receiver<PreviewCommand>,
        events: E,
        provider: Arc<dyn FsProvider>,
        registry: NodeRegistry,
        preview_registry: Arc<PreviewRegistry>,
        cache: Arc<Mutex<PreviewCache>>,
    ) -> Self {
        Self {
            commands,
            events: events.into(),
            provider,
            registry,
            preview_registry,
            metadata_registry: Arc::new(MetadataRegistry::with_defaults()),
            cache,
            reads: ReadSlots::default(),
            work: WorkTracker::new(),
        }
    }

    pub(crate) fn with_work_tracker(mut self, work: WorkTracker) -> Self {
        self.work = work;
        self
    }

    async fn dispatch_preview(
        &self,
        location_ref: LocationRef,
        options: Option<PreviewOptions>,
        view: ViewId,
        session: SessionId,
        request: RequestId,
    ) {
        let slot = self.reads.arm(session, view, ReadKind::Primary);
        let Some((location, path)) = self
            .resolve_location_path(&location_ref, session, request, "previewer: resolve")
            .await
        else {
            return;
        };

        let cached = self.cache.lock().ok().and_then(|cache| cache.get(&path));
        if let Some(preview) = cached {
            let event = Event::PreviewReady {
                location,
                preview,
                session,
                request,
            };
            slot.send(&self.events, event, "previewer: cache hit").await;
            return;
        }

        let events = self.events.clone();
        let preview_registry = self.preview_registry.clone();
        let provider = self.provider.clone();
        let cache = self.cache.clone();
        let opts = options.unwrap_or_default();

        self.work
            .spawn_read(session, slot.cancel.clone(), async move {
                if !slot.is_current() {
                    return;
                }

                let cx = ProviderCx::with_cancel(&slot.cancel);
                let result = cx
                    .race(
                        provider.scheme(),
                        preview_registry.generate_with_options(
                            &path,
                            &opts,
                            provider.as_ref(),
                            &cx,
                        ),
                    )
                    .await;

                if !slot.is_current() {
                    return;
                }

                match result {
                    Ok(preview) => {
                        if let Ok(mut c) = cache.lock() {
                            c.put(path, preview.clone());
                        }
                        let event = Event::PreviewReady {
                            location,
                            preview,
                            session,
                            request,
                        };
                        slot.send(&events, event, "preview ready").await;
                    }
                    Err(e) => {
                        let reason = e.to_string();
                        let event = Event::PreviewFailed {
                            location,
                            reason,
                            session,
                            request,
                        };
                        slot.send(&events, event, "preview failed").await;
                    }
                }
            });
    }

    async fn resolve_location_path(
        &self,
        location_ref: &LocationRef,
        session: SessionId,
        request: RequestId,
        context: &'static str,
    ) -> Option<(LocationRef, PathBuf)> {
        let location = match self.registry.resolve_location_ref(location_ref) {
            Ok(location) => location,
            Err(error) => {
                send_or_warn_async(
                    &self.events,
                    Event::from_request_error(error, session, request),
                    context,
                )
                .await;
                return None;
            }
        };
        let location_ref = LocationRef::from(&location);
        match location.route() {
            LocationRoute::DirectPath { path } => Some((location_ref, path)),
            route @ (LocationRoute::Segmented { .. }
            | LocationRoute::UnsupportedProvider { .. }) => {
                let Err(error) = route.require_direct_path() else {
                    return None;
                };
                send_or_warn_async(
                    &self.events,
                    Event::from_request_error(error, session, request),
                    context,
                )
                .await;
                None
            }
        }
    }

    fn metadata_slot(
        &self,
        session: SessionId,
        view: Option<ViewId>,
        kind: ReadKind,
    ) -> crate::actors::read_slots::ReadSlot {
        let kind = if view.is_some() {
            kind
        } else {
            ReadKind::independent()
        };
        self.reads.arm(session, view.unwrap_or_default(), kind)
    }

    async fn dispatch_metadata(
        &self,
        location_ref: LocationRef,
        view: Option<ViewId>,
        session: SessionId,
        request: RequestId,
    ) {
        let slot = self.metadata_slot(session, view, ReadKind::Metadata);
        let Some((location, path)) = self
            .resolve_location_path(
                &location_ref,
                session,
                request,
                "previewer: resolve metadata",
            )
            .await
        else {
            return;
        };

        let events = self.events.clone();
        let provider = self.provider.clone();

        self.work
            .spawn_read(session, slot.cancel.clone(), async move {
                if !slot.is_current() {
                    return;
                }
                let cx = ProviderCx::with_cancel(&slot.cancel);
                match cx
                    .race(provider.scheme(), provider.metadata(&path, &cx))
                    .await
                {
                    Ok(file_node) => {
                        let event = Event::MetadataLoaded {
                            location,
                            meta: file_node.meta,
                            session,
                            request,
                        };
                        slot.send(&events, event, "metadata loaded").await;
                    }
                    Err(e) => {
                        slot.send(
                            &events,
                            Event::from_request_error(e, session, request),
                            "metadata error",
                        )
                        .await;
                    }
                }
            });
    }

    async fn dispatch_extended_metadata(
        &self,
        location_ref: LocationRef,
        view: Option<ViewId>,
        session: SessionId,
        request: RequestId,
    ) {
        let slot = self.metadata_slot(session, view, ReadKind::ExtendedMetadata);
        let Some((location, path)) = self
            .resolve_location_path(
                &location_ref,
                session,
                request,
                "previewer: resolve extended metadata",
            )
            .await
        else {
            return;
        };

        let events = self.events.clone();
        let metadata_registry = self.metadata_registry.clone();
        let provider = self.provider.clone();

        self.work
            .spawn_read(session, slot.cancel.clone(), async move {
                if !slot.is_current() {
                    return;
                }

                let cx = ProviderCx::with_cancel(&slot.cancel);
                // Tier 1: extension-based MIME detection (zero I/O).
                // Upgrade to magic bytes if extension is ambiguous.
                let mime = {
                    let ext_info = MimeDetector::detect_from_path(&path);
                    if ext_info.confidence == crate::services::mime::DetectionConfidence::Definitive
                    {
                        ext_info
                    } else {
                        let header = cx
                            .race(
                                provider.scheme(),
                                provider.read_header(&path, MAGIC_BYTE_WINDOW, &cx),
                            )
                            .await
                            .ok();
                        MimeDetector::detect_with_strategy(
                            &path,
                            header.as_deref(),
                            crate::services::mime::DetectionStrategy::ExtensionWithFallback,
                        )
                    }
                };

                if !slot.is_current() {
                    return;
                }

                match cx
                    .race(
                        provider.scheme(),
                        metadata_registry.extract(&path, &mime, provider.as_ref(), &cx),
                    )
                    .await
                {
                    Ok(extended) => {
                        let event = Event::ExtendedMetadataLoaded {
                            location,
                            extended,
                            session,
                            request,
                        };
                        slot.send(&events, event, "extended metadata").await;
                    }
                    Err(e) => {
                        slot.send(
                            &events,
                            Event::from_request_error(e, session, request),
                            "extended metadata error",
                        )
                        .await;
                    }
                }
            });
    }
}

impl PreviewCommand {
    pub(crate) fn in_view(self, view: Option<ViewId>) -> Self {
        match view {
            Some(view) => Self::Scoped {
                view,
                command: Box::new(self),
            },
            None => self,
        }
    }
}

impl Actor for Previewer {
    async fn run(self) {
        while let Ok(mut command) = self.commands.recv_async().await {
            let mut view = None;
            while let PreviewCommand::Scoped {
                view: scoped,
                command: inner,
            } = command
            {
                view.get_or_insert(scoped);
                command = *inner;
            }
            let read_view = view.unwrap_or_default();
            match command {
                PreviewCommand::Generate {
                    location,
                    options,
                    session,
                    request,
                    ..
                } => {
                    self.dispatch_preview(location, options, read_view, session, request)
                        .await;
                }
                PreviewCommand::LoadMetadata {
                    location,
                    session,
                    request,
                    ..
                } => {
                    self.dispatch_metadata(location, view, session, request)
                        .await;
                }
                PreviewCommand::LoadExtendedMetadata {
                    location,
                    session,
                    request,
                    ..
                } => {
                    self.dispatch_extended_metadata(location, view, session, request)
                        .await;
                }
                PreviewCommand::Close(session, done) => {
                    self.reads.cancel(session, None);
                    send_or_warn(&done, Ok(()), "preview Session cleanup");
                }
                PreviewCommand::Cancel(session) => self.reads.cancel(session, view),
                PreviewCommand::ClearCache => {
                    if let Ok(mut c) = self.cache.lock() {
                        c.clear();
                    }
                }
                PreviewCommand::Scoped { .. } => unreachable!(),
            }
        }
        self.reads.cancel_all();
    }

    fn name(&self) -> &'static str {
        "previewer"
    }
}
