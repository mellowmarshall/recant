//! Deterministic CLI for multi-architecture Pareto co-design reports.
//!
//! ```text
//! recant-pareto [pareto] [--format json|markdown] [--regime all|edge|room|cryo77k|optical]
//! ```

use std::process::ExitCode;

use recant_energy::pareto::{OperatingRegime, evaluate_all_regimes, evaluate_regime};
use recant_energy::pareto_render::{
    render_pareto_json, render_pareto_markdown, render_regime_json, render_regime_markdown,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Markdown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RegimeSelection {
    All,
    One(OperatingRegime),
}

fn parse_args(args: &[String]) -> Result<(OutputFormat, RegimeSelection), String> {
    let mut format = OutputFormat::Markdown;
    let mut regime = RegimeSelection::All;
    let mut idx = 0;
    if args.first().map(String::as_str) == Some("pareto") {
        idx = 1;
    }
    while idx < args.len() {
        match args[idx].as_str() {
            "--format" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--format requires `json` or `markdown`".to_string())?;
                format = match value.as_str() {
                    "json" => OutputFormat::Json,
                    "markdown" | "md" => OutputFormat::Markdown,
                    other => return Err(format!("unknown --format `{other}`")),
                };
            }
            "--regime" => {
                idx += 1;
                let value = args.get(idx).ok_or_else(|| {
                    "--regime requires `all`, `edge`, `room`, `cryo77k`, or `optical`".to_string()
                })?;
                regime = if value == "all" {
                    RegimeSelection::All
                } else {
                    OperatingRegime::parse_cli(value)
                        .map(RegimeSelection::One)
                        .ok_or_else(|| format!("unknown --regime `{value}`"))?
                };
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
        idx += 1;
    }
    Ok((format, regime))
}

fn run(args: &[String]) -> Result<String, String> {
    let (format, regime) = parse_args(args)?;
    match (regime, format) {
        (RegimeSelection::All, OutputFormat::Json) => {
            let report = evaluate_all_regimes().map_err(|e| e.to_string())?;
            Ok(render_pareto_json(&report))
        }
        (RegimeSelection::All, OutputFormat::Markdown) => {
            let report = evaluate_all_regimes().map_err(|e| e.to_string())?;
            Ok(render_pareto_markdown(&report))
        }
        (RegimeSelection::One(r), OutputFormat::Json) => {
            let rep = evaluate_regime(r).map_err(|e| e.to_string())?;
            Ok(render_regime_json(&rep))
        }
        (RegimeSelection::One(r), OutputFormat::Markdown) => {
            let rep = evaluate_regime(r).map_err(|e| e.to_string())?;
            Ok(render_regime_markdown(&rep))
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!(
                "recant-pareto: {err}\nusage: recant-pareto [pareto] [--format json|markdown] [--regime all|edge|room|cryo77k|optical]"
            );
            ExitCode::from(2)
        }
    }
}
