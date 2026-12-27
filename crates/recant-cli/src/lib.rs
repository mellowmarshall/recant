#![doc = include_str!("../README.md")]

/// `eprintln!` that cannot panic: a closed or full stderr loses the line.
macro_rules! warn {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}

#[doc = "Deterministic agent onboarding documentation generator and sync checker."]
pub mod agent_docs;
mod agent_docs_ref;
pub mod analyze;
mod analyze_accum;
pub mod analyze_deny;
pub mod analyze_json;
pub(crate) mod analyze_lifted;
pub mod analyze_sites;
pub mod apps_auv;
pub mod apps_auv_ekf;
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
pub mod args_analyze;
pub mod args_check;
pub mod args_cost;
#[doc = "Arguments for one-shot `recant fix`."]
pub mod args_fix;
mod args_flag_docs;
pub mod args_flags;
pub mod args_harness;
pub mod args_help;
#[doc = "Arguments for the thermodynamic linter."]
pub mod args_lint;
mod args_netlist;
pub mod args_onnx;
pub(crate) mod args_path;
pub mod args_profile;
mod args_run;
pub mod args_test;
pub mod bench;
pub mod bindgen;
pub mod build_cmd;
pub mod build_stats;
pub mod certify;
mod cgen_cmd;
mod check_batch;
mod check_explain;
pub mod check_gate;
pub mod check_prove;
mod check_snapshot;
pub mod completions;
pub mod core_lockstep;
pub mod cost;
mod cost_multiarch;
pub mod cost_render;
mod cpu_time;
#[doc = "Interactive and scripted reversible trace debugging."]
pub mod debug;
pub mod diff;
pub mod diff_eta;
pub mod diff_eta_md;
pub mod diff_eta_price;
pub mod diff_eta_report;
pub mod diff_eta_run;
pub mod doc;
mod doc_cache;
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
mod energy_cache;
pub mod energy_lock;
pub mod energy_notes;
pub mod energy_programs;
pub mod exit;
mod fix_cmd;
#[doc = "Unified source formatter."]
pub mod fmt_cmd;
pub mod fuzz;
pub mod harness;
mod harness_json;
pub mod harness_vectors;
mod inc_store;
mod inc_store_check;
mod inc_store_hash;
mod inc_store_json;
mod inc_store_lint;
mod inc_store_test;
pub mod init;
pub mod init_templates;
mod lint;
pub mod man;
mod man_pages;
pub mod mir_export;
mod mir_stats;
mod named_enum;
mod named_runs;
mod named_store;
mod named_store_render;
mod native_cache;
mod native_run;
mod netlist_arch;
pub mod netlist_cmd;
pub mod onnx;
mod onnx_fields;
pub mod onnx_json;
mod onnx_record;
pub mod onnx_verify;
pub mod opt_park;
pub mod opt_pebble;
pub mod opt_sched;
pub mod profile;
pub mod profile_cmos;
mod profile_core;
mod profile_core_json;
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
mod scorecard_entry_fir;
mod scorecard_entry_iir;
mod scorecard_entry_md;
mod scorecard_entry_pid;
mod scorecard_entry_poly;
mod scorecard_entry_wavelet;
mod scorecard_entry_xcorr;
pub mod scorecard_md;
pub mod scorecard_opt;
mod scorecard_opt_md;
mod scorecard_spec;
pub mod scorecard_types;
pub mod source_budget;
mod source_entry;
mod spatial;
pub mod stages;
mod target_arch;
mod targets_cmd;
pub mod test_runner;
mod test_runner_json;
mod zero_burn;
mod zero_burn_gate;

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
        Cmd::Spatial(c) => spatial::command(c),
        Cmd::Repl(c) => repl::command(&c),
        Cmd::Doctor(c) => args::doctor::command(c),
        Cmd::Bindgen(c) => bindgen::command(&c),
        Cmd::Check(c) => check_gate::command(&c),
        Cmd::Lint(c) => lint::command(&c),
        Cmd::Fix(c) => fix_cmd::command(&c),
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
        Cmd::Targets { json } => targets_cmd::command(json),
        Cmd::Mir(a) => mir_export::command(&a),
        Cmd::Build(a) => build_cmd::command(&a),
        Cmd::Run {
            file,
            stdin,
            stdin_filepath,
            opts,
            input,
            opt,
            trace,
            json,
            sets,
            named,
            check,
            zero_burn,
        } => {
            let name = if stdin {
                stdin_filepath.as_deref().unwrap_or("-")
            } else {
                &file
            };
            let src = if stdin {
                check_gate::read_stdin()?
            } else {
                stages::read(&file)?
            };
            let need_layout = named || !sets.is_empty();
            let compiled = stages::compile_native_with_manifest(
                name,
                std::path::Path::new(name),
                &src,
                opt.lowering(),
                need_layout,
                None,
            )?;
            let parts = (src.as_str(), &compiled.contracted);
            let pebble = opt_pebble::Pebble::new(opt, name, None, parts, &compiled.module);
            let park = opt_park::Park::new(opt, name, parts, &compiled.module);
            let (module, step_out) =
                opt_pebble::stepped(pebble.as_ref(), park.as_ref(), opt.sched, compiled.module)?;
            let m = &module;
            if zero_burn {
                zero_burn_gate::refuse(name, m)?;
            }
            let opts = named_store::resolve_prepared(
                name,
                &src,
                m,
                &sets,
                &opts,
                &compiled.arrays,
                compiled.layout.as_ref(),
                &|p| compiled.imports.read(p),
            )?;
            let layout = named
                .then(|| match compiled.layout {
                    Some(Ok(layout)) => Ok(layout),
                    Some(Err(ds)) => {
                        stages::report(name, &ds, &src);
                        Err(Exit::Diagnostics)
                    }
                    None => Err(stages::fail(
                        Exit::Internal,
                        "missing host layout for --named",
                    )),
                })
                .transpose()?;
            if !opts.backward {
                if let Some(p) = pebble.as_ref().filter(|_| step_out.burned) {
                    p.admits(&m.vars, &stages::start(m, &opts)?)?;
                } else if let Some(pk) = park.as_ref().filter(|_| step_out.zero_parked) {
                    pk.admits(&m.vars, &stages::start(m, &opts)?)?;
                }
            }
            let pebbled = opt.pebble;
            let parked = opt.park;
            let scheduled = opt.sched;
            if check.round_trip || check.both {
                let flags = run_trace::Flags {
                    trace,
                    json,
                    pebbled,
                    parked,
                    scheduled,
                };
                run_check::command(m, &opts, &input, opt.on(), layout.as_ref(), (check, flags))
            } else if trace.is_some() || json {
                let map = (!opt.any()).then_some(&compiled.map);
                let flags = run_trace::Flags {
                    trace,
                    json,
                    pebbled,
                    parked,
                    scheduled,
                };
                run_trace::command(&src, (m, map), &opts, &input, layout.as_ref(), flags)
            } else {
                match layout.as_ref() {
                    Some(layout) => named_store_render::run(layout, m, &opts, &input),
                    None => stages::run(m, &opts, &input),
                }
            }
        }
        Cmd::Profile(a) if a.core.is_some() => {
            let name = a.path().to_owned();
            let manifest = project::configuration(&name)?;
            let params = project::defaults(manifest.as_ref(), a.core.and_then(|c| c.params), |m| {
                m.energy.params.as_ref()
            })
            .map_err(|e| stages::fail(Exit::Usage, e))?;
            let set = profile_core::prices(params.as_deref())?;
            let src = if a.stdin {
                check_gate::read_stdin()?
            } else {
                stages::read(&a.file)?
            };
            profile_core::command(
                (&name, &src),
                a.lift.as_deref(),
                Some(manifest),
                &a.opts,
                (&a.input, &a.sets),
                ((a.opt, params.as_deref()), a.json, a.zero_burn),
                set,
            )
        }
        Cmd::Profile(mut a) => {
            let name = a.path().to_owned();
            let manifest = match a.energy.as_ref() {
                Some(e) if e.params.is_none() => Some(project::configuration(&name)?),
                _ if a.stdin => Some(project::configuration(&name)?),
                _ => None,
            };
            let parsed_energy = match a.energy.as_mut() {
                Some(e) => {
                    e.params = project::defaults(
                        manifest.as_ref().and_then(Option::as_ref),
                        e.params.take(),
                        |m| m.energy.params.as_ref(),
                    )
                    .map_err(|e| stages::fail(Exit::Usage, e))?;
                    Some(profile_energy::params(e)?)
                }
                None => None,
            };
            let src = if a.stdin {
                check_gate::read_stdin()?
            } else {
                stages::read(&a.file)?
            };
            let (energy, prelifted) = match a.energy {
                Some(e) => {
                    let (e, lifted) =
                        profile_cmos::resolve_src(&name, &src, a.lift.as_deref(), &a.opts, e)?;
                    (Some(e), lifted)
                }
                None => (None, None),
            };
            profile::command_prepared(
                (&name, &src),
                a.lift.as_deref(),
                prelifted.as_ref(),
                manifest,
                &a.opts,
                (&a.input, &a.sets),
                (a.opt, a.json, a.zero_burn),
                energy.as_ref().zip(parsed_energy.as_ref()),
            )
        }
        Cmd::Analyze(mut a) => {
            let name = a.path().to_owned();
            let manifest = project::configuration(&name)?;
            a.energy.params = project::defaults(manifest.as_ref(), a.energy.params.take(), |m| {
                m.energy.params.as_ref()
            })
            .map_err(|e| stages::fail(Exit::Usage, e))?;
            let parsed_energy = profile_energy::params(&a.energy)?;
            let src = if a.stdin {
                check_gate::read_stdin()?
            } else {
                stages::read(&a.file)?
            };
            let (energy, prelifted) =
                profile_cmos::resolve_src(&name, &src, a.lift.as_deref(), &a.opts, a.energy)?;
            analyze::command_prepared(
                (&name, &src),
                a.lift.as_deref(),
                prelifted.as_ref(),
                Some(manifest),
                a.opt,
                (&a.opts, &a.input, &a.sets),
                a.json,
                (&energy, &parsed_energy),
                (a.deny, a.zero_burn),
            )
        }
        Cmd::Netlist(c) => netlist_cmd::command(&c),
        Cmd::Onnx(c) => onnx::command(&c),
        Cmd::Harness(c) => harness::command(&c),
        Cmd::Test(c) => test_runner::command(&c),
        Cmd::Doc(c) => doc::command(&c),
        Cmd::Completions(c) => completions::command(&c),
        Cmd::Man(c) => man::command(&c),
        Cmd::Cost(c) => {
            let manifest = if c.params.is_none() || c.stdin {
                Some(project::configuration(c.path())?)
            } else {
                None
            };
            let params_path = project::defaults(
                manifest.as_ref().and_then(Option::as_ref),
                c.params.clone(),
                |m| m.energy.params.as_ref(),
            )
            .map_err(|e| stages::fail(Exit::Usage, e))?;
            let (params, _) = profile_energy::params(&args::EnergyOpts {
                params: params_path,
                cmos_ops: None,
                cmos_rv32: None,
            })?;
            cost::command_with_manifest(&c, &params, manifest)
        }
    }
}

mod doc_const_fn;
mod doc_const_render;
mod doc_constants;
mod doc_input;
