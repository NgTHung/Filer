//! Module system — composable command handlers and actor wiring.
//!
//! A [`Module`] bundles command handlers with the actors they dispatch to.
//! Modules are the unit of composition for FilerCore: each module creates
//! its own internal channels, registers command handlers on the shared
//! [`HandlerRegistry`], and spawns its actors via the [`ActorSystem`].
//!
//! # How it works
//!
//! ```text
//! UI → Command → Router → HandlerRegistry::dispatch(key) → handler closure → actor channel
//! ```
//!
//! 1. Each `Command` variant maps to a string key via [`Command::key()`].
//! 2. Modules register handler closures by key during [`Module::init()`].
//! 3. The [`CommandRouter`] looks up the key and calls the handler.
//! 4. The handler captures the actor's `Sender<ActorCommand>` and forwards.
//!
//! # Dynamic extensibility
//!
//! - **Swap an actor**: don't load the built-in module, load your own that
//!   registers the same keys with a different actor behind them.
//! - **Add a capability**: create a new module with new keys and actors.
//! - **Extension commands**: use [`Command::Extension`] with a custom key
//!   and `Arc<dyn Any>` payload for commands not in the core enum.

use rapidhash::fast::RandomState;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::CoreError;
use crate::actors::ActorSystem;
use crate::api::commands::Command;
use crate::api::event_sink::EventSink;
use crate::api::session_manager::SessionManager;
use crate::model::registry::NodeRegistry;
use crate::model::session::SessionId;

/// Context available to command handlers during dispatch.
///
/// Passed by reference to every handler invocation. Provides access
/// to the event bus, session manager, and Location registry.
#[derive(Clone)]
pub struct HandlerContext {
    pub events: EventSink,
    pub sessions: SessionManager,
    pub registry: NodeRegistry,
    /// Explicit view on the dispatched command. Unscoped reads use the default view.
    pub view: Option<crate::ViewId>,
}

type HandlerFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
type SyncHandler = dyn Fn(Command, &HandlerContext) + Send + Sync;
type AsyncHandler = dyn for<'a> Fn(Command, &'a HandlerContext) -> HandlerFuture<'a> + Send + Sync;

enum HandlerFn {
    Sync(Box<SyncHandler>),
    Async(Box<AsyncHandler>),
}

struct Handler {
    callback: HandlerFn,
    builtin_only: bool,
}

/// A cleanup hook called when a session is destroyed.
///
/// Modules register these to clean up per-session state in their actors
/// (e.g., Navigator removes its session entry, Watcher stops watches).
type DestroyHookFn = Arc<dyn Fn(SessionId, &HandlerContext) + Send + Sync>;
type CloseFuture = Pin<Box<dyn Future<Output = Result<(), CoreError>> + Send>>;
type CloseHook<K> = Arc<dyn Fn(K) -> CloseFuture + Send + Sync>;
type CloseHooks<K> = std::sync::Mutex<Vec<CloseHook<K>>>;
type ViewKey = (SessionId, crate::ViewId);
const FOREGROUND_LISTING: &str = "navigate.foreground-listing";

pub(crate) type CloseAck = flume::Sender<Result<(), CoreError>>;

/// Registry mapping command keys to handler functions.
///
/// Shared (via `Arc`) between FilerCore (for registration) and
/// the CommandRouter (for dispatch). Thread-safe via `scc::HashMap`.
///
/// # Handler resolution
///
/// When the Router receives a `Command`, it calls `Command::key()` to get
/// the string key, then looks up and invokes the registered handler.
/// If no handler accepts the command, the Router reports a correlated error.
pub struct HandlerRegistry {
    handlers: scc::HashMap<String, Arc<Handler>, RandomState>,
    destroy_hooks: std::sync::Mutex<Vec<DestroyHookFn>>,
    navigation_cleanup_hooks: CloseHooks<SessionId>,
    cleanup_hooks: CloseHooks<SessionId>,
    drain_hooks: CloseHooks<SessionId>,
    view_navigation_hooks: CloseHooks<ViewKey>,
    view_read_hooks: CloseHooks<ViewKey>,
}

impl Default for HandlerRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl HandlerRegistry {
    pub fn new() -> Self {
        Self {
            handlers: scc::HashMap::with_hasher(RandomState::new()),
            destroy_hooks: std::sync::Mutex::new(Vec::new()),
            navigation_cleanup_hooks: CloseHooks::default(),
            cleanup_hooks: CloseHooks::default(),
            drain_hooks: CloseHooks::default(),
            view_navigation_hooks: CloseHooks::default(),
            view_read_hooks: CloseHooks::default(),
        }
    }

    /// Register a handler for a command key.
    ///
    /// If a handler was already registered for this key, it is replaced.
    /// This enables modules to override built-in handlers.
    pub fn on(
        &self,
        key: impl Into<String>,
        handler: impl Fn(Command, &HandlerContext) + Send + Sync + 'static,
    ) {
        self.register(key.into(), HandlerFn::Sync(Box::new(handler)), false);
    }

    pub(crate) fn on_builtin(
        &self,
        key: &str,
        handler: impl Fn(Command, &HandlerContext) + Send + Sync + 'static,
    ) {
        self.register(key.into(), HandlerFn::Sync(Box::new(handler)), true);
    }

    pub(crate) fn on_foreground_listing(
        &self,
        handler: impl Fn(Command, &HandlerContext) + Send + Sync + 'static,
    ) {
        self.on_builtin(FOREGROUND_LISTING, handler);
    }

    /// Register a handler that awaits capacity when delivering lossless events.
    pub fn on_async(
        &self,
        key: impl Into<String>,
        handler: impl for<'a> Fn(Command, &'a HandlerContext) -> HandlerFuture<'a>
        + Send
        + Sync
        + 'static,
    ) {
        self.register(key.into(), HandlerFn::Async(Box::new(handler)), false);
    }

    pub(crate) fn on_builtin_async(
        &self,
        key: &str,
        handler: impl for<'a> Fn(Command, &'a HandlerContext) -> HandlerFuture<'a>
        + Send
        + Sync
        + 'static,
    ) {
        self.register(key.into(), HandlerFn::Async(Box::new(handler)), true);
    }

    fn register(&self, key: String, callback: HandlerFn, builtin_only: bool) {
        let _ = self.handlers.upsert_sync(
            key,
            Arc::new(Handler {
                callback,
                builtin_only,
            }),
        );
    }

    /// Register a cleanup hook called when a session is destroyed.
    ///
    /// Multiple hooks can be registered (one per module). They run
    /// after built-in work settles, before the Session is removed.
    pub fn on_session_destroy(
        &self,
        hook: impl Fn(SessionId, &HandlerContext) + Send + Sync + 'static,
    ) {
        self.destroy_hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::new(hook));
    }

    pub(crate) fn on_cleanup<C: Send + 'static>(
        &self,
        actor: &'static str,
        tx: flume::Sender<C>,
        close: fn(SessionId, CloseAck) -> C,
    ) {
        Self::register_close(&self.cleanup_hooks, actor, tx, close);
    }

    pub(crate) fn on_navigation_cleanup<C: Send + 'static>(
        &self,
        actor: &'static str,
        tx: flume::Sender<C>,
        close: fn(SessionId, CloseAck) -> C,
    ) {
        Self::register_close(&self.navigation_cleanup_hooks, actor, tx, close);
    }

    pub(crate) fn on_drain<C: Send + 'static>(
        &self,
        actor: &'static str,
        tx: flume::Sender<C>,
        close: fn(SessionId, CloseAck) -> C,
    ) {
        Self::register_close(&self.drain_hooks, actor, tx, close);
    }

    pub(crate) fn on_view_navigation_cleanup<C: Send + 'static>(
        &self,
        actor: &'static str,
        tx: flume::Sender<C>,
        close: fn(ViewKey, CloseAck) -> C,
    ) {
        Self::register_close(&self.view_navigation_hooks, actor, tx, close);
    }

    pub(crate) fn on_view_read_cleanup<C: Send + 'static>(
        &self,
        actor: &'static str,
        tx: flume::Sender<C>,
        close: fn(ViewKey, CloseAck) -> C,
    ) {
        Self::register_close(&self.view_read_hooks, actor, tx, close);
    }

    pub(crate) async fn cleanup_view(&self, key: ViewKey) -> Result<(), CoreError> {
        // The navigator can enqueue a scan until it removes the view.
        let navigation = Self::run_close_hooks(&self.view_navigation_hooks, key).await;
        navigation.and(Self::run_close_hooks(&self.view_read_hooks, key).await)
    }

    fn register_close<K: 'static, C: Send + 'static>(
        hooks: &CloseHooks<K>,
        actor: &'static str,
        tx: flume::Sender<C>,
        close: fn(K, CloseAck) -> C,
    ) {
        hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::new(move |key| {
                let (done, result) = flume::bounded(1);
                let sent = tx.send(close(key, done)).is_ok();
                Box::pin(async move {
                    if !sent {
                        return Err(CoreError::actor(actor, "Cleanup command channel closed"));
                    }
                    result.recv_async().await.map_err(|_| {
                        CoreError::actor(actor, "Actor stopped before acknowledging cleanup")
                    })?
                })
            }));
    }

    pub(crate) async fn cleanup_session(&self, session: SessionId) -> Result<(), CoreError> {
        // Fence scans that the navigator forwards from its command queue before closing.
        let navigation = Self::run_close_hooks(&self.navigation_cleanup_hooks, session).await;
        navigation.and(Self::run_close_hooks(&self.cleanup_hooks, session).await)
    }

    pub(crate) async fn drain_session(&self, session: SessionId) -> Result<(), CoreError> {
        Self::run_close_hooks(&self.drain_hooks, session).await
    }

    async fn run_close_hooks<K: Copy>(hooks: &CloseHooks<K>, key: K) -> Result<(), CoreError> {
        let hooks = hooks.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let pending: Vec<_> = hooks.iter().map(|hook| hook(key)).collect();
        let mut result = Ok(());
        for close in pending {
            result = result.and(close.await);
        }
        result
    }

    /// Dispatch a command to its registered handler.
    ///
    /// Returns `true` if a handler accepted the command for dispatch.
    pub async fn dispatch(&self, command: Command, ctx: &HandlerContext) -> bool {
        self.dispatch_or_return(command, ctx).await.is_none()
    }

    pub(crate) async fn dispatch_or_return(
        &self,
        command: Command,
        ctx: &HandlerContext,
    ) -> Option<Command> {
        // Await delivery after releasing the registry guard so registration can proceed.
        let Some(handler) = self
            .handlers
            .read_sync(command.key(), |_, handler| Arc::clone(handler))
        else {
            return Some(command);
        };
        if handler.builtin_only && matches!(command.unscoped(), Command::Extension { .. }) {
            return Some(command);
        }
        let foreground_listing = match command.unscoped() {
            Command::Scan { load, .. } => !load.is_continuation(),
            Command::CancelScan { .. } => true,
            _ => false,
        };
        // Competing intents must enter the Navigator in router order before reaching the Scanner.
        let handler = if handler.builtin_only && foreground_listing {
            self.handlers
                .read_sync(FOREGROUND_LISTING, |_, handler| {
                    handler.builtin_only.then(|| Arc::clone(handler))
                })
                .flatten()
                .unwrap_or(handler)
        } else {
            handler
        };
        let scoped;
        let (command, ctx) = match command {
            Command::InView { view, command } => {
                scoped = HandlerContext {
                    view: Some(view),
                    ..ctx.clone()
                };
                (command.into_command(), &scoped)
            }
            command => (command, ctx),
        };
        match &handler.callback {
            HandlerFn::Sync(handler) => handler(command, ctx),
            HandlerFn::Async(handler) => handler(command, ctx).await,
        }
        None
    }

    fn destroy_hooks(&self) -> Vec<DestroyHookFn> {
        self.destroy_hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Run all session-destroy hooks for the given session.
    pub fn run_destroy_hooks(&self, session: SessionId, ctx: &HandlerContext) {
        for hook in self.destroy_hooks() {
            hook(session, ctx);
        }
    }

    pub(crate) async fn await_destroy_hooks(
        &self,
        session: SessionId,
        ctx: &HandlerContext,
    ) -> Result<(), CoreError> {
        let hooks = self.destroy_hooks();
        if hooks.is_empty() {
            return Ok(());
        }
        let ctx = ctx.clone();
        // Synchronous hooks may wait for event capacity on the caller's thread.
        tokio::task::spawn_blocking(move || {
            for hook in hooks {
                hook(session, &ctx);
            }
        })
        .await
        .map_err(|error| CoreError::actor("Session cleanup", error.to_string()))
    }

    /// Check whether a handler is registered for a key.
    pub fn has_handler(&self, key: &str) -> bool {
        self.handlers.contains_sync(key)
    }
}

impl std::fmt::Debug for HandlerRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandlerRegistry")
            .field("handler_count", &self.handlers.len())
            .finish()
    }
}

/// Context provided to modules during initialization.
///
/// Borrows from FilerCore's internals so modules can register handlers,
/// spawn actors, and access shared infrastructure.
pub struct ModuleContext<'a> {
    /// Bounded event sink. Progress updates coalesce by scope while terminal,
    /// page, and change events remain lossless.
    pub events: EventSink,
    /// Session manager — for session-aware modules
    pub sessions: &'a SessionManager,
    /// Location registry for descriptor and route resolution.
    pub registry: &'a NodeRegistry,
    /// Actor system — spawn your actors here
    pub actors: &'a ActorSystem,
    /// Handler registry — register your command handlers here
    pub handlers: &'a HandlerRegistry,
}

/// A module bundles command handlers with the actors they dispatch to.
///
/// Modules are the unit of composition for filer-core. Each module:
/// 1. Creates its internal channels
/// 2. Registers command handlers via `ctx.handlers.on()`
/// 3. Optionally registers session-destroy hooks
/// 4. Spawns its actors via `ctx.actors.spawn()`
///
/// # Example
///
/// ```ignore
/// use filer_core::{Actor, Module};
/// use filer_core::api::module::ModuleContext;
///
/// struct MyModule;
///
/// impl Module for MyModule {
///     fn init(self: Box<Self>, ctx: ModuleContext<'_>) {
///         let (tx, rx) = flume::unbounded();
///
///         ctx.handlers.on("my.command", move |cmd, _ctx| {
///             let _ = tx.send(cmd);
///         });
///
///         ctx.actors.spawn(MyActor::new(rx, ctx.events.clone()));
///     }
/// }
/// ```
pub trait Module: Send + 'static {
    /// Initialize the module: register handlers and spawn actors.
    ///
    /// Called once during [`FilerCore::load()`]. After this returns,
    /// the module is consumed and its actors are running.
    fn init(self: Box<Self>, ctx: ModuleContext<'_>);
}
