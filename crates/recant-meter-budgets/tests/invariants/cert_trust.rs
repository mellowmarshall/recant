//! Certificate replay/recording trust check (#556, #902): ensures no crate's
//! production `src/` creates a replayed or recording solver handle (only test
//! support and `recant-certs-lock` may do so). Lives in `recant-meter-budgets`'s
//! workspace-invariant suite alongside `tiers` and `budgets` so scoped CI runs
//! execute it on every crate change (`scripts/ship/par-test.py`).

use crate::tiers::root;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) struct CrateSource {
    pub(crate) path: PathBuf,
    pub(crate) rel: String,
    pub(crate) text: String,
}

struct CachedSources {
    files: Vec<CrateSource>,
    by_canon: BTreeMap<PathBuf, usize>,
}

static WORKSPACE_SOURCES: recant_meter::Once<CachedSources> = recant_meter::Once::new();

fn walk_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{dir:?}: {e}"))
        .map(|e| e.expect("a directory entry").path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk_rs(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn cached_sources() -> &'static CachedSources {
    WORKSPACE_SOURCES.get_or_init(|| {
        let crates = root().join("crates");
        let mut paths = Vec::new();
        walk_rs(&crates, &mut paths);
        let mut files = Vec::with_capacity(paths.len());
        let mut by_canon = BTreeMap::new();
        for path in paths {
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            let rel = path
                .strip_prefix(&crates)
                .unwrap_or(&path)
                .display()
                .to_string();
            let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            by_canon.insert(canon, files.len());
            files.push(CrateSource { path, rel, text });
        }
        CachedSources { files, by_canon }
    })
}

pub(crate) fn crate_sources() -> &'static [CrateSource] {
    &cached_sources().files
}

pub(crate) fn read_cached_source(canon: &Path) -> Option<&'static str> {
    let cache = cached_sources();
    cache
        .by_canon
        .get(canon)
        .map(|&idx| cache.files[idx].text.as_str())
}

/// Trust (#556): only `recant-smt`'s own solver module and the lock tool
/// may name the replay or recording constructors or the record run's
/// variable in any crate's `src`: the product never takes an answer from
/// the lock. Test support (`tests/`) makes them.
#[test]
fn only_test_support_and_the_lock_tool_make_a_replay_or_recording_handle() {
    let allowed = [
        "crates/recant-smt/src/solver.rs",
        "crates/recant-smt/src/bin/recant-certs-lock.rs",
    ];
    let names = [
        "Z3::replay",
        "replay_recording",
        ".recording(",
        "Recorder::new",
        "RECANT_CERT_LOCK",
    ];
    let mut found = Vec::new();
    let mut files = 0;
    for src in crate_sources() {
        let rel = format!("crates/{}", src.rel);
        if rel.contains("/tests") || rel.contains("/target/") || !rel.contains("/src/") {
            continue;
        }
        files += 1;
        for (n, l) in src.text.lines().enumerate() {
            let code = l.trim_start();
            if !code.starts_with("//")
                && names.iter().any(|x| code.contains(x))
                && !allowed.contains(&rel.as_str())
            {
                found.push(format!("{rel}:{}: {code}", n + 1));
            }
        }
    }
    assert!(files > 100, "the crates' sources: {files}");
    assert!(
        found.is_empty(),
        "a replay or recording handle outside test support and the lock tool: {found:#?}"
    );
}

/// Scoped CI (`scripts/ship/par-test.py`) must always build and run the
/// workspace-wide invariant target (`recant-meter-budgets::invariants`) even
/// when the package filter omits `recant-meter-budgets`.
#[test]
fn scoped_ci_runs_workspace_invariant_filters() {
    let script = std::fs::read_to_string(root().join("scripts/ship/par-test.py"))
        .expect("scripts/ship/par-test.py");
    assert!(
        script.contains("INVARIANT_PKG = \"recant-meter-budgets\""),
        "scripts/ship/par-test.py must declare INVARIANT_PKG = \"recant-meter-budgets\""
    );
    assert!(
        script.contains("INVARIANT_TARGET = \"invariants\""),
        "scripts/ship/par-test.py must declare INVARIANT_TARGET = \"invariants\""
    );
    let inv_main = std::fs::read_to_string(
        root().join("crates/recant-meter-budgets/tests/invariants/main.rs"),
    )
    .expect("crates/recant-meter-budgets/tests/invariants/main.rs");
    for module in [
        "mod tiers;",
        "mod budgets;",
        "mod cert_trust;",
        "mod fleet_reads;",
        "mod ship_select;",
        "mod tier_opt_in;",
        "mod tier_targets;",
    ] {
        assert!(
            inv_main.contains(module),
            "invariants/main.rs must include {module}"
        );
    }
}
