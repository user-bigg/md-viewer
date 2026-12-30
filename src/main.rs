use std::{env, path::PathBuf, process::ExitCode};

use md_viewer::{core::formats, ui::app};

fn main() -> ExitCode {
    let path = env::args_os().nth(1).map(PathBuf::from);
    if let Some(path) = &path
        && let Err(error) = formats::check(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("mdv: {}: {error}", path.display());
        return ExitCode::FAILURE;
    }
    if app::run(path.as_deref()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
