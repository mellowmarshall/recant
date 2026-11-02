//! Run the Baseline A flow and print its energy table.
//!
//! ```text
//! recant-baseline [--work DIR] run [STEP...]   run the steps (default: all), then report
//! recant-baseline [--work DIR] report          read the outputs, check them, print the table
//! ```
//!
//! The work directory defaults to `/data/Dev/recant/scratch/baseline/run`;
//! the tools come from `RECANT_TOOLS` (`scripts/baseline/setup.sh`). The
//! report is also written to `summary.md` in the work directory. The exit
//! status is non-zero when a step fails or a check fails.

use recant_baseline::flow::{Flow, STEPS};
use recant_baseline::summary::Summary;
use recant_baseline::tools::Tools;
use std::path::PathBuf;
use std::process::ExitCode;

fn report(flow: &Flow) -> Result<bool, String> {
    let s = Summary::read(flow)?;
    let md = s.markdown();
    let failures = s.failures();
    let mut text = md.clone();
    if !failures.is_empty() {
        text.push_str("\n## Failed checks\n\n");
        for f in &failures {
            text.push_str(&format!("- {f}\n"));
        }
    }
    std::fs::write(flow.work.join("summary.md"), &text).map_err(|e| e.to_string())?;
    print!("{text}");
    Ok(failures.is_empty())
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut work = PathBuf::from("/data/Dev/recant/scratch/baseline/run");
    if args.first().map(String::as_str) == Some("--work") && args.len() > 1 {
        work = PathBuf::from(args.remove(1));
        args.remove(0);
    }
    let flow = Flow {
        tools: Tools::from_env(),
        work,
    };
    let result = match args.first().map(String::as_str) {
        Some("run") => {
            let steps: Vec<&str> = if args.len() > 1 {
                args[1..].iter().map(String::as_str).collect()
            } else {
                STEPS.to_vec()
            };
            steps
                .iter()
                .try_for_each(|s| {
                    eprintln!("== {s}");
                    flow.step(s)
                })
                .and_then(|()| report(&flow))
        }
        Some("report") => report(&flow),
        _ => Err("usage: recant-baseline [--work DIR] run [STEP...] | report".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
