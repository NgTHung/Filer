use color_eyre::eyre::Ok;
use filer_core::LocationRef;

use filer_tui::{logger, model, runtime, update, update::update, utils, view};

#[tokio::main]
async fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;
    let _log = logger::init()?;

    let start = utils::start_location()?;
    let mut runtime = runtime::Runtime::connect().await?;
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
    let size = terminal.size()?;
    runtime.run_effects(update(
        &mut model,
        model::Message::Resize {
            width: size.width,
            height: size.height,
        },
    ))?;
    loop {
        terminal.draw(|f| view::draw(&model, f))?;
        // Inputs that map to no message change nothing, so they skip the redraw.
        let msg = loop {
            if let Some(msg) = runtime.next_message().await {
                break msg;
            }
        };
        runtime.run_effects(update(&mut model, msg))?;

        if model.current_state == model::RunningState::Quit {
            return Ok(());
        }
    }
}
