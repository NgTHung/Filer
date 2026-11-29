use crossterm::event::EventStream;
use filer_core::{Event, FilerCore, model::session::SessionId};
use futures::StreamExt;

use crate::{
    model::{Effect, Effects, Message}, utils::{self, handshake, to_command},
};

pub(crate) struct Runtime {
    core: FilerCore,
    session: SessionId,
    core_events: flume::Receiver<Event>,
    keys: EventStream,
    msg_tx: flume::Sender<Message>,
    msg_rx: flume::Receiver<Message>,
}

impl Runtime {
    pub(crate) async fn connect() -> color_eyre::Result<Self> {
        let core = FilerCore::with_defaults();
        let core_events = core.event_receiver();
        let session = handshake(&core).await?;
        let (msg_tx, msg_rx) = flume::unbounded();
        Ok(Self {
            core,
            session,
            core_events,
            keys: EventStream::new(),
            msg_tx,
            msg_rx,
        })
    }

    pub async fn next_message(&mut self) -> Option<Message> {
        tokio::select! {
            Some(ev) = self.keys.next() => match ev {
                Ok(crossterm::event::Event::Key(key)) => utils::keymap(key),
                Ok(_) => None,
                Err(e) => { tracing::error!(target: "terminal", "error: {e}"); None }
            },
            Ok(event) = self.core_events.recv_async() => Some(Message::Core(Box::new(event))),
            Ok(msg) = self.msg_rx.recv_async() => Some(msg),
        }
    }

    pub fn run_effects(&self, effects: Effects) -> Result<(), filer_core::CoreError> {
        for effect in effects {
            match effect {
                Effect::Core(core_effect) => {
                    let cmd = to_command(core_effect, self.session, self.core.next_request_id());
                    self.core.send(cmd)?;
                }
                Effect::After(duration, message) => {
                    let tx = self.msg_tx.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(duration).await;
                        let _ = tx.send(message);
                    });
                }
            }
        }
        Ok(())
    }

    pub async fn shutdown(self) -> Result<(), filer_core::CoreError> {
        self.core.shutdown().await
    }
}
