#![doc = "Incremental `.recant/store` caching and `--trace-phases` integration for `recant check`."]

use crate::args_check::CheckCmd;
use crate::check_batch::CheckCache;
use crate::check_gate::{self, Diagnosed, Gate};
use crate::check_snapshot::{Input, context_dir};
use crate::exit::Exit;
use crate::inc_store::{Store, charge_meter, emit_trace, write_stderr_raw};
use crate::inc_store_hash::{
    canonical_dir, canonical_opt_file, collect_verified_deps, content_digest, entry_index_key,
    is_regular_file, opt_path_hex, path_hex, render_digest, stdlib_key, store_root, z3_key,
};
use crate::inc_store_json::{CheckBatchRecord, CheckSingleRecord, PhaseTrace};
use crate::sarif::{self, OutputFormat, SarifResult};
use crate::stages;
use recant_ast::diag::Code;
use recant_syntax::laws::strings;
use recant_syntax::render::{human_all, json_all, string};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(crate) struct BatchOutcome {
    pub(crate) ok: bool,
    pub(crate) json_item: String,
    pub(crate) sarif_results: Vec<SarifResult>,
}

struct CheckSlot {
    store: Store,
    ctx_canon: PathBuf,
    stdlib: String,
    mode: String,
    idx_key: String,
    cwd: Option<String>,
}

fn fmt_name(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::Human => "human",
        OutputFormat::Json => "json",
        OutputFormat::Sarif => "sarif",
    }
}

fn sarif_cwd(format: OutputFormat) -> Option<String> {
    if format != OutputFormat::Sarif {
        return None;
    }
    std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

fn exit_from_u8(code: u8) -> Option<Exit> {
    match code {
        0 => Some(Exit::Ok),
        1 => Some(Exit::Diagnostics),
        _ => None,
    }
}

fn prepare_slot(c: &CheckCmd, input: &Input) -> Option<CheckSlot> {
    if c.no_cache || input.stdin || !input.identity_canonical || !is_regular_file(&input.identity) {
        return None;
    }
    let ctx_canon = canonical_dir(context_dir(&input.context))?;
    let budgets_canon = canonical_opt_file(c.budgets.as_deref())?;
    let params_canon = canonical_opt_file(c.params.as_deref())?;
    let root = store_root(&ctx_canon)?;
    let stdlib = stdlib_key(&input.context);
    let eff_prove = c.prove && !c.fast;
    let b_hex = opt_path_hex(budgets_canon.as_deref());
    let p_hex = opt_path_hex(params_canon.as_deref());
    let ctx_hex = path_hex(&ctx_canon);
    let scope = format!(
        "check|lib={}|prove={}|fast={}|b={b_hex}|p={p_hex}|ctx={ctx_hex}",
        c.library, eff_prove, c.fast
    );
    let z3 = if eff_prove { z3_key() } else { String::new() };
    let mode = format!(
        "lib={}|zb={}|fast={}|prove={}|explain={}|z3={z3}|b={b_hex}|p={p_hex}|ctx={ctx_hex}",
        c.library,
        c.zero_burn,
        c.fast,
        c.prove,
        eff_prove && c.explain,
    );
    let idx_key = entry_index_key(&input.identity, input.src.as_bytes(), &stdlib, &scope)?;
    Some(CheckSlot {
        store: Store::new(root),
        ctx_canon,
        stdlib,
        mode,
        idx_key,
        cwd: sarif_cwd(c.format),
    })
}

fn human_stderr(file: &str, ds: &[recant_ast::diag::Diagnostic], src: &str) -> String {
    let mut out = String::new();
    for line in human_all(ds, src).lines() {
        out.push_str(file);
        out.push(':');
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn append_warnings(stderr: &mut String, warnings: &[String]) {
    for w in warnings {
        stderr.push_str(w);
        stderr.push('\n');
    }
}

fn extra_paths(d: &Diagnosed) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(b) = &d.budgets {
        out.push(PathBuf::from(b));
    }
    if let Some(p) = &d.params {
        out.push(PathBuf::from(p));
    }
    out
}

fn has_untracked_import_diag(d: &Diagnosed) -> bool {
    d.ds.iter().any(|diag| diag.code == Code::Import)
        && d.imports.missing_read_errors().is_empty()
        && d.imports.probed_absent().is_empty()
        && d.imports.bad_manifests().is_empty()
        && d.imports.by_key().is_empty()
}

fn elapsed_us(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX)
}

pub(crate) fn run_single(c: &CheckCmd, input: &Input) -> Result<Exit, Exit> {
    let total_start = Instant::now();
    let file = input.display.as_str();
    let src = input.src.as_str();
    let slot = prepare_slot(c, input);

    if let Some(slot) = slot.as_ref()
        && let Some(deps) = slot.store.read_deps(&slot.idx_key)
        && let Some(cd) = content_digest(
            "check",
            &slot.mode,
            &slot.stdlib,
            &input.identity,
            src.as_bytes(),
            &deps,
        )
    {
        let rd = render_digest(&cd, fmt_name(c.format), file, false, slot.cwd.as_deref());
        if let Some(rec) = slot.store.read_check_single(&rd)
            && let Some(exit) = exit_from_u8(rec.exit)
        {
            charge_meter(&rec.meter_work);
            write_stderr_raw(&rec.stderr);
            if !rec.stdout.is_empty() {
                stages::say(&rec.stdout)?;
            }
            if c.trace_phases {
                emit_trace(&PhaseTrace {
                    command: "check",
                    target: file.to_owned(),
                    lex_us: 0,
                    parse_us: 0,
                    check_us: 0,
                    mir_us: 0,
                    total_us: elapsed_us(total_start),
                    cache_hit: true,
                });
            }
            return Ok(exit);
        }
    }

    let ((res, phases), work) = recant_meter::measure(|| {
        if c.trace_phases {
            recant_syntax::phases::measure(|| run_single_uncached(c, input))
        } else {
            (
                run_single_uncached(c, input),
                recant_syntax::phases::PhaseTimings::default(),
            )
        }
    });
    let (exit, stdout, stderr, d, uncacheable) = res?;
    write_stderr_raw(&stderr);
    if !stdout.is_empty() {
        stages::say(&stdout)?;
    }

    if !uncacheable
        && !has_untracked_import_diag(&d)
        && let Some(slot) = slot.as_ref()
    {
        let extras = extra_paths(&d);
        let extra_refs: Vec<&Path> = extras.iter().map(PathBuf::as_path).collect();
        if let Some(deps) = collect_verified_deps(
            &slot.ctx_canon,
            &input.identity,
            src.as_bytes(),
            d.manifest.as_ref(),
            &d.imports,
            &extra_refs,
            d.budgets.is_some() || d.in_source,
        ) && let Some(cd) = content_digest(
            "check",
            &slot.mode,
            &slot.stdlib,
            &input.identity,
            src.as_bytes(),
            &deps,
        ) {
            let rd = render_digest(&cd, fmt_name(c.format), file, false, slot.cwd.as_deref());
            slot.store.write_deps(&slot.idx_key, &deps);
            slot.store.write_check_single(&CheckSingleRecord {
                digest: rd,
                exit: exit as u8,
                stdout,
                stderr,
                meter_work: recant_meter::write_work(&work),
            });
        }
    }

    if c.trace_phases {
        emit_trace(&PhaseTrace {
            command: "check",
            target: file.to_owned(),
            lex_us: phases.lex_us,
            parse_us: phases.parse_us,
            check_us: phases.check_us,
            mir_us: d.mir_us,
            total_us: elapsed_us(total_start),
            cache_hit: false,
        });
    }
    Ok(exit)
}

fn run_single_uncached(
    c: &CheckCmd,
    input: &Input,
) -> Result<(Exit, String, String, Diagnosed, bool), Exit> {
    let file = input.display.as_str();
    let src = input.src.as_str();
    let d = check_gate::diagnose_input(c, input)?;
    let ds = &d.ds;
    if !d.gated(c) {
        let (stdout, stderr) = match c.format {
            OutputFormat::Json => (format!("{}\n", json_all(ds, src)), String::new()),
            OutputFormat::Sarif => (
                sarif::report_check(file, src, ds, None, None),
                String::new(),
            ),
            OutputFormat::Human => (String::new(), human_stderr(file, ds, src)),
        };
        let exit = [Exit::Ok, Exit::Diagnostics][usize::from(!ds.is_empty())];
        return Ok((exit, stdout, stderr, d, false));
    }
    let g = check_gate::gate(c, file, src, &d)?;
    let mut stderr = if c.format == OutputFormat::Human {
        human_stderr(file, ds, src)
    } else {
        String::new()
    };
    append_warnings(&mut stderr, &g.warnings);
    let stdout = match c.format {
        OutputFormat::Json => format!(
            "{{\"ok\":{},\"file\":{},\"laws_checked\":{},\"diagnostics\":{},\"proofs\":{},\"budgets\":{}}}\n",
            g.ok,
            string(file),
            strings(&g.laws),
            json_all(ds, src).replace('\n', ""),
            check_gate::proofs_json(c, &g),
            g.budgets
                .as_ref()
                .map_or("null".to_string(), check_gate::budgets_json),
        ),
        OutputFormat::Sarif => {
            sarif::report_check(file, src, ds, g.proofs.as_ref(), g.budgets.as_ref())
        }
        OutputFormat::Human => check_gate::human(file, &g),
    };
    let uncacheable = g.proofs.as_ref().is_some_and(|p| p.error.is_some())
        || g.budgets.as_ref().is_some_and(|b| b.unmatched);
    let exit = [Exit::Ok, Exit::Diagnostics][usize::from(!g.ok)];
    Ok((exit, stdout, stderr, d, uncacheable))
}

pub(crate) fn run_batch_file(
    c: &CheckCmd,
    input: &Input,
    cache: &mut CheckCache,
) -> Result<BatchOutcome, Exit> {
    let total_start = Instant::now();
    let file = input.display.as_str();
    let src = input.src.as_str();
    let slot = prepare_slot(c, input);

    if let Some(slot) = slot.as_ref()
        && let Some(deps) = slot.store.read_deps(&slot.idx_key)
        && let Some(cd) = content_digest(
            "check",
            &slot.mode,
            &slot.stdlib,
            &input.identity,
            src.as_bytes(),
            &deps,
        )
    {
        let rd = render_digest(&cd, fmt_name(c.format), file, true, slot.cwd.as_deref());
        if let Some(rec) = slot.store.read_check_batch(&rd) {
            charge_meter(&rec.meter_work);
            write_stderr_raw(&rec.stderr);
            if !rec.stdout.is_empty() {
                stages::say(&rec.stdout)?;
            }
            if c.trace_phases {
                emit_trace(&PhaseTrace {
                    command: "check",
                    target: file.to_owned(),
                    lex_us: 0,
                    parse_us: 0,
                    check_us: 0,
                    mir_us: 0,
                    total_us: elapsed_us(total_start),
                    cache_hit: true,
                });
            }
            return Ok(BatchOutcome {
                ok: rec.ok,
                json_item: rec.json_item,
                sarif_results: rec.sarif_results,
            });
        }
    }

    let ((res, phases), work) = recant_meter::measure(|| {
        if c.trace_phases {
            recant_syntax::phases::measure(|| run_batch_uncached(c, input, cache))
        } else {
            (
                run_batch_uncached(c, input, cache),
                recant_syntax::phases::PhaseTimings::default(),
            )
        }
    });
    let (outcome, stdout, stderr, d, uncacheable) = res?;
    write_stderr_raw(&stderr);
    if !stdout.is_empty() {
        stages::say(&stdout)?;
    }

    if !uncacheable
        && !has_untracked_import_diag(&d)
        && let Some(slot) = slot.as_ref()
    {
        let extras = extra_paths(&d);
        let extra_refs: Vec<&Path> = extras.iter().map(PathBuf::as_path).collect();
        if let Some(deps) = collect_verified_deps(
            &slot.ctx_canon,
            &input.identity,
            src.as_bytes(),
            d.manifest.as_ref(),
            &d.imports,
            &extra_refs,
            d.budgets.is_some() || d.in_source,
        ) && let Some(cd) = content_digest(
            "check",
            &slot.mode,
            &slot.stdlib,
            &input.identity,
            src.as_bytes(),
            &deps,
        ) {
            let rd = render_digest(&cd, fmt_name(c.format), file, true, slot.cwd.as_deref());
            slot.store.write_deps(&slot.idx_key, &deps);
            slot.store.write_check_batch(&CheckBatchRecord {
                digest: rd,
                ok: outcome.ok,
                stdout,
                stderr,
                json_item: outcome.json_item.clone(),
                sarif_results: outcome.sarif_results.clone(),
                meter_work: recant_meter::write_work(&work),
            });
        }
    }

    if c.trace_phases {
        emit_trace(&PhaseTrace {
            command: "check",
            target: file.to_owned(),
            lex_us: phases.lex_us,
            parse_us: phases.parse_us,
            check_us: phases.check_us,
            mir_us: d.mir_us,
            total_us: elapsed_us(total_start),
            cache_hit: false,
        });
    }
    Ok(outcome)
}

fn run_batch_uncached(
    c: &CheckCmd,
    input: &Input,
    cache: &mut CheckCache,
) -> Result<(BatchOutcome, String, String, Diagnosed, bool), Exit> {
    let file = input.display.as_str();
    let src = input.src.as_str();
    let d = check_gate::diagnose_input_cached(c, input, cache)?;
    let g = check_gate::gate(c, file, src, &d)?;
    let mut stderr = if c.format == OutputFormat::Human {
        human_stderr(file, &d.ds, src)
    } else {
        String::new()
    };
    append_warnings(&mut stderr, &g.warnings);
    let stdout = match c.format {
        OutputFormat::Human if d.gated(c) => check_gate::human(file, &g),
        _ => String::new(),
    };
    let json_item = match c.format {
        OutputFormat::Json => file_json(c, file, src, &d, &g),
        _ => String::new(),
    };
    let sarif_results = match c.format {
        OutputFormat::Sarif => {
            sarif::check_results(file, src, &d.ds, g.proofs.as_ref(), g.budgets.as_ref())
        }
        _ => Vec::new(),
    };
    let uncacheable = g.proofs.as_ref().is_some_and(|p| p.error.is_some())
        || g.budgets.as_ref().is_some_and(|b| b.unmatched);
    Ok((
        BatchOutcome {
            ok: g.ok,
            json_item,
            sarif_results,
        },
        stdout,
        stderr,
        d,
        uncacheable,
    ))
}

fn file_json(c: &CheckCmd, file: &str, src: &str, d: &Diagnosed, g: &Gate) -> String {
    format!(
        "{{\"file\":{},\"ok\":{},\"library\":{},\"laws_checked\":{},\"diagnostics\":{},\"proofs\":{},\"budgets\":{}}}",
        string(file),
        g.ok,
        d.library,
        strings(&g.laws),
        json_all(&d.ds, src).replace('\n', ""),
        check_gate::proofs_json(c, g),
        g.budgets
            .as_ref()
            .map_or("null".to_string(), check_gate::budgets_json),
    )
}
