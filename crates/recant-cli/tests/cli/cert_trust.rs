//! Certificate replay/recording trust check (#556, #902): ensures no crate's
//! production `src/` creates a replayed or recording solver handle (only test
//! support and `recant-certs-lock` may do so). Lives in `recant-cli`'s
//! workspace-invariant suite alongside `tiers` and `budgets` so scoped CI runs
//! execute it on every crate change (`scripts/ship/par-test.py`).

use crate::tiers::root;

/// Trust (#556): only `recant-smt`'s own solver module and the lock tool
/// may name the replay or recording constructors or the record run's
/// variable in any crate's `src`: the product never takes an answer from
/// the lock. Test support (`tests/`) makes them.
#[test]
fn only_test_support_and_the_lock_tool_make_a_replay_or_recording_handle() {
    let root = root();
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
    let mut stack = vec![root.join("crates")];
    let mut files = 0;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("a directory").flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(&root)
                .expect("under the root")
                .to_string_lossy()
                .into_owned();
            if p.is_dir() && !rel.contains("/tests") && !rel.ends_with("/target") {
                stack.push(p);
            } else if rel.contains("/src/") && rel.ends_with(".rs") {
                files += 1;
                let text = std::fs::read_to_string(&p).expect("a source");
                for (n, l) in text.lines().enumerate() {
                    let code = l.trim_start();
                    if !code.starts_with("//")
                        && names.iter().any(|x| code.contains(x))
                        && !allowed.contains(&rel.as_str())
                    {
                        found.push(format!("{rel}:{}: {code}", n + 1));
                    }
                }
            }
        }
    }
    assert!(files > 100, "the crates' sources: {files}");
    assert!(
        found.is_empty(),
        "a replay or recording handle outside test support and the lock tool: {found:#?}"
    );
}

/// Scoped CI (`scripts/ship/par-test.py`) must always run all workspace-wide
/// invariant modules in `CLI_INVARIANT_FILTERS` even when the package filter
/// omits `recant-cli`.
#[test]
fn scoped_ci_runs_workspace_invariant_filters() {
    let script = std::fs::read_to_string(root().join("scripts/ship/par-test.py"))
        .expect("scripts/ship/par-test.py");
    let (_, after) = script
        .split_once("CLI_INVARIANT_FILTERS")
        .expect("CLI_INVARIANT_FILTERS declaration in scripts/ship/par-test.py");
    let (_, after_eq) = after
        .split_once('(')
        .expect("CLI_INVARIANT_FILTERS tuple start");
    let (tuple_body, _) = after_eq
        .split_once(')')
        .expect("CLI_INVARIANT_FILTERS tuple end");
    for filter in [
        "\"tiers::\"",
        "\"budgets::\"",
        "\"cert_trust::\"",
        "\"fleet_reads::\"",
        "\"ship_select::\"",
    ] {
        assert!(
            tuple_body.contains(filter),
            "CLI_INVARIANT_FILTERS in scripts/ship/par-test.py must include {filter}"
        );
    }
}
