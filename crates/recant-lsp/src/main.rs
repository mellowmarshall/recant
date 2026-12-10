#![doc = "Recant language server executable."]

use std::{ffi::OsString, io, process::ExitCode};

const USAGE: &str = "\
usage: recant-lsp [--stdio | --version | --help]

Serve the Language Server Protocol for Recant over standard input and output.

  --stdio      serve LSP over stdin and stdout (the default)
  --version    print the version and exit
  -h, --help   print this help and exit";

fn serve() -> ExitCode {
    match recant_lsp::serve(io::stdin().lock(), io::stdout().lock()) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("recant-lsp: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage_error(args: &[OsString]) -> ExitCode {
    let problem = match args {
        [arg] => format!("unexpected argument `{}`", arg.to_string_lossy()),
        _ => "expected at most one argument".to_string(),
    };
    eprintln!("recant-lsp: {problem}\n{USAGE}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => serve(),
        [arg] if arg == "--stdio" => serve(),
        [arg] if arg == "--version" => {
            println!("recant-lsp {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [arg] if arg == "-h" || arg == "--help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => usage_error(&args),
    }
}
