use std::time::Duration;

use clap::Parser;
use color_eyre::eyre::Context;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use filer_core::{ErrorCode, LocationRef};

use crate::model::{Effect, Effects, Message, Model};

const HANDSHAKE_TIMEOUT: u64 = 5u64;
/// Long enough to read a one-line message; Esc dismisses it sooner.
const NOTICE_LIFETIME: Duration = Duration::from_secs(5);

/// Turns a terminal event into a message, or `None` when nothing should change.
///
/// Ignored events produce no message, so the loop skips the redraw for them.
pub fn terminal_message(event: crossterm::event::Event) -> Option<Message> {
    match event {
        crossterm::event::Event::Key(key) => keymap(key),
        crossterm::event::Event::Resize(width, height) => Some(Message::Resize { width, height }),
        _ => None,
    }
}

pub fn keymap(key: crossterm::event::KeyEvent) -> Option<Message> {
    match key {
        KeyEvent {
            kind: KeyEventKind::Release,
            ..
        } => None,
        KeyEvent {
            code: KeyCode::Esc, ..
        } => Some(Message::DismissNotice),
        KeyEvent {
            code: KeyCode::Char('q') | KeyCode::Char('Q'),
            ..
        } => Some(Message::Quit),
        KeyEvent {
            code: KeyCode::Char('j') | KeyCode::Down,
            ..
        } => Some(Message::CursorDown),
        KeyEvent {
            code: KeyCode::Char('k') | KeyCode::Up,
            ..
        } => Some(Message::CursorUp),
        KeyEvent {
            code: KeyCode::Char('g') | KeyCode::Home,
            ..
        } => Some(Message::CursorFirst),
        KeyEvent {
            code: KeyCode::Char('G') | KeyCode::End,
            ..
        } => Some(Message::CursorLast),
        KeyEvent {
            code: KeyCode::PageDown,
            ..
        } => Some(Message::PageDown),
        KeyEvent {
            code: KeyCode::PageUp,
            ..
        } => Some(Message::PageUp),
        _ => None,
    }
}
pub fn to_command(
    eff: crate::model::CoreEffect,
    session_id: filer_core::model::session::SessionId,
) -> filer_core::Command {
    match eff {
        crate::model::CoreEffect::Navigate(location_ref, request_id) => {
            filer_core::Command::Navigate {
                location: location_ref,
                session: session_id,
                request: request_id,
            }
        }
        crate::model::CoreEffect::SetPipeline(pipeline_config) => {
            filer_core::Command::SetPipeline {
                session: session_id,
                config: pipeline_config,
            }
        }
        crate::model::CoreEffect::LoadPage {
            parent,
            cursor,
            pipeline,
            request,
        } => filer_core::Command::Scan {
            location: parent,
            session: session_id,
            pipeline,
            load: filer_core::DirectoryLoadOptions::page_after(
                filer_core::DEFAULT_DIRECTORY_PAGE_SIZE,
                cursor,
            ),
            request,
        },
    }
}
/// Waits for the session created by our own handshake request.
///
/// It borrows the caller's receiver because flume clones compete for events,
/// and the bridge must stay the only consumer of core's queue.
pub async fn handshake(
    core: &filer_core::FilerCore,
    events: &flume::Receiver<filer_core::Event>,
) -> color_eyre::Result<filer_core::model::session::SessionId> {
    let request = core.next_request_id();
    core.send(filer_core::Command::Handshake { request })?;
    let wait = async {
        loop {
            if let filer_core::Event::SessionCreated {
                session,
                request: request_id,
            } = events.recv_async().await?
                && request_id == request
            {
                return Ok::<_, color_eyre::Report>(session);
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(HANDSHAKE_TIMEOUT), wait)
        .await
        .map_err(|_| {
            color_eyre::eyre::eyre!("core did not answer the handshake within {HANDSHAKE_TIMEOUT}s")
        })?
}
pub fn start_location() -> color_eyre::Result<filer_core::LocationRef> {
    let path = crate::cli::Args::parse();
    let path = path
        .location
        .canonicalize()
        .wrap_err_with(|| format!("cannot open {}", path.location.display()))?;
    Ok(LocationRef::local(path))
}
pub fn notify(model: &mut Model, code: ErrorCode, msg: String) -> Effects {
    let id = model.notices.push(code, msg);
    vec![Effect::After(NOTICE_LIFETIME, Message::ExpireNotice(id))]
}
