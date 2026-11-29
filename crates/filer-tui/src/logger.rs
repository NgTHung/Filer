use std::{fs::File, path::PathBuf};
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

pub fn init() -> color_eyre::Result<PathBuf> {
    // One fixed file per run, because a file explorer gets launched from
    // anywhere and a log per run in the current directory litters every folder.
    let path = std::env::temp_dir().join("filer-tui.log");
    let file = File::create(&path)?;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::registry()
        .with(filter)
        .with(
            fmt::layer()
                .with_ansi(false)
                .with_file(true)
                .with_line_number(true)
                .with_writer(file)
                .with_timer(fmt::time::Uptime::default()),
        )
        .try_init()?;

    Ok(path)
}
