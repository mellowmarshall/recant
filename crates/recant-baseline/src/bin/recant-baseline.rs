//! Run the Baseline A flow and print its energy tables.
//!
//! ```text
//! recant-baseline [OPTIONS] run [STEP...]   run the steps (default: all), then report
//! recant-baseline [OPTIONS] report          read the outputs, check them, print the tables
//! recant-baseline crossover                 analytical RV32I CMOS vs 2LAL crossover table
//! recant-baseline codesign [--format json|markdown]  multi-architecture co-design report
//! recant-baseline dvfs [--format json|markdown]      verified-kernel DVFS thermal-corner report
//! recant-baseline wires RUN OUT.tsv         the routed-net statistics of the run directory RUN
//!                                           (one design's, holding pnr/), issue #17
//! recant-baseline energy-tsv OUT.tsv [--read-by WHO] LABEL=REPORT.md...  the energy per
//!                                           workload of the reports (energy_tsv), issue #23;
//!                                           WHO reads the table (the header names it)
//!
//! OPTIONS: --work DIR        the work directory
//!          --core NAME       the core (core::CORES: picorv32, the default, or
//!                            cv32e40p, Baseline B, #49)
//!          --design NAME     only this design option (design::DESIGNS)
//!          --workload NAME   only these workloads (suite::NAMES; repeatable)
//!          --validate NAME   also sample this short workload (repeatable)
//!          --jobs N          simulations and power analyses at once (default 1)
//! ```
//!
//! The work directory defaults to `/data/Dev/recant/scratch/baseline/run`;
//! the tools come from `RECANT_TOOLS` (`scripts/baseline/setup.sh`). The
//! report is also written to `summary.md` in the core's directory of the
//! work directory, and for CV32E40P its gated design's energy table to
//! `baseline_b.tsv` there. The exit status is non-zero when a step fails or a
//! check fails.

use recant_baseline::core::Core;
use recant_baseline::design::Gating;
use recant_baseline::flow::{Flow, STEPS};
use recant_baseline::summary::Summary;
use recant_baseline::tools::Tools;
use recant_baseline::{wire_routes, workload};
use std::path::PathBuf;
use std::process::ExitCode;

fn report(flow: &Flow) -> Result<bool, String> {
    let (failures, mut text) = match flow.core {
        Core::PicoRV32 => {
            let s = Summary::read(flow)?;
            (s.failures(), s.markdown())
        }
        Core::Cv32e40p => {
            let r = recant_baseline::report_b::ReportB::read(flow)?;
            let versions = flow.tools.root().join("baseline-versions.txt");
            let versions = std::fs::read_to_string(&versions)
                .map_err(|e| format!("{}: {e}", versions.display()))?;
            if let Some(tsv) = r.tsv(&versions) {
                let out = flow.root().join("baseline_b.tsv");
                std::fs::write(&out, tsv).map_err(|e| format!("{}: {e}", out.display()))?;
            }
            (r.failures(), r.markdown())
        }
    };
    if !failures.is_empty() {
        text.push_str("\n## Failed checks\n\n");
        for f in &failures {
            text.push_str(&format!("- {f}\n"));
        }
    }
    std::fs::write(flow.root().join("summary.md"), &text).map_err(|e| e.to_string())?;
    print!("{text}");
    Ok(failures.is_empty())
}

fn wires(tools: &Tools, run: &str, out: &str) -> Result<bool, String> {
    let (rows, skipped) = wire_routes::run(tools, std::path::Path::new(run))?;
    let odb = std::path::Path::new(run)
        .join("pnr")
        .join(recant_baseline::pnr::files::ODB);
    let real = std::fs::canonicalize(&odb).map_err(|e| format!("{}: {e}", odb.display()))?;
    let shown = real
        .ancestors()
        .nth(2)
        .unwrap_or(&real)
        .display()
        .to_string();
    let text = recant_spice::wire_nets::tsv(&wire_routes::head(&shown, &skipped), &rows);
    std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
    Ok(true)
}

fn energy_tsv(out: &str, mut reports: &[String]) -> Result<bool, String> {
    let mut read_by = recant_baseline::energy_tsv::READ_BY;
    if let [flag, who, rest @ ..] = reports
        && flag == "--read-by"
    {
        (read_by, reports) = (who.as_str(), rest);
    }
    if reports.is_empty() {
        return Err("energy-tsv: no LABEL=REPORT.md".into());
    }
    let texts = reports
        .iter()
        .map(|r| {
            let (label, path) = r
                .split_once('=')
                .ok_or(format!("{r}: LABEL=REPORT.md expected"))?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            Ok((label.to_string(), text))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let text = recant_baseline::energy_tsv::table(&texts, read_by)?;
    std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
    Ok(true)
}

/// Read the options; the remaining arguments are the command.
fn parse(mut args: Vec<String>) -> Result<(Flow, Vec<String>), String> {
    let mut flow = Flow::all(
        Core::PicoRV32,
        Tools::from_env(),
        PathBuf::from("/data/Dev/recant/scratch/baseline/run"),
    );
    let mut chosen = false;
    while args.first().is_some_and(|a| a.starts_with("--")) {
        let opt = args.remove(0);
        let value = (!args.is_empty())
            .then(|| args.remove(0))
            .ok_or(format!("{opt} needs a value"))?;
        match opt.as_str() {
            "--work" => flow.work = PathBuf::from(value),
            "--core" => {
                flow.core = Core::from_name(&value).ok_or(format!("no core {value:?}"))?;
                if !chosen {
                    flow.workloads = flow.core.workloads();
                }
            }
            "--design" => {
                flow.designs =
                    vec![Gating::from_name(&value).ok_or(format!("no design {value:?}"))?];
            }
            "--workload" => {
                let w = workload::index(&value).ok_or(format!("no workload {value:?}"))?;
                if !std::mem::replace(&mut chosen, true) {
                    flow.workloads.clear();
                }
                if flow.workloads.contains(&w) {
                    return Err(format!("--workload {value} given twice"));
                }
                flow.workloads.push(w);
            }
            "--validate" => flow
                .validate
                .push(workload::index(&value).ok_or(format!("no workload {value:?}"))?),
            "--jobs" => {
                flow.jobs = value
                    .parse()
                    .map_err(|_| format!("--jobs {value:?}: not a count"))?;
            }
            _ => return Err(format!("unknown option {opt}")),
        }
    }
    if let Some(&w) = flow.validate.iter().find(|w| !flow.workloads.contains(w)) {
        return Err(format!(
            "--validate {}: not a workload of this run",
            recant_baseline::suite::NAMES[w]
        ));
    }
    Ok((flow, args))
}

fn codesign_cmd(args: &[String]) -> Result<bool, String> {
    let json = match args {
        [] => false,
        [flag, fmt] if flag == "--format" && (fmt == "markdown" || fmt == "md") => false,
        [flag, fmt] if flag == "--format" && fmt == "json" => true,
        _ => return Err("usage: recant-baseline codesign [--format json|markdown]".into()),
    };
    let cfg = recant_baseline::codesign::CodesignConfig::default_analytical();
    let report = recant_baseline::codesign::evaluate_codesign(&cfg).map_err(|e| e.to_string())?;
    if json {
        print!("{}", recant_baseline::codesign::render_json(&report));
    } else {
        print!("{}", recant_baseline::codesign::render_markdown(&report));
    }
    Ok(true)
}

fn dvfs_cmd(args: &[String]) -> Result<bool, String> {
    let json = match args {
        [] => false,
        [flag, fmt] if flag == "--format" && (fmt == "markdown" || fmt == "md") => false,
        [flag, fmt] if flag == "--format" && fmt == "json" => true,
        _ => return Err("usage: recant-baseline dvfs [--format json|markdown]".into()),
    };
    let cfg = recant_baseline::dvfs_report::DvfsReportConfig::default_analytical();
    let report =
        recant_baseline::dvfs_report::evaluate_dvfs_report(&cfg).map_err(|e| e.to_string())?;
    if json {
        print!("{}", recant_baseline::dvfs_report::render_json(&report));
    } else {
        print!("{}", recant_baseline::dvfs_report::render_markdown(&report));
    }
    Ok(true)
}

fn main() -> ExitCode {
    let usage = "usage: recant-baseline [--work DIR] [--core NAME] [--design NAME] [--workload NAME]... [--validate NAME]... [--jobs N] run [STEP...] | report | crossover | codesign [--format json|markdown] | dvfs [--format json|markdown] | wires RUN OUT.tsv | energy-tsv OUT.tsv [--read-by WHO] LABEL=REPORT.md...";
    let result = parse(std::env::args().skip(1).collect()).and_then(|(flow, args)| {
        match args.first().map(String::as_str) {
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
            Some("crossover") if args.len() == 1 => {
                print!("{}", recant_baseline::crossover::tsv()?);
                Ok(true)
            }
            Some("codesign") => codesign_cmd(&args[1..]),
            Some("dvfs") => dvfs_cmd(&args[1..]),
            Some("wires") if args.len() == 3 => wires(&flow.tools, &args[1], &args[2]),
            Some("energy-tsv") if args.len() >= 3 => energy_tsv(&args[1], &args[2..]),
            _ => Err(usage.into()),
        }
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
