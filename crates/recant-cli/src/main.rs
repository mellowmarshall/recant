//! `recant`: the compiler driver (the `recant_cli` library is the crate's
//! documentation).

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let Some(path) = std::env::var_os("RECANT_METER_OUT").filter(|p| !p.is_empty()) else {
        return recant_cli::main_with(args).code();
    };
    let (exit, work) = recant_meter::measure(|| recant_cli::main_with(args));
    if let Err(e) = std::fs::write(&path, recant_meter::write_work(&work)) {
        eprintln!("recant: {}: {e}", path.to_string_lossy());
        return recant_cli::exit::Exit::Io.code();
    }
    exit.code()
}
