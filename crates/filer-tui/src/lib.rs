//! # filer-tui
//!
//! A terminal file browser built on filer-core with the Elm architecture. Key
//! presses and core events become a `Message`, `update` applies it to the
//! `Model` and returns `Effect`s, and the runtime carries those effects out.
//! The crate is a library so `update`, `keymap`, and `view` can be tested from
//! `tests/` without a terminal or a running core.
//!
//! ```
//! use filer_core::LocationRef;
//! use filer_tui::model::{Message, RunningState};
//! use filer_tui::update::{init, update};
//!
//! let (mut model, _effects) = init(LocationRef::local("/tmp"));
//! update(&mut model, Message::Quit);
//! assert_eq!(model.current_state, RunningState::Quit);
//! ```

pub mod cli;
pub mod layout;
pub mod logger;
pub mod model;
pub mod runtime;
pub mod update;
pub mod utils;
pub mod view;
