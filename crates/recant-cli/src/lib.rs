#![doc = include_str!("../README.md")]

/// `eprintln!` that cannot panic: a closed or full stderr loses the line.
macro_rules! warn {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}

pub mod analyze;
pub mod analyze_deny;
pub mod analyze_json;
pub mod analyze_sites;
pub mod apps_auv;
pub mod apps_auv_tank;
pub mod apps_battery;
pub mod apps_battery_ekf;
pub mod apps_battery_hold;
pub mod apps_battery_md;
pub mod apps_battery_nvm;
pub mod apps_battery_power;
pub mod apps_battery_radio;
pub mod apps_battery_report;
pub mod args;
pub mod args_flags;
pub mod args_harness;
pub mod args_help;
#[doc = "Arguments for the thermodynamic linter."]
pub mod args_lint;
pub mod args_onnx;
pub mod args_test;
pub mod bench;
pub mod bindgen;
pub mod certify;
mod check_explain;
pub mod check_gate;
pub mod check_prove;
pub mod completions;
pub mod cost;
#[doc = "Interactive and scripted reversible trace debugging."]
pub mod debug;
pub mod diff;
pub mod diff_eta;
pub mod diff_eta_md;
pub mod diff_eta_price;
pub mod diff_eta_report;
pub mod diff_eta_run;
pub mod doc;
mod doc_check;
mod doc_cost;
mod doc_extract;
mod doc_generic;
mod doc_html;
mod doc_json;
mod doc_links;
mod doc_param;
mod doc_render;
mod doc_search;
mod doc_test;
pub mod energy_budget;
pub mod energy_lock;
pub mod energy_notes;
pub mod energy_programs;
pub mod exit;
#[doc = "Unified source formatter."]
pub mod fmt_cmd;
mod fmt_diff;
pub mod fuzz;
pub mod harness;
mod harness_json;
pub mod harness_vectors;
pub mod init;
pub mod init_templates;
mod lint;
pub mod man;
pub mod mir_export;
mod mir_stats;
mod named_runs;
mod named_store;
mod named_store_render;
pub mod onnx;
mod onnx_fields;
pub mod onnx_json;
mod onnx_record;
pub mod onnx_verify;
pub mod profile;
pub mod profile_cmos;
pub mod profile_energy;
mod profile_input;
pub mod profile_json;
mod profile_lifted;
pub mod profile_opt;
pub mod profile_phase;
pub mod profile_pisa;
pub mod profile_trace;
pub mod profile_watch;
mod project;
pub mod repl;
mod run_check;
mod run_trace;
mod run_trace_emu;
mod run_trace_json;
pub mod sarif;
pub mod scorecard;
mod scorecard_entry;
mod scorecard_entry_aes;
mod scorecard_entry_chacha;
mod scorecard_entry_md;
mod scorecard_entry_pid;
mod scorecard_entry_poly;
mod scorecard_entry_wavelet;
pub mod scorecard_md;
pub mod scorecard_opt;
mod scorecard_opt_md;
mod scorecard_spec;
pub mod scorecard_types;
pub mod source_budget;
mod source_entry;
pub mod stages;
pub mod test_runner;
mod test_runner_json;

use args::{Cmd, HINT};
use exit::Exit;
use std::ffi::OsString;

/// Run `recant` with `args` (without the program name) and say how it
/// ended. An argument that is not UTF-8 is a usage error.
pub fn main_with(args: Vec<OsString>) -> Exit {
    let args: Result<Vec<String>, OsString> = args.into_iter().map(OsString::into_string).collect();
    let parsed = match args {
        Ok(args) => args::parse(&args),
        Err(a) => Err(format!("the argument {a:?} is not UTF-8")),
    };
    match parsed {
        Ok(None) => {
            let help = format!("{}\n{}", args_help::usage(), exit::help());
            stages::say(&help).err().unwrap_or(Exit::Ok)
        }
        Ok(Some(cmd)) => command(cmd).unwrap_or_else(|e| e),
        Err(e) => stages::fail(Exit::Usage, format!("{e} {HINT}")),
    }
}

/// Run one command; `Err` is a failed stage, already reported.
fn command(cmd: Cmd) -> Result<Exit, Exit> {
    match cmd {
        Cmd::Debug(c) => debug::command(&c),
        Cmd::Fmt(c) => fmt_cmd::command(&c),
        Cmd::Init(c) => init::command(&c),
        Cmd::Diff(c) => diff::command(&c),
        Cmd::Fuzz(c) => fuzz::command(&c),
        Cmd::Bench(c) => bench::command(&c),
        Cmd::Repl(c) => repl::command(&c),
        Cmd::Doctor(c) => args::doctor::command(c),
        Cmd::Bindgen(c) => bindgen::command(&c),
        Cmd::Check(c) => check_gate::command(&c),
        Cmd::Lint(c) => lint::command(&c),
        Cmd::Laws { json } => {
            let text = match json {
                true => recant_syntax::laws::laws_json(),
                false => recant_syntax::laws::laws_table(),
            };
            stages::say(&text)?;
            Ok(Exit::Ok)
        }
        Cmd::Editions { json } => {
            let text = if json {
                recant_syntax::edition::editions_json()
            } else {
                recant_syntax::edition::editions_table()
            };
            stages::say(&text)?;
            Ok(Exit::Ok)
        }
        Cmd::Mir(a) => mir_export::command(&a),
        Cmd::Build {
            file,
            out,
            opt,
            msize,
            budgets,
        } => {
            let m = stages::module(&file, &stages::read(&file)?, opt)?;
            cost::gate(&file, budgets.as_deref())?;
            let declared = || {
                Some(named_store::declared_memory(&file))
                    .filter(|&n| n > 0 && stages::uses_memory(&m))
            };
            let msize = stages::msize(&m, msize.or_else(declared))?;
            let asm = stages::checked(&m, |c| stages::build_mem(c, msize))?.asm;
            match out {
                None => stages::say(&asm)?,
                Some(o) => std::fs::write(&o, asm)
                    .map_err(|e| stages::fail(Exit::Io, format!("{o}: {e}")))?,
            }
            Ok(Exit::Ok)
        }
        Cmd::Run {
            file,
            opts,
            input,
            opt,
            trace,
            json,
            sets,
            named,
            check,
        } => {
            if check.round_trip || check.both {
                let flags = run_trace::Flags { trace, json, named };
                run_check::command(&file, &opts, &input, (opt, &sets), check, flags)
            } else if trace.is_some() || json {
                let flags = run_trace::Flags { trace, json, named };
                run_trace::command(&file, &opts, &input, opt, &sets, flags)
            } else {
                let m = stages::module(&file, &stages::read(&file)?, opt)?;
                let opts = named_store::resolve(&file, &m, &sets, &opts)?;
                match named {
                    true => named_store_render::run(&file, &m, &opts, &input),
                    false => stages::run(&m, &opts, &input),
                }
            }
        }
        Cmd::Profile {
            file,
            lift,
            opts,
            input,
            opt,
            json,
            energy,
            sets,
        } => {
            let resolve = |mut e: args::EnergyOpts| {
                e.params = project::energy_params(&file, e.params)?;
                profile_cmos::resolve(&file, lift.as_deref(), &opts, e)
            };
            let energy = energy.map(resolve).transpose()?;
            profile::command(
                &file,
                lift.as_deref(),
                &opts,
                (&input, &sets),
                opt,
                json,
                energy.as_ref(),
            )
        }
        Cmd::Analyze {
            file,
            lift,
            opt,
            opts,
            input,
            json,
            mut energy,
            deny,
            sets,
        } => {
            energy.params = project::energy_params(&file, energy.params)?;
            let energy = profile_cmos::resolve(&file, lift.as_deref(), &opts, energy)?;
            analyze::command(
                &file,
                lift.as_deref(),
                opt,
                (&opts, &input, &sets),
                json,
                &energy,
                deny,
            )
        }
        Cmd::Onnx(c) => onnx::command(&c),
        Cmd::Harness(c) => harness::command(&c),
        Cmd::Test(c) => test_runner::command(&c),
        Cmd::Doc(c) => doc::command(&c),
        Cmd::Completions(c) => completions::command(&c),
        Cmd::Man(c) => man::command(&c),
        Cmd::Cost(c) => {
            let (params, _) = profile_energy::params(&args::EnergyOpts {
                params: project::energy_params(&c.file, c.params.clone())?,
                cmos_ops: None,
                cmos_rv32: None,
            })?;
            let (file, lift, b) = (&c.file, c.lift.as_deref(), c.budgets.as_deref());
            cost::command(file, lift, c.json, b, &params)
        }
    }
}

mod doc_const_fn;
mod doc_const_render;
mod doc_constants;
