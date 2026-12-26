#![doc = "Incremental `.recant/store` caching, `--affected`, and `--trace-phases` integration for `recant test`."]

use crate::args_test::{Engines, TestCmd, TestFormat};
use crate::inc_store::{Store, charge_meter, emit_trace, write_stderr_raw};
use crate::inc_store_hash::{
    canonical_dir, canonical_opt_file, canonical_regular, collect_verified_deps, content_digest,
    entry_index_key, opt_path_hex, path_hex, render_digest, stdlib_key, store_root, z3_key,
};
use crate::inc_store_json::{PassRecord, PhaseTrace, TestFileRecord};
use crate::sarif::{self, SarifResult};
use crate::test_runner::FileResult;
use crate::test_runner_json;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::Manifest;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Debug)]
pub(crate) struct CachedTestOutput {
    pub(crate) passed: bool,
    pub(crate) human: String,
    pub(crate) json: String,
    pub(crate) sarif_results: Vec<SarifResult>,
}

pub(crate) struct TestSlot {
    store: Store,
    entry_canon: PathBuf,
    context_dir: PathBuf,
    stdlib: String,
    idx_key: String,
    mode: String,
    display: String,
    is_sarif: bool,
    sarif_cwd: Option<String>,
    extra_paths: Vec<PathBuf>,
    has_budgets: bool,
}

pub(crate) enum LookupOutcome {
    AffectedSkip { library: bool },
    Hit(TestFileRecord),
    Miss,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    c: &TestCmd,
    display: &str,
    parse_path: &Path,
    src: &str,
    is_stdin: bool,
    has_stdin_overlay: bool,
    budgets_path: Option<&str>,
    params_path: Option<&str>,
    located_id: Option<&str>,
) -> Option<TestSlot> {
    if c.no_cache || is_stdin || has_stdin_overlay {
        return None;
    }
    let entry_canon = canonical_regular(parse_path)?;
    let raw_ctx = parse_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let context_dir = canonical_dir(raw_ctx)?;
    let budgets_canon = canonical_opt_file(budgets_path)?;
    let params_canon = canonical_opt_file(params_path)?;
    let root = store_root(&context_dir)?;
    let stdlib = stdlib_key(parse_path);
    let eff_prove = c.prove && !c.fast;
    let z3 = if eff_prove { z3_key() } else { String::new() };
    let cc = if c.engine == Engines::Native {
        crate::native_cache::compiler_fingerprint()?
    } else {
        String::new()
    };
    let b_hex = opt_path_hex(budgets_canon.as_deref());
    let p_hex = opt_path_hex(params_canon.as_deref());
    let ctx_hex = path_hex(&context_dir);
    let scope = format!("test|b={b_hex}|p={p_hex}|ctx={ctx_hex}");
    let mode = format!(
        "eng={}|opt={}|prove={}|fast={}|zb={}|cli_b={}|z3={z3}|cc={cc}|b={b_hex}|p={p_hex}|id={located_id:?}|ctx={ctx_hex}",
        c.engine.name(),
        c.opt,
        c.prove,
        c.fast,
        c.zero_burn,
        c.budgets.is_some(),
    );
    let idx_key = entry_index_key(&entry_canon, src.as_bytes(), &stdlib, &scope)?;
    let is_sarif = c.format == TestFormat::Sarif;
    let sarif_cwd = if is_sarif {
        std::env::current_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
    } else {
        None
    };
    let mut extra_paths = Vec::new();
    if let Some(b) = budgets_path {
        extra_paths.push(PathBuf::from(b));
    }
    if let Some(p) = params_path {
        extra_paths.push(PathBuf::from(p));
    }
    Some(TestSlot {
        store: Store::new(root),
        entry_canon,
        context_dir,
        stdlib,
        idx_key,
        mode,
        display: display.to_owned(),
        is_sarif,
        sarif_cwd,
        extra_paths,
        has_budgets: budgets_path.is_some(),
    })
}

pub(crate) fn lookup(c: &TestCmd, slot: &TestSlot, src: &str) -> LookupOutcome {
    let Some(deps) = slot.store.read_deps(&slot.idx_key) else {
        return LookupOutcome::Miss;
    };
    let Some(cd) = content_digest(
        "test",
        &slot.mode,
        &slot.stdlib,
        &slot.entry_canon,
        src.as_bytes(),
        &deps,
    ) else {
        return LookupOutcome::Miss;
    };
    if c.affected {
        return match slot.store.read_pass(&cd) {
            Some(pass) => LookupOutcome::AffectedSkip {
                library: pass.library,
            },
            None => LookupOutcome::Miss,
        };
    }
    let fmt = if slot.is_sarif {
        "test-sarif"
    } else {
        "test-std"
    };
    let rd = render_digest(&cd, fmt, &slot.display, false, slot.sarif_cwd.as_deref());
    match slot.store.read_test(&rd) {
        Some(rec) => {
            charge_meter(&rec.meter_work);
            write_stderr_raw(&rec.stderr);
            LookupOutcome::Hit(rec)
        }
        None => LookupOutcome::Miss,
    }
}

pub(crate) fn apply_hit(file: &mut FileResult, rec: TestFileRecord) {
    file.library = rec.library;
    file.check_ok = rec.check_ok;
    file.vectors_total = rec.vectors_total;
    file.vectors_passed = rec.vectors_passed;
    file.errors = rec.errors;
    file.cached = Some(CachedTestOutput {
        passed: rec.passed,
        human: rec.human,
        json: rec.json,
        sarif_results: rec.sarif_results,
    });
}

fn collect_sarif(file: &FileResult) -> Vec<SarifResult> {
    let mut results = file.sarif_results.clone();
    if let Some(p) = &file.proofs {
        results.extend(sarif::from_proofs(&file.path, p));
    }
    if let Some(b) = &file.budgets {
        results.extend(sarif::from_notes(
            &file.path,
            file.source.as_deref(),
            &b.refusals,
        ));
    }
    results
}

pub(crate) fn store(
    c: &TestCmd,
    slot: &TestSlot,
    src: &str,
    manifest: Option<&Manifest>,
    imports: &ImportSnapshot,
    file: &FileResult,
    work: &recant_meter::Work,
) {
    if file.native_build_error
        || file.proofs.as_ref().is_some_and(|p| p.error.is_some())
        || file
            .budgets
            .as_ref()
            .is_some_and(|b| b.unmatched || !b.warnings.is_empty())
    {
        return;
    }
    let extra_refs: Vec<&Path> = slot.extra_paths.iter().map(PathBuf::as_path).collect();
    let Some(deps) = collect_verified_deps(
        &slot.context_dir,
        &slot.entry_canon,
        src.as_bytes(),
        manifest,
        imports,
        &extra_refs,
        slot.has_budgets,
    ) else {
        return;
    };
    let Some(cd) = content_digest(
        "test",
        &slot.mode,
        &slot.stdlib,
        &slot.entry_canon,
        src.as_bytes(),
        &deps,
    ) else {
        return;
    };
    let fmt = if slot.is_sarif {
        "test-sarif"
    } else {
        "test-std"
    };
    let rd = render_digest(&cd, fmt, &slot.display, false, slot.sarif_cwd.as_deref());
    let passed = file.passed();
    let sarif_results = if slot.is_sarif {
        collect_sarif(file)
    } else {
        Vec::new()
    };
    slot.store.write_deps(&slot.idx_key, &deps);
    slot.store.write_test(&TestFileRecord {
        digest: rd,
        passed,
        library: file.library,
        check_ok: file.check_ok,
        vectors_total: file.vectors_total,
        vectors_passed: file.vectors_passed,
        errors: file.errors.clone(),
        human: test_runner_json::human(c, file),
        json: test_runner_json::file_json_inner(file, false),
        stderr: file.stderr.clone(),
        sarif_results,
        meter_work: recant_meter::write_work(work),
    });
    if passed {
        slot.store.write_pass(&PassRecord {
            digest: cd,
            library: file.library,
        });
    }
}

pub(crate) fn emit_test_trace(
    target: &str,
    phases: recant_syntax::phases::PhaseTimings,
    mir_us: u64,
    start: Instant,
    cache_hit: bool,
) {
    emit_trace(&PhaseTrace {
        command: "test",
        target: target.to_owned(),
        lex_us: phases.lex_us,
        parse_us: phases.parse_us,
        check_us: phases.check_us,
        mir_us,
        total_us: u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX),
        cache_hit,
    });
}
