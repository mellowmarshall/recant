//! `recant-diff-eta` (#53): the differential suite's η report: every
//! no_std Rust and C99 algorithm of the differential suites lifted from
//! real RV32IM IR, checked against native results forward and backward on
//! both engines, counted by class and priced under the stage-2 sets
//! (`recant_cli::diff_eta` states it). The exit is 1 when any algorithm
//! failed a check (a refusal by the lifter is a row, not a failure).
//!
//! Usage:
//!   recant-diff-eta [--tsv] [--only WORD]... [--out FILE]

use recant_cli::diff_eta::SUITES;
use recant_cli::diff_eta_md::{markdown, tsv};
use recant_cli::diff_eta_report::report;
use std::process::ExitCode;

const USAGE: &str = "usage: recant-diff-eta [--tsv] [--only WORD]... [--out FILE]";

fn run(args: &[String]) -> Result<bool, String> {
    let (mut as_tsv, mut out, mut only) = (false, None, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(true);
            }
            "--tsv" => as_tsv = true,
            "--only" => only.push(it.next().ok_or("--only takes a word")?.clone()),
            "--out" => out = Some(it.next().ok_or("--out takes a file path")?.clone()),
            other => return Err(format!("unknown argument `{other}`\n{USAGE}")),
        }
    }
    let r = report(&SUITES, &only)?;
    let text = if as_tsv { tsv(&r) } else { markdown(&r) };
    match out {
        Some(p) => std::fs::write(&p, text).map_err(|e| format!("{p}: {e}"))?,
        None => print!("{text}"),
    }
    let failed: usize = r.summaries().iter().map(|s| s.failed).sum();
    if failed > 0 {
        eprintln!("recant-diff-eta: {failed} algorithms failed a check");
    }
    Ok(failed == 0)
}

fn run_exit(args: &[String]) -> ExitCode {
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-diff-eta: {e}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = std::env::var_os("RECANT_METER_OUT").filter(|p| !p.is_empty()) else {
        return run_exit(&args);
    };
    let (exit, work) = recant_meter::measure(|| run_exit(&args));
    if let Err(e) = std::fs::write(&path, recant_meter::write_work(&work)) {
        eprintln!("recant-diff-eta: {}: {e}", path.to_string_lossy());
        return ExitCode::FAILURE;
    }
    exit
}
