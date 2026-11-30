use std::vec;

use filer_core::Event;

use crate::{
    model::{
        CoreEffect, DirectoryListing::Loaded, Effect, Effects, Message, Model, RunningState::Quit,
    },
    utils::notify,
};

pub fn update(model: &mut Model, msg: Message) -> Effects {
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
        Message::Core(event) => return handle_core(model, *event),
        Message::DismissNotice => {
            if let Some(notice) = model.notices.current() {
                model.notices.dismiss(notice.id);
            }
        }
        Message::ExpireNotice(id) => {
            model.notices.dismiss(id);
        }
        // Ratatui fits the next frame to the new size; the model keeps no layout yet.
        Message::Resize { .. } => {}
    }
    vec![]
}

pub fn init(start: filer_core::LocationRef) -> (Model, Effects) {
    let request_id = filer_core::RequestId::new();
    let model = Model {
        pending: Some(request_id),
        ..Default::default()
    };
    (
        model,
        vec![
            Effect::Core(CoreEffect::SetPipeline(
                filer_core::PipelineConfig::with_default_sort(),
            )),
            Effect::Core(CoreEffect::Navigate(start, request_id)),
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
            model.listing = Loaded {
                parent,
                entries: groups.groups.into_iter().flat_map(|g| g.nodes).collect(),
                next_cursor: page.next_cursor,
            };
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
        Event::Error { code, message, .. } => {
            return notify(model, code, message);
        }
        Event::MetadataLoaded { .. } => (),
        Event::ExtendedMetadataLoaded { .. } => (),
        Event::FileDecorationsUpdated { .. } => (),
        Event::FileDecorationsInvalidated { .. } => (),
        Event::PreviewReady { .. } => (),
        Event::PreviewFailed { .. } => (),
        Event::SessionCreated { .. } => (),
        Event::SessionDestroyed(..) => (),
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
