use color_eyre::eyre::Ok;
use filer_core::LocationRef;

use crate::update::update;

mod cli;
mod logger;
mod model;
mod runtime;
mod update;
mod utils;
mod view;

#[tokio::main]
async fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;
    let _log = logger::init()?;

    let start = utils::start_location()?;
    let mut runtime = crate::runtime::Runtime::connect().await?;
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut runtime, start).await;
    ratatui::restore();

    let shutdown = runtime.shutdown().await;
    if let (Err(_), Err(error)) = (&result, &shutdown) {
        tracing::error!("core shutdown failed: {error}");
    }
    result?;
    shutdown?;
    Ok(())
}

async fn run(
    terminal: &mut ratatui::DefaultTerminal,
    runtime: &mut runtime::Runtime,
    start: LocationRef,
) -> color_eyre::Result<()> {
    let (mut model, effects) = update::init(start);
    runtime.run_effects(effects)?;

    loop {
        terminal.draw(|f| view::draw(&model, f))?;
        let msg = runtime.next_message().await;

        if let Some(msg) = msg {
            runtime.run_effects(update(&mut model, msg))?;
        }

        if model.current_state == model::RunningState::Quit {
            return Ok(());
        }
    }
}
