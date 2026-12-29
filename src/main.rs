use std::{env, fs, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let Some(path) = env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: mdv FILE");
        return ExitCode::FAILURE;
    };
    match fs::read_to_string(&path) {
        Ok(source) => {
            md_viewer::ui::app::run(&path, &source);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            ExitCode::FAILURE
        }
    }
}
