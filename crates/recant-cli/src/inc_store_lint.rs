#![doc = "Incremental `.recant/store` caching for read-only `recant lint`."]

use crate::args_lint::LintCmd;
use crate::inc_store::{Store, charge_meter, write_stderr_raw};
use crate::inc_store_hash::{
    canonical_dir, canonical_opt_file, canonical_regular, collect_verified_deps, content_digest,
    entry_index_key, opt_path_hex, path_hex, render_digest, stdlib_key, store_root,
};
use crate::inc_store_json::{CachedLintItem, LintFileRecord};
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::Manifest;
use std::path::{Path, PathBuf};

pub(crate) struct LintSlot {
    store: Store,
    entry_canon: PathBuf,
    context_dir: PathBuf,
    stdlib: String,
    idx_key: String,
    mode: String,
    filename: String,
    params_path: Option<PathBuf>,
}

fn mode_key(c: &LintCmd, params_canon: Option<&Path>, ctx_canon: &Path) -> String {
    let mut codes: Vec<&'static str> = c.rules.iter().map(|r| r.fields().0).collect();
    codes.sort_unstable();
    format!(
        "rules={}|params={}|ctx={}",
        codes.join(","),
        opt_path_hex(params_canon),
        path_hex(ctx_canon)
    )
}

pub(crate) fn prepare(
    c: &LintCmd,
    path: &Path,
    filename: &str,
    src: &str,
    stdin: bool,
) -> Option<LintSlot> {
    if c.no_cache || c.fix || c.diff || stdin {
        return None;
    }
    let entry_canon = canonical_regular(path)?;
    let raw_ctx = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let context_dir = canonical_dir(raw_ctx)?;
    let params_canon = canonical_opt_file(c.params.as_deref())?;
    let root = store_root(&context_dir)?;
    let stdlib = stdlib_key(path);
    let scope = format!(
        "lint|params={}|ctx={}",
        opt_path_hex(params_canon.as_deref()),
        path_hex(&context_dir)
    );
    let idx_key = entry_index_key(&entry_canon, src.as_bytes(), &stdlib, &scope)?;
    let mode = mode_key(c, params_canon.as_deref(), &context_dir);
    Some(LintSlot {
        store: Store::new(root),
        entry_canon,
        context_dir,
        stdlib,
        idx_key,
        mode,
        filename: filename.to_owned(),
        params_path: c.params.as_deref().map(PathBuf::from),
    })
}

pub(crate) fn lookup(slot: &LintSlot, src: &str) -> Option<LintFileRecord> {
    let deps = slot.store.read_deps(&slot.idx_key)?;
    let cd = content_digest(
        "lint",
        &slot.mode,
        &slot.stdlib,
        &slot.entry_canon,
        src.as_bytes(),
        &deps,
    )?;
    let rd = render_digest(&cd, "lint-items", &slot.filename, false, None);
    let rec = slot.store.read_lint(&rd)?;
    charge_meter(&rec.meter_work);
    write_stderr_raw(&rec.stderr);
    Some(rec)
}

pub(crate) struct LintOutcome {
    pub(crate) ok: bool,
    pub(crate) stderr: String,
    pub(crate) items: Vec<CachedLintItem>,
}

pub(crate) fn store(
    slot: &LintSlot,
    src: &str,
    manifest: Option<&Manifest>,
    imports: &ImportSnapshot,
    outcome: LintOutcome,
    work: &recant_meter::Work,
) {
    let extra_refs: Vec<&Path> = slot.params_path.iter().map(PathBuf::as_path).collect();
    let Some(deps) = collect_verified_deps(
        &slot.context_dir,
        &slot.entry_canon,
        src.as_bytes(),
        manifest,
        imports,
        &extra_refs,
        false,
    ) else {
        return;
    };
    let Some(cd) = content_digest(
        "lint",
        &slot.mode,
        &slot.stdlib,
        &slot.entry_canon,
        src.as_bytes(),
        &deps,
    ) else {
        return;
    };
    let rd = render_digest(&cd, "lint-items", &slot.filename, false, None);
    slot.store.write_deps(&slot.idx_key, &deps);
    slot.store.write_lint(&LintFileRecord {
        digest: rd,
        ok: outcome.ok,
        stderr: outcome.stderr,
        items: outcome.items,
        meter_work: recant_meter::write_work(work),
    });
}
