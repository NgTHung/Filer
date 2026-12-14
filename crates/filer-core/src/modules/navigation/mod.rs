//! Navigation module — directory browsing, history, and state management.
//!
//! This module owns the Navigator actor and registers handlers for:
//! - `navigate` — navigate to Location
//! - `navigate.up` — go to parent
//! - `navigate.back` — go back in history
//! - `navigate.refresh` — refresh current directory
//!
//! # Dependencies
//!
//! The Navigator triggers scans via a `Sender<ScanCommand>`. You must
//! create a `ScanModule` first and pass its `sender()`:
//!
//! ```ignore
//! let scan = ScanModule::new(provider);
//! let nav = NavigationModule::new(scan.sender());
//! core.load(scan);
//! core.load(nav);
//! ```
//!
//! This separation lets you swap the scanner without touching navigation:
//!
//! ```ignore
//! let scan = ScanModule::new(Arc::new(MyFasterScanner::new()));
//! let nav = NavigationModule::new(scan.sender());
//! ```

pub mod navigator;
mod state;

use flume::Sender;

use super::scan::scanner::ScanCommand;
use crate::api::commands::Command;
use crate::api::module::{Module, ModuleContext};
use crate::utils::channel::send_or_warn;
use navigator::{NavCommand, Navigator};

/// Navigation module — owns the Navigator actor.
///
/// Takes a `Sender<ScanCommand>` so the Navigator can trigger directory
/// scans. Get this from `ScanModule::sender()`.
pub struct NavigationModule {
    scanner_tx: Sender<ScanCommand>,
    nav_tx: Sender<NavCommand>,
    nav_rx: Option<flume::Receiver<NavCommand>>,
}

impl NavigationModule {
    pub fn new(scanner_tx: Sender<ScanCommand>) -> Self {
        let (nav_tx, nav_rx) = flume::unbounded();
        Self {
            scanner_tx,
            nav_tx,
            nav_rx: Some(nav_rx),
        }
    }

    pub fn sender(&self) -> Sender<NavCommand> {
        self.nav_tx.clone()
    }
}

impl Module for NavigationModule {
    fn init(mut self: Box<Self>, ctx: ModuleContext<'_>) {
        let handlers = ctx.handlers;
        let nav_rx = self
            .nav_rx
            .take()
            .expect("NavigationModule already initialized");

        let tx = self.nav_tx.clone();
        handlers.on_foreground_listing(move |cmd, ctx| {
            if let Some(scan) = ScanCommand::from_builtin(cmd, ctx.view) {
                send_or_warn(&tx, NavCommand::ForegroundScan(scan), "foreground scan");
            }
        });

        let tx = self.nav_tx.clone();
        handlers.on_builtin("navigate", move |cmd, ctx| {
            if let Command::Navigate {
                location,
                session,
                request,
            } = cmd
            {
                send_or_warn(
                    &tx,
                    NavCommand::NavigateToLocation {
                        view: ctx.view.unwrap_or_default(),
                        session,
                        location,
                        request,
                    },
                    "navigate",
                );
            }
        });

        let tx = self.nav_tx.clone();
        handlers.on_builtin("navigate.up", move |cmd, ctx| {
            if let Command::NavigateUp { session, request } = cmd {
                send_or_warn(
                    &tx,
                    NavCommand::Up(session, request, ctx.view.unwrap_or_default()),
                    "navigate.up",
                );
            }
        });

        let tx = self.nav_tx.clone();
        handlers.on_builtin("navigate.back", move |cmd, ctx| {
            if let Command::NavigateBack { session, request } = cmd {
                send_or_warn(
                    &tx,
                    NavCommand::Back(session, request, ctx.view.unwrap_or_default()),
                    "navigate.back",
                );
            }
        });

        let tx = self.nav_tx.clone();
        handlers.on_builtin("navigate.forward", move |cmd, ctx| {
            if let Command::NavigateForward { session, request } = cmd {
                send_or_warn(
                    &tx,
                    NavCommand::Forward(session, request, ctx.view.unwrap_or_default()),
                    "navigate.forward",
                );
            }
        });

        let tx = self.nav_tx.clone();
        handlers.on_builtin("navigate.refresh", move |cmd, ctx| {
            if let Command::Refresh { session, request } = cmd {
                send_or_warn(
                    &tx,
                    NavCommand::Refresh(session, request, ctx.view.unwrap_or_default()),
                    "navigate.refresh",
                );
            }
        });

        let tx = self.nav_tx.clone();
        handlers.on_builtin("navigate.pipeline", move |cmd, ctx| {
            if let Command::SetPipeline { session, config } = cmd {
                send_or_warn(
                    &tx,
                    NavCommand::SetPipeline {
                        view: ctx.view.unwrap_or_default(),
                        session,
                        config,
                    },
                    "navigate.pipeline",
                );
            }
        });

        handlers.on_view_navigation_cleanup(
            "navigator",
            self.nav_tx.clone(),
            NavCommand::CloseView,
        );

        handlers.on_navigation_cleanup("navigator", self.nav_tx.clone(), NavCommand::Close);

        let navigator = Navigator::new(
            nav_rx,
            ctx.events.clone(),
            self.scanner_tx.clone(),
            ctx.registry.clone(),
        );
        ctx.actors.spawn(navigator);
    }
}
