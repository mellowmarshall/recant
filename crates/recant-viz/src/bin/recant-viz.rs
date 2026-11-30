//! `recant-viz [-o OUT.html] [--cycles N] [--samples N] [--columns N]`
//!
//! Runs the report kernels on the engine model, prices them, runs the
//! charge-map programs on the emulator, reads the SPICE records, and writes
//! the self-contained HTML page of `recant_viz::page::html` to OUT.html,
//! or to stdout without `-o`. `--cycles` is the most cycles of a tank
//! trace drawn (default 64), `--samples` the clock-wave samples per cycle
//! (default 64), `--columns` the charge map's columns per run direction
//! (default 64).

use std::io::Write;
use std::process::ExitCode;

use recant_viz::report::{Options, Report};

const USAGE: &str = "usage: recant-viz [-o OUT.html] [--cycles N] [--samples N] [--columns N]";

/// The parsed command line: options and the output path.
fn parse(args: &[String]) -> Result<(Options, Option<String>), String> {
    let mut o = Options::default();
    let mut out = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or(format!("{a} needs a value"));
        let count = |v: &String| match v.parse::<usize>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(format!("{a}: not a positive count: {v}")),
        };
        match a.as_str() {
            "-o" => out = Some(value()?.clone()),
            "--cycles" => o.window = count(value()?)?,
            "--samples" => o.samples = count(value()?)?,
            "--columns" => o.columns = count(value()?)?,
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    Ok((o, out))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (options, out) = match parse(&args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("recant-viz: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let html = match Report::gather(options).and_then(|r| recant_viz::page::html(&r)) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("recant-viz: {e}");
            return ExitCode::from(1);
        }
    };
    let written = match &out {
        Some(path) => std::fs::write(path, html).map_err(|e| format!("{path}: {e}")),
        None => std::io::stdout()
            .lock()
            .write_all(html.as_bytes())
            .map_err(|e| format!("stdout: {e}")),
    };
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("recant-viz: {e}");
            ExitCode::from(1)
        }
    }
}
