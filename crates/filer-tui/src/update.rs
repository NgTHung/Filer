use crate::model::LoadedListing;

use filer_core::Event;

use crate::{
    model::{
        CoreEffect, DirectoryListing::Loaded, Effect, Effects, Message, Model, RunningState::Quit,
    },
    utils::notify,
};

pub fn update(model: &mut Model, msg: Message) -> Effects {
    let mut res = vec![];
    match msg {
        // Message::Preview => todo!(),
        // Message::GoBack => todo!(),
        // Message::GoForward => todo!(),
        // Message::GoUp => todo!(),
        // Message::Refresh => todo!(),
        // Message::Navigate(_) => todo!(),
        // Message::Search(_) => todo!(),
        // Message::Cancel => todo!(),
        // Message::Rename(_) => todo!(),
        // Message::CreateFolder(_) => todo!(),
        // Message::CreateFile(_) => todo!(),
        // Message::DeleteFolder => todo!(),
        // Message::DeleteFile => todo!(),
        // Message::ViewInfo => todo!(),
        // Message::Reset => {
        //     model.current_state = Init;
        //     return Some(Message::Init);
        // },
        Message::Quit => model.current_state = Quit,
        Message::Core(event) => res.extend(handle_core(model, *event)),
        Message::DismissNotice => {
            if let Some(notice) = model.notices.current() {
                model.notices.dismiss(notice.id);
            }
        }
        Message::ExpireNotice(id) => {
            model.notices.dismiss(id);
        }
        // Ratatui fits the next frame to the new size; the model keeps no layout yet.
        Message::Resize { width: _, height } => {
            model.viewport = crate::layout::body_height(height);
            res.extend(settle_and_prefetch(model));
        }
        Message::CursorUp => res.extend(move_cursor(model, |l, _| l.cursor.saturating_sub(1))),
        Message::CursorDown => res.extend(move_cursor(model, |l, _| l.cursor + 1)),
        Message::CursorFirst => res.extend(move_cursor(model, |_, _| 0)),
        Message::CursorLast => {
            res.extend(move_cursor(model, |l, _| l.entries.len().saturating_sub(1)))
        }
        Message::PageUp => res.extend(move_cursor(model, |l, rows| l.cursor.saturating_sub(rows))),
        Message::PageDown => res.extend(move_cursor(model, |l, rows| l.cursor + rows)),
    }
    res
}

pub fn init(start: filer_core::LocationRef) -> (Model, Effects) {
    let request_id = filer_core::RequestId::new();
    let pipeline_config = filer_core::PipelineConfig::with_default_sort();
    let model = Model {
        pending: Some(request_id),
        pipeline: pipeline_config.clone(),
        ..Default::default()
    };
    (
        model,
        vec![
            Effect::Core(Box::new(CoreEffect::SetPipeline(pipeline_config))),
            Effect::Core(Box::new(CoreEffect::Navigate(start, request_id))),
        ],
    )
}

fn handle_core(model: &mut Model, event: Event) -> Effects {
    match event {
        Event::DirectoryLoaded { .. } => (),
        Event::DirectoryPageLoaded {
            request,
            parent,
            groups,
            page,
            ..
        } if model.pending == Some(request) => {
            model.pending = None;
            model.listing = Loaded(LoadedListing::first_page(parent, groups, page));
            return settle_and_prefetch(model);
        }
        Event::DirectoryPageLoaded {
            request,
            groups,
            page,
            ..
        } if let Loaded(listing) = &mut model.listing => {
            if listing.append(request, groups, page) {
                return settle_and_prefetch(model);
            }
        }

        Event::DirectoryPageLoaded { .. } => (),
        Event::ProgressUpdated { .. } => (),
        Event::SearchResults { .. } => (),
        Event::FsChanged { .. } => (),
        Event::OperationComplete { .. } => (),
        Event::Error {
            code,
            message,
            request: Some(request),
            ..
        } if model.pending == Some(request) => {
            model.pending = None;
            match model.listing {
                crate::model::DirectoryListing::Loading => {
                    model.listing = crate::model::DirectoryListing::Failed(message);
                    return vec![];
                }
                _ => {
                    return notify(model, code, message);
                }
            }
        }
        Event::Error {
            code,
            message,
            request: Some(request),
            ..
        } if model.awaits_page(request) => {
            if let Loaded(listing) = &mut model.listing {
                listing.more = crate::model::Continuation::Failed;
            }
            return notify(model, code, message);
        }
        Event::Error {
            message,
            request: Some(request),
            ..
        } => {
            // Only Navigate and LoadPage carry our ids, so this answers work the user already left.
            tracing::debug!(target: "core", ?request, "dropped error for an abandoned request: {message}");
        }
        Event::Error { code, message, .. } => return notify(model, code, message),
        Event::MetadataLoaded { .. } => (),
        Event::ExtendedMetadataLoaded { .. } => (),
        Event::FileDecorationsUpdated { .. } => (),
        Event::FileDecorationsInvalidated { .. } => (),
        Event::PreviewReady { .. } => (),
        Event::PreviewFailed { .. } => (),
        Event::SessionCreated { .. } => (),
        Event::SessionDestroyed(..) => (),
        Event::ViewClosed { .. } => (),
        Event::CurrentNavigateState { state, .. } => {
            model.nav = state;
        }
        Event::OperationAccepted { .. } => (),
        Event::OperationStarted { .. } => (),
        Event::OperationQueuePaused { .. } => (),
        Event::OperationQueueState { .. } => (),
    }
    vec![]
}

pub fn settle_and_prefetch(model: &mut Model) -> Effects {
    let crate::model::DirectoryListing::Loaded(listing) = &mut model.listing else {
        return vec![];
    };
    listing.settle(model.viewport);
    if !listing.wants_next_page(model.viewport) {
        return vec![];
    }
    let request = filer_core::RequestId::new();
    let Some(cursor) = listing.more.take(request) else {
        return vec![];
    };
    vec![Effect::Core(Box::new(crate::model::CoreEffect::LoadPage {
        parent: listing.parent.clone(),
        cursor,
        pipeline: model.pipeline.clone(),
        request,
    }))]
}

fn move_cursor(model: &mut Model, to: impl FnOnce(&LoadedListing, usize) -> usize) -> Effects {
    let Loaded(listing) = &mut model.listing else {
        return vec![];
    };
    listing.cursor = to(listing, model.viewport);
    settle_and_prefetch(model)
}
