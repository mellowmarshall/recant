//! The workspace's test tiers (scripts/ship/tiers.md): every `#[ignore]`
//! test of every crate is a Tier 2 test (`tier2`), a Tier 3 solver test
//! (`needs Z3`, run by `scripts/ship/tier3-solver.sh`), or in the declared
//! opt-in set [`OPT_IN`]; no ignored test is left with no trigger. Read from
//! the sources and from the ship steps themselves, so no tier set is written
//! down twice. Also checks all three hang guards (`timeout` of Tier 1, Tier 2,
//! and Tier 3) and verifies exact bijection between Tier 3 tests and
//! `scripts/ship/tier3-solver.sh`.

use std::path::{Path, PathBuf};

/// The ignore reasons of the opt-in tests, by the start of the reason:
/// the tests that no ship step runs, each with why.
const OPT_IN: &[(&str, &str)] = &[
    (
        "audit:",
        "the audit run of the certificate cache (#160) and undecided/whole-compile audits: run by hand",
    ),
    (
        "needs Bend 2",
        "an external tool (bun), not a declared CI tool",
    ),
    (
        "needs the ASAP7 SPICE tools",
        "an external tool, not a declared CI tool",
    ),
    (
        "needs Icarus Verilog",
        "an external tool (Baseline A's, scripts/baseline/setup.sh), not a declared CI tool",
    ),
    (
        "needs the RV32IM Rust target",
        "a rustup target (Baseline A's, scripts/baseline/setup.sh) that CI hosts do not install",
    ),
    (
        "needs the layout tools",
        "an external tool (KLayout, scripts/layout/setup.sh), not a declared CI tool",
    ),
    (
        "needs the Baseline A tools",
        "an external flow of several hours",
    ),
    (
        "needs rustc's llvm-tools",
        "a rustup component (rustc's own `llvm-as`, #509) that CI hosts do not install",
    ),
    (
        "needs clang",
        "an external tool (clang with riscv32 target, #834), not a declared CI tool",
    ),
    (
        "one million X25519 calls",
        "more than 5 minutes alone, past every tier",
    ),
];

/// The Tier 2 step's `timeout`: a hang guard, far past any host's run of
/// the tier (#170), never the tier's bound.
const HANG_GUARD_SECS: u32 = 900;

/// The Tier 1 step's `timeout` by host core count: a hang guard of
/// `450 * 16 / cores`, at least 450 s and at most 900 s, since the shard plan
/// shrinks with the host and a near-whole-workspace selection passes 300 s
/// even at 16 or more cores (#2016, #2284); never the tier's bound.
const TIER1_HANG_GUARDS: &[(u32, u32)] = &[
    (1, 900),
    (2, 900),
    (4, 900),
    (6, 900),
    (8, 900),
    (10, 720),
    (12, 600),
    (16, 450),
    (24, 450),
    (64, 450),
];

/// The Tier 3 solver step's `timeout`: a hang guard at §15's 1,500 s Tier 3
/// ceiling (#678; ~5 min warm on the persistent host certificate cache since
/// #697), never the tier's bound (which is Z3's deterministic `rlimit`).
const TIER3_HANG_GUARD_SECS: u32 = 1500;

const KILL_AFTER_SECS: &str = "30";

/// The ignore reason of every Tier 2 test.
const TIER2: &str = "tier2";

/// The ignore-reason prefix of every Tier 3 solver test (#557).
const TIER3_PREFIX: &str = "needs Z3";

/// The workspace root.
pub(crate) fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ship step that runs Tier 2: its name filter and its `timeout` in
/// seconds, from the `--name tier2 ` line of `ci()` in ship-steps.sh.
pub(crate) fn tier2_step() -> (String, u32) {
    let (lines, secs) = named_step_guard("tier2");
    let secs = secs.parse().expect("numeric timeout");
    for line in lines.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let at = words.iter().position(|w| *w == "--ignored");
        assert_eq!(at.and_then(|i| words.get(i + 1)), Some(&"tier2_"));
    }
    ("tier2_".to_string(), secs)
}

fn named_step_guard(step: &str) -> (String, String) {
    let path = root().join("scripts/ship/ship-steps.sh");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let mut lines = Vec::new();
    let mut guards = Vec::new();
    for shard in 0..2 {
        let marker = format!("--name {step}-{shard} ");
        let matches: Vec<&str> = text.lines().filter(|l| l.contains(&marker)).collect();
        assert_eq!(matches.len(), 1, "one {step}-{shard} line in {path:?}");
        let line = matches[0];
        assert!(line.contains(&format!("--ci-suite {step}-{shard} --")));
        assert!(line.contains(&format!("--shard {shard}/2 ")));
        let runner = if step == "tier3" {
            "scripts/ship/tier3-solver.sh"
        } else {
            "scripts/ship/par-test.py"
        };
        assert!(line.contains(runner), "{step}-{shard} must run {runner}");
        let words: Vec<&str> = line.split_whitespace().collect();
        let at = words.iter().position(|w| *w == "timeout").expect("timeout");
        let [_, "-k", KILL_AFTER_SECS, secs, ..] = words[at..] else {
            panic!("{step}-{shard} must run `timeout -k {KILL_AFTER_SECS} <seconds>`: {line}");
        };
        let tools = words[at + 5..]
            .iter()
            .take_while(|w| w.contains('='))
            .filter(|w| w.starts_with("RECANT_TOOLS="))
            .last();
        assert!(
            words[at + 4] == "env" && tools == Some(&"RECANT_TOOLS=\"$tools\""),
            "{step}-{shard} must get the tools directory of the Z3 setup: {line}"
        );
        guards.push(secs.to_string());
        lines.push(line);
    }
    assert_eq!(guards[0], guards[1], "both {step} shard hang guards");
    (lines.join("\n"), guards[0].clone())
}

fn z3_setup_condition(steps: &str) -> &str {
    let mut open = Vec::new();
    let mut found = Vec::new();
    for line in steps.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.first() {
            Some(&"if") if line.ends_with("; then") => open.push(line),
            Some(&"elif" | &"else") => *open.last_mut().expect("an open `if`") = line,
            Some(&"fi") => {
                open.pop().expect("an open `if`");
            }
            _ if words.contains(&"scripts/smt/setup.sh") => {
                let [
                    "timeout",
                    "-k",
                    _,
                    _,
                    "env",
                    "RECANT_TOOLS=\"$tools\"",
                    "bash",
                    "scripts/smt/setup.sh",
                    ..,
                ] = words[..]
                else {
                    panic!("unread Z3 setup command: {line}");
                };
                found.push(*open.last().expect("an `if` around the Z3 setup"));
            }
            _ => {}
        }
    }
    assert_eq!(found.len(), 1, "one Z3 setup command");
    found[0]
}

fn tier1_guard(cores: u32) -> u32 {
    let script = root().join("scripts/ship/ship-steps.sh");
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg("source \"$1\" && tier1_guard \"$2\"")
        .arg("tier1_guard")
        .arg(&script)
        .arg(cores.to_string())
        .output()
        .expect("run bash");
    assert!(out.status.success(), "tier1_guard {cores}: {out:?}");
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .trim()
        .parse()
        .expect("numeric guard")
}

/// A `#[test]` function: where it is, its name, and its ignore reason
/// when it has an `#[ignore]` (`Some(None)` for a bare one).
#[derive(Debug, PartialEq)]
pub(crate) struct Test {
    pub(crate) at: String,
    pub(crate) name: String,
    ignore: Option<Option<String>>,
}

/// Every `.rs` file under `dir`.
pub(crate) fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{dir:?}: {e}"))
        .map(|e| e.expect("a directory entry").path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The function name of a `fn` line (`fn name(`, `pub fn name<`).
fn fn_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("pub ").unwrap_or(line);
    let rest = rest.strip_prefix("fn ")?;
    rest.split(['(', '<']).next()
}

/// The `#[test]` functions of `text` (file `file`).
fn tests_of(file: &str, text: &str) -> Vec<Test> {
    let (mut out, mut attrs) = (Vec::new(), Vec::new());
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with("#[") {
            let known = line == "#[test]" || line.starts_with("#[ignore");
            assert!(
                known || !line.contains("ignore") && !line.contains("test]"),
                "{file}:{}: unread attribute: {line}",
                i + 1
            );
            attrs.push((i + 1, line));
            continue;
        }
        if line.starts_with("//") || line.is_empty() {
            continue;
        }
        let is_test = attrs.iter().any(|(_, a)| *a == "#[test]");
        let ignore: Vec<&(usize, &str)> = attrs
            .iter()
            .filter(|(_, a)| a.starts_with("#[ignore"))
            .collect();
        assert!(
            ignore.is_empty() || is_test,
            "{file}:{}: #[ignore] on no #[test]",
            ignore.first().map_or(0, |a| a.0)
        );
        if is_test {
            let name = fn_name(line)
                .unwrap_or_else(|| panic!("{file}:{}: no fn after #[test]: {line}", i + 1));
            let ignore = ignore.first().map(|(n, a)| match *a {
                "#[ignore]" => None,
                a => Some(
                    a.strip_prefix("#[ignore = \"")
                        .and_then(|r| r.strip_suffix("\"]"))
                        .unwrap_or_else(|| panic!("{file}:{n}: unread ignore: {a}"))
                        .to_string(),
                ),
            });
            out.push(Test {
                at: format!("{file}:{}", i + 1),
                name: name.to_string(),
                ignore,
            });
        }
        attrs.clear();
    }
    out
}

/// Every `#[test]` function of the workspace's crates.
pub(crate) fn tests() -> Vec<Test> {
    let crates = root().join("crates");
    let mut files = Vec::new();
    sources(&crates, &mut files);
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        let file = f.strip_prefix(&crates).unwrap_or(&f).display().to_string();
        out.extend(tests_of(&file, &text));
    }
    out
}

/// The tier of a test: 1, 2, 3 (Z3 solver suite), or 0 for opt-in; `None`
/// when it is ignored but in neither Tier 2, Tier 3, nor opt-in, or matched
/// by the Tier 2 `filter` but not a Tier 2 test (a lost ignore runs it in
/// Tier 1 too). libtest matches the filter anywhere in a test's path, so a
/// test whose name or file has it is matched; a Tier 2 test's name starts
/// with it.
pub(crate) fn tier(t: &Test, filter: &str) -> Option<u8> {
    let file = t.at.rsplit_once(':').map_or(t.at.as_str(), |(f, _)| f);
    let matched = t.name.contains(filter) || file.contains(filter);
    let named = matched && t.name.starts_with(filter);
    if matched != named {
        return None;
    }
    match (&t.ignore, named) {
        (None, false) => Some(1),
        (Some(Some(r)), true) if r == TIER2 => Some(2),
        (Some(Some(r)), false) if r.starts_with(TIER3_PREFIX) => Some(3),
        (Some(Some(r)), false) if OPT_IN.iter().any(|(p, _)| r.starts_with(p)) => Some(0),
        _ => None,
    }
}

/// Parsed `cargo test` invocation in `scripts/ship/tier3-solver.sh`.
#[derive(Debug)]
struct Tier3Cmd {
    pkg: String,
    target: String,
    exact: bool,
    filters: Vec<String>,
    skips: Vec<String>,
}

/// Parses `cargo test` and `run_tier3` lines (joining trailing `\`
/// continuations) from `text`.
fn parse_tier3_cmds(text: &str) -> Vec<Tier3Cmd> {
    let mut logical = Vec::new();
    let mut cur = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(prefix) = line.strip_suffix('\\') {
            cur.push_str(prefix);
            cur.push(' ');
        } else {
            cur.push_str(line);
            logical.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        logical.push(cur);
    }
    let mut out = Vec::new();
    for line in logical {
        let mut words: Vec<&str> = line.split_whitespace().collect();
        if words.last() == Some(&"&") {
            words.pop();
        }
        if let Some(redir) = words.iter().position(|w| {
            w.starts_with('>') || w.starts_with("1>") || w.starts_with("2>") || w.starts_with("&>")
        }) {
            words.truncate(redir);
        }
        let head_len = if words.len() >= 2 && words[0] == "cargo" && words[1] == "test" {
            2
        } else if !words.is_empty() && words[0] == "run_tier3" {
            1
        } else {
            continue;
        };
        let sep = words
            .iter()
            .position(|&w| w == "--")
            .unwrap_or_else(|| panic!("Tier 3 test command missing `--`: {line}"));
        let (cargo_args, libtest_args) = (&words[head_len..sep], &words[sep + 1..]);
        let arg_after = |flag: &str| {
            cargo_args
                .iter()
                .position(|&w| w == flag)
                .and_then(|i| cargo_args.get(i + 1))
                .unwrap_or_else(|| panic!("Tier 3 test command missing `{flag}`: {line}"))
                .to_string()
        };
        assert!(
            libtest_args.contains(&"--ignored"),
            "Tier 3 test command must pass --ignored: {line}"
        );
        let mut exact = false;
        let mut filters = Vec::new();
        let mut skips = Vec::new();
        let mut i = 0;
        while i < libtest_args.len() {
            match libtest_args[i] {
                "--ignored" => i += 1,
                "--exact" => {
                    exact = true;
                    i += 1;
                }
                "--skip" => {
                    skips.push(
                        libtest_args
                            .get(i + 1)
                            .unwrap_or_else(|| panic!("dangling --skip in {line}"))
                            .to_string(),
                    );
                    i += 2;
                }
                "--test-threads" => i += 2,
                w if w.starts_with("--test-threads=") => i += 1,
                w if w.starts_with('-') => panic!("unread Tier 3 libtest flag `{w}` in {line}"),
                w => {
                    filters.push(w.to_string());
                    i += 1;
                }
            }
        }
        out.push(Tier3Cmd {
            pkg: arg_after("-p"),
            target: arg_after("--test"),
            exact,
            filters,
            skips,
        });
    }
    out
}

/// Maps a test's file location (`<pkg>/tests/<target>.rs` or
/// `<pkg>/tests/<target>/<mod>.rs`) to `(pkg, target, libtest_path)`.
fn integration_key(t: &Test) -> Option<(String, String, String)> {
    let file = t.at.rsplit_once(':').map_or(t.at.as_str(), |(f, _)| f);
    let (pkg, rest) = file.split_once("/tests/")?;
    let stem = rest.strip_suffix(".rs")?;
    let (target, path) = match stem.split_once('/') {
        Some((tgt, "main")) => (tgt, t.name.clone()),
        Some((tgt, sub)) => {
            let sub = sub.strip_suffix("/mod").unwrap_or(sub);
            (tgt, format!("{}::{}", sub.replace('/', "::"), t.name))
        }
        None => (stem, t.name.clone()),
    };
    Some((pkg.to_string(), target.to_string(), path))
}

fn cmd_matches(cmd: &Tier3Cmd, pkg: &str, target: &str, path: &str) -> bool {
    if cmd.pkg != pkg || cmd.target != target {
        return false;
    }
    let included = if cmd.filters.is_empty() {
        true
    } else if cmd.exact {
        cmd.filters.iter().any(|f| f == path)
    } else {
        cmd.filters.iter().any(|f| path.contains(f.as_str()))
    };
    let skipped = if cmd.exact {
        cmd.skips.iter().any(|s| s == path)
    } else {
        cmd.skips.iter().any(|s| path.contains(s.as_str()))
    };
    included && !skipped
}

/// Rejects inline `mod <name> {` blocks in integration test files that hold a
/// Tier 3 test, because `integration_key` derives the libtest path from the
/// file path rather than nested inline module syntax.
fn assert_no_inline_mod_in_tier3_file(file: &str, text: &str) {
    for (idx, raw) in text.lines().enumerate() {
        let trimmed = raw.trim_start();
        if let Some(rest) = trimmed
            .strip_prefix("mod ")
            .or_else(|| trimmed.strip_prefix("pub mod "))
            && rest.contains('{')
        {
            panic!(
                "{file}:{}: inline `mod` block in a file with Tier 3 tests would break integration_key path mapping",
                idx + 1
            );
        }
    }
}

/// Every ignored test is Tier 2, Tier 3 (`needs Z3`), or in [`OPT_IN`]; every
/// hang guard matches `ship-steps.sh`; and `scripts/ship/tier3-solver.sh`
/// selects the exact set of Tier 3 tests across the workspace.
#[test]
fn every_ignored_test_has_a_tier() {
    let (filter, secs) = tier2_step();
    assert_eq!(secs, HANG_GUARD_SECS, "the Tier 2 hang guard");
    assert_eq!(
        named_step_guard("tier1").1,
        "\"$t1_guard\"",
        "the Tier 1 hang guard"
    );
    let steps = std::fs::read_to_string(root().join("scripts/ship/ship-steps.sh")).expect("read");
    assert_eq!(
        steps
            .lines()
            .filter(|l| l.trim() == "t1_guard=$(tier1_guard \"$cores\")")
            .count(),
        1,
        "ci() sets t1_guard from the host's cores"
    );
    assert_eq!(
        z3_setup_condition(&steps),
        "if [ \"$need_t1\" -eq 1 ] || [ \"$need_t2\" -eq 1 ] || [ \"$need_t3\" -eq 1 ]; then",
        "ci() sets up Z3 when any test tier is selected"
    );
    for &(cores, secs) in TIER1_HANG_GUARDS {
        assert_eq!(
            tier1_guard(cores),
            secs,
            "the Tier 1 hang guard at {cores} cores"
        );
    }
    let (tier3_line, tier3_secs) = named_step_guard("tier3");
    let tier3_secs: u32 = tier3_secs.parse().expect("numeric timeout");
    assert_eq!(tier3_secs, TIER3_HANG_GUARD_SECS, "the Tier 3 hang guard");
    assert!(
        tier3_line.contains("scripts/ship/tier3-solver.sh"),
        "Tier 3 line must run scripts/ship/tier3-solver.sh: {tier3_line}"
    );

    let all = tests();
    // par-test.py compiles `--lib --test '*'` plus `TESTED_BINS`. Walk every
    // selected target's `src_path` from `cargo metadata` through its `mod` /
    // `#[path]` tree so no `#[test]` in any crate or bin submodule is dropped.
    let tested_bins = crate::tier_targets::par_test_bins(&root());
    let reachable = crate::tier_targets::reachable_test_files(&root(), &tested_bins);
    let missed_targets: Vec<&Test> = all
        .iter()
        .filter(|t| {
            let file = t.at.rsplit_once(':').map_or(t.at.as_str(), |(f, _)| f);
            let full = root().join("crates").join(file);
            let canon = std::fs::canonicalize(&full).unwrap_or(full);
            !reachable.contains(&canon)
        })
        .collect();
    assert!(
        missed_targets.is_empty(),
        "#[test] in files not selected by scripts/ship/par-test.py (TESTED_BINS={tested_bins:?}): {missed_targets:#?}"
    );
    let wrong: Vec<&Test> = all.iter().filter(|t| tier(t, &filter).is_none()).collect();
    assert!(
        wrong.is_empty(),
        "tests in no tier (Tier 2 is {filter}*, ignored as {TIER2:?}; Tier 3 is {TIER3_PREFIX:?}; or OPT_IN): {wrong:#?}"
    );

    let mut checked_inline = std::collections::BTreeSet::new();
    for t in all.iter().filter(|t| tier(t, &filter) == Some(3)) {
        let file = t.at.rsplit_once(':').map_or(t.at.as_str(), |(f, _)| f);
        if checked_inline.insert(file.to_string()) {
            let path = root().join("crates").join(file);
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            assert_no_inline_mod_in_tier3_file(file, &text);
        }
    }

    let tier3_script = root().join("scripts/ship/tier3-solver.sh");
    let tier3_text =
        std::fs::read_to_string(&tier3_script).unwrap_or_else(|e| panic!("{tier3_script:?}: {e}"));
    let cmds = parse_tier3_cmds(&tier3_text);
    assert!(
        !cmds.is_empty(),
        "no cargo test commands in {tier3_script:?}"
    );

    let mut missing_from_tier3 = Vec::new();
    let mut duplicate_in_tier3 = Vec::new();
    let mut stray_in_tier3 = Vec::new();
    for t in &all {
        if t.ignore.is_none() {
            continue;
        }
        let k = tier(t, &filter);
        let key = integration_key(t);
        let ran_count = key.as_ref().map_or(0, |(p, tgt, path)| {
            cmds.iter().filter(|c| cmd_matches(c, p, tgt, path)).count()
        });
        if k == Some(3) && ran_count == 0 {
            missing_from_tier3.push(format!("{} ({})", t.at, t.name));
        } else if k == Some(3) && ran_count > 1 {
            duplicate_in_tier3.push(format!("{} ({}, {ran_count}x)", t.at, t.name));
        } else if k != Some(3) && ran_count > 0 {
            stray_in_tier3.push(format!("{} ({}, tier {k:?})", t.at, t.name));
        }
    }
    assert!(
        missing_from_tier3.is_empty(),
        "Tier 3 (`needs Z3`) tests missing from tier3-solver.sh: {missing_from_tier3:#?}"
    );
    assert!(
        duplicate_in_tier3.is_empty(),
        "Tier 3 (`needs Z3`) tests selected more than once by tier3-solver.sh: {duplicate_in_tier3:#?}"
    );
    assert!(
        stray_in_tier3.is_empty(),
        "non-Tier-3 ignored tests accidentally selected by tier3-solver.sh: {stray_in_tier3:#?}"
    );

    let count = |k| all.iter().filter(|t| tier(t, &filter) == Some(k)).count();
    let tier2: Vec<&str> = all
        .iter()
        .filter(|t| tier(t, &filter) == Some(2))
        .map(|t| t.name.as_str())
        .collect();
    println!(
        "tiers: {} tests: Tier 1 {}, Tier 2 {}, Tier 3 {}, opt-in {}",
        all.len(),
        count(1),
        tier2.len(),
        count(3),
        count(0),
    );
    assert!(!tier2.is_empty(), "no Tier 2 test");
    assert!(count(3) > 0, "no Tier 3 test");
}

/// Near misses of the reading and of the tiers, on a source of its own:
/// an ignore after a doc comment is read, a bare ignore and an undeclared
/// reason are in no tier, nor is a Tier 2 reason on a test without the
/// filter, nor a test with the filter that is not ignored, nor a Tier 3 or
/// opt-in test the Tier 2 filter matches. An `#[ignore]` on no `#[test]`, a
/// `cfg_attr` ignore and two attributes on one line each stop the reading.
#[test]
fn each_kind_of_miss_is_in_no_tier() {
    let src = "/// a\n#[test]\n#[ignore = \"tier2\"]\nfn t2_a() {}\n\n#[test]\n#[ignore]\nfn b() {}\n#[test]\n#[ignore = \"slow\"]\nfn c() {}\n#[test]\nfn d() {}\n#[test]\n#[ignore = \"tier2\"]\nfn e() {}\n#[test]\nfn t2_f() {}\n#[test]\n#[ignore = \"needs Z3: x\"]\nfn g() {}\n#[test]\n#[ignore = \"needs Z3: x\"]\nfn check_t2_h() {}\n#[test]\n#[ignore = \"needs Bend 2 and Z3\"]\nfn i() {}\n";
    let got: Vec<(String, Option<u8>)> = tests_of("x.rs", src)
        .iter()
        .map(|t| (t.name.clone(), tier(t, "t2_")))
        .collect();
    let want = [
        ("t2_a", Some(2)),
        ("b", None),
        ("c", None),
        ("d", Some(1)),
        ("e", None),
        ("t2_f", None),
        ("g", Some(3)),
        ("check_t2_h", None),
        ("i", Some(0)),
    ];
    let want: Vec<(String, Option<u8>)> = want.iter().map(|(n, k)| (n.to_string(), *k)).collect();
    assert_eq!(got, want);
    for stray in [
        "#[ignore]\nfn h() {}\n",
        "#[cfg_attr(miri, ignore)]\n#[test]\nfn h() {}\n",
        "#[test] #[ignore]\nfn h() {}\n",
    ] {
        let read = std::panic::catch_unwind(|| tests_of("x.rs", stray));
        assert!(read.is_err(), "read: {stray:?}");
    }
}

/// Near misses of the Tier 3 script parser, key mapper, and matcher.
#[test]
fn tier3_script_parser_catches_near_misses() {
    let script = "\
# comment
cargo test --locked -p pkg-a --test certs -- --ignored --test-threads 2 \\
  --skip ::audit_ \\
  --skip exact_drop &
cargo test --locked -p pkg-b --test cli -- --ignored --exact --test-threads=2 \\
  opt::one &
run_tier3 -p pkg-c --test model -- --ignored --exact \\
  lifted::case >\"$out/03.log\" 2>&1 &
";
    let cmds = parse_tier3_cmds(script);
    assert_eq!(cmds.len(), 3);
    assert!(cmd_matches(
        &cmds[0],
        "pkg-a",
        "certs",
        "cache::the_audit_check"
    ));
    assert!(!cmd_matches(
        &cmds[0],
        "pkg-a",
        "certs",
        "costing::audit_all"
    ));
    assert!(!cmd_matches(&cmds[0], "pkg-a", "certs", "foo::exact_drop"));
    assert!(cmd_matches(&cmds[1], "pkg-b", "cli", "opt::one"));
    assert!(!cmd_matches(&cmds[1], "pkg-b", "cli", "opt::one_more"));
    assert!(cmd_matches(&cmds[2], "pkg-c", "model", "lifted::case"));
    assert!(!cmd_matches(&cmds[2], "pkg-c", "model", "lifted::other"));

    let t_sub = Test {
        at: "pkg-a/tests/certs/sub/mod.rs:10".into(),
        name: "f".into(),
        ignore: Some(Some("needs Z3".into())),
    };
    assert_eq!(
        integration_key(&t_sub),
        Some(("pkg-a".into(), "certs".into(), "sub::f".into()))
    );
    let t_unit = Test {
        at: "pkg-a/src/lib.rs:10".into(),
        name: "u".into(),
        ignore: Some(Some("needs Z3".into())),
    };
    assert_eq!(integration_key(&t_unit), None);

    for bad in [
        "cargo test -p pkg --test t -- filter",
        "cargo test -p pkg --test t -- --ignored --unknown-flag",
        "cargo test -p pkg --test t -- --ignored --skip",
        "run_tier3 -p pkg --test t -- filter",
        "run_tier3 -p pkg --test t -- --ignored --unknown-flag",
    ] {
        assert!(
            std::panic::catch_unwind(|| parse_tier3_cmds(bad)).is_err(),
            "bad: {bad}"
        );
    }
    assert!(
        std::panic::catch_unwind(|| {
            assert_no_inline_mod_in_tier3_file("pkg/tests/t.rs", "mod inner {\n}\n")
        })
        .is_err()
    );
}

#[test]
fn z3_setup_condition_catches_near_misses() {
    let run = "timeout -k 10 300 env RECANT_TOOLS=\"$tools\" bash scripts/smt/setup.sh &";
    let (any, t3) = ("if [ \"$any\" ]; then", "if [ \"$need_t3\" -eq 1 ]; then");
    let elif = format!("el{t3}");
    for (script, want) in [
        (format!("{any}\n# {t3}\n{run}\nfi"), any),
        (format!("{any}\n{t3}\nx\nfi\n{run}\nfi"), any),
        (format!("{any}\n{t3}\n{run}\nfi\nfi"), t3),
        (format!("{any}\nx\n{elif}\n{run}\nfi"), elif.as_str()),
        (format!("{any}\nx\nelse\n{run}\nfi"), "else"),
    ] {
        assert_eq!(z3_setup_condition(&script), want, "{script}");
    }
    for bad in [
        format!("{any}\nx\nfi\n{run}"),
        format!("{any}\n[ \"$need_t3\" -eq 1 ] && {run}\nfi"),
        format!("{any}\n{run}\n{run}\nfi"),
        format!("{any}\n{}\nfi", run.replace("$tools", "$other")),
    ] {
        let read = std::panic::catch_unwind(|| z3_setup_condition(&bad).len());
        assert!(read.is_err(), "read: {bad}");
    }
}

/// Dropping a tested binary target (`workloads`, whose `src/heap.rs` holds
/// unit tests with no `[lib]` target) must be caught by `tier_targets`.
#[test]
fn tier_targets_catches_unlisted_bin_module_tests() {
    let heap = std::fs::canonicalize(root().join("crates/recant-baseline/firmware/src/heap.rs"))
        .expect("firmware heap.rs");
    let without_bins = crate::tier_targets::reachable_test_files(&root(), &[]);
    assert!(
        !without_bins.contains(&heap),
        "firmware/src/heap.rs must not be reachable without --bin workloads"
    );
    let with_bins = crate::tier_targets::reachable_test_files(&root(), &["workloads".to_string()]);
    assert!(
        with_bins.contains(&heap),
        "firmware/src/heap.rs must be reachable when --bin workloads is selected"
    );
}
