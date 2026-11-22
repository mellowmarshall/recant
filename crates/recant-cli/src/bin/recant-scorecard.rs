//! `recant-scorecard` (#52): reproducible Beachhead Crypto & DSP
//! profitability scorecard covering all 12 beachhead workloads.
//! `--opt` adds each kernel's optimized figures, shown only when Z3 proves
//! them (`recant_cli::scorecard_opt`, #714).
//!
//! Usage:
//!   recant-scorecard [--ir FILE.ll] [--params FILE] [--cmos-rv32] [--opt] [--json] [--out FILE]

use recant_cli::scorecard;
use recant_cli::scorecard_md;
use recant_cli::scorecard_types::ScorecardOpts;
use recant_energy::{DEFAULT_PATH, default_set, parse};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: recant-scorecard [--ir FILE.ll] [--params FILE] [--cmos-rv32] [--opt] [--json] [--out FILE]";

fn run(args: &[String]) -> Result<(), String> {
    let mut ir: Option<PathBuf> = None;
    let mut params_path: Option<String> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut as_json = false;
    let mut measure_rv32 = false;
    let mut opt = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--cmos-rv32" => {
                measure_rv32 = true;
                i += 1;
            }
            "--opt" => {
                opt = true;
                i += 1;
            }
            "--ir" => {
                let v = args.get(i + 1).ok_or("--ir takes a file path")?;
                ir = Some(PathBuf::from(v));
                i += 2;
            }
            "--params" => {
                let v = args.get(i + 1).ok_or("--params takes a file path")?;
                params_path = Some(v.clone());
                i += 2;
            }
            "--out" => {
                let v = args.get(i + 1).ok_or("--out takes a file path")?;
                out_path = Some(PathBuf::from(v));
                i += 2;
            }
            other => return Err(format!("unknown argument `{other}`\n{USAGE}")),
        }
    }

    let (params, params_label) = match params_path {
        Some(f) => {
            let txt = std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?;
            (parse(&txt).map_err(|e| format!("{f}: {e}"))?, f)
        }
        None => (default_set(), DEFAULT_PATH.to_string()),
    };

    let opts = ScorecardOpts { measure_rv32, opt };
    let sc = scorecard::build(Path::new("."), ir.as_deref(), &params, &params_label, &opts)?;
    let rendered = if as_json {
        scorecard_md::json(&sc)
    } else {
        scorecard_md::markdown(&sc)
    };
    match out_path {
        Some(p) => std::fs::write(&p, rendered).map_err(|e| format!("{}: {e}", p.display())),
        None => {
            print!("{rendered}");
            Ok(())
        }
    }
}

fn run_exit(args: &[String]) -> ExitCode {
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("recant-scorecard: {e}");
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
        eprintln!("recant-scorecard: {}: {e}", path.to_string_lossy());
        return ExitCode::FAILURE;
    }
    exit
}
