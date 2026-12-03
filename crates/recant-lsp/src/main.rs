#![doc = "Recant language server executable."]

use std::{io, process::ExitCode};

fn main() -> ExitCode {
    if std::env::args_os().skip(1).eq(["--version"]) {
        println!("recant-lsp {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match recant_lsp::serve(io::stdin().lock(), io::stdout().lock()) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("recant-lsp: {error}");
            ExitCode::FAILURE
        }
    }
}
