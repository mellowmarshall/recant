//! `recant`: the compiler driver (the `recant_cli` library is the crate's
//! documentation).

use std::process::ExitCode;

fn main() -> ExitCode {
    recant_cli::main_with(std::env::args_os().skip(1).collect()).code()
}
