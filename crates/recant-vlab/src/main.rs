#![doc = "Virtual lab command line."]
use std::process::ExitCode;

fn main() -> ExitCode {
    match recant_vlab::cli::run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
