#![doc = "Command line interface to recant-lab."]

use std::process::ExitCode;

fn main() -> ExitCode {
    match recant_lab::run(std::env::args_os()) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
