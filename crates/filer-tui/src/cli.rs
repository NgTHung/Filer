use std::path::PathBuf;

use clap::Parser;

fn get_current_path() -> PathBuf {
    let path = std::env::current_dir();
    path.unwrap_or_default()
}

#[derive(Debug, Parser)]
pub struct Args {
    #[arg(short, long, default_value=get_current_path().into_os_string())]
    pub location: PathBuf,
}
