//! `recant-engine-report OUT.md [--check]`
//! `recant-engine-report --apps OUT.md [--check]`
//! `recant-engine-report --tank-trace KERNEL OUT.tsv`
//!
//! Runs the report's kernel instances on the engine model, checks each
//! against its golden function, and writes spec/engine/MODEL.md. With
//! `--apps` it writes the engine applications of spec/engine/APPS.md
//! (`recant_engine::apps_report`) instead. With `--check` it writes
//! nothing and fails if OUT.md differs from what it would write. With
//! `--tank-trace` it writes the Gated per-cycle tank load of kernel
//! KERNEL (`crc32`, `chacha20-qr`, `chacha20`, `fir`, `fft`, `gemm`) as
//! TSV (`recant_engine::tank_trace`).

use std::process::ExitCode;

use recant_engine::ledger::Mode;

fn tank_trace(kernel: &str, out: &str) -> Result<(), String> {
    let cases = recant_engine::cases::all().map_err(|e| format!("{e:?}"))?;
    let c = cases
        .iter()
        .find(|c| c.key == kernel)
        .ok_or(format!("no kernel {kernel}"))?;
    let t = recant_engine::tank_trace::rows(c.run.engine.array().config(), Mode::Gated)?;
    std::fs::write(out, t.tsv()).map_err(|e| format!("{out}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, kernel, out] = &args[..]
        && flag == "--tank-trace"
    {
        return match tank_trace(kernel, out) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("recant-engine-report: {e}");
                ExitCode::from(1)
            }
        };
    }
    let check = args.iter().any(|a| a == "--check");
    let apps = args.iter().any(|a| a == "--apps");
    let files: Vec<&String> = args
        .iter()
        .filter(|a| *a != "--check" && *a != "--apps")
        .collect();
    let [out] = files[..] else {
        eprintln!(
            "usage: recant-engine-report [--apps] OUT.md [--check] | recant-engine-report --tank-trace KERNEL OUT.tsv"
        );
        return ExitCode::from(2);
    };
    let rendered = match apps {
        true => recant_engine::apps_report::render(),
        false => recant_engine::report::render(),
    };
    let text = match rendered {
        Ok(t) => t,
        Err(e) => {
            eprintln!("recant-engine-report: {e}");
            return ExitCode::from(1);
        }
    };
    if check {
        if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
            eprintln!("{out} is stale: run scripts/generate/all.sh");
            return ExitCode::from(1);
        }
    } else if let Err(e) = std::fs::write(out, text) {
        eprintln!("{out}: {e}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
