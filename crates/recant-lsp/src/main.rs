#![doc = "Recant language server executable."]

use std::{io, process::ExitCode};

fn main() -> ExitCode {
    match recant_lsp::serve(io::stdin().lock(), io::stdout().lock()) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("recant-lsp: {error}");
            ExitCode::FAILURE
        }
    }
}
