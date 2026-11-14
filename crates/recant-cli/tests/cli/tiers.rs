//! The workspace's test tiers (scripts/ship/tiers.md): every `#[ignore]`
//! test of every crate is a Tier 2 test, which the ship step runs, or is
//! in the declared opt-in set [`OPT_IN`]; no ignored test is left with no
//! trigger. Read from the sources and from the ship step itself, so the
//! Tier 2 set is never written down twice. It also checks both ship
//! steps' hang guards (the `timeout` of the Tier 1 and Tier 2 lines).

use std::path::{Path, PathBuf};

/// The ignore reasons of the opt-in tests, by the start of the reason:
/// the tests that no ship step runs, each with why.
const OPT_IN: &[(&str, &str)] = &[
    (
        "needs Z3",
        "the solver certificate suite: opt-in until #160 makes it a Tier 3 step",
    ),
    (
        "audit:",
        "the audit run of the certificate cache (#160): every kept answer run again, by hand after a solver run",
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
        "one million X25519 calls",
        "more than 5 minutes alone, past every tier",
    ),
];

/// The Tier 2 step's `timeout`: a hang guard, far past any host's run of
/// the tier (#170), never the tier's bound.
const HANG_GUARD_SECS: u32 = 900;

/// The Tier 1 step's `timeout`: a hang guard of 5 times the tier's 60 s
/// target (§15, #379), never the tier's bound.
const TIER1_HANG_GUARD_SECS: u32 = 300;

/// The ignore reason of every Tier 2 test.
const TIER2: &str = "tier2";

/// The workspace root.
pub(crate) fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ship step that runs Tier 2: its name filter and its `timeout` in
/// seconds, from the `--ignored` line of `ci()` in ship-steps.sh.
pub(crate) fn tier2_step() -> (String, u32) {
    let path = root().join("scripts/ship/ship-steps.sh");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let lines: Vec<&str> = text.lines().filter(|l| l.contains("--ignored")).collect();
    assert_eq!(lines.len(), 1, "one Tier 2 line in {path:?}: {lines:?}");
    let words: Vec<&str> = lines[0].split_whitespace().collect();
    let after = |w: &str| {
        let i = words.iter().position(|x| *x == w);
        i.and_then(|i| words.get(i + 1))
            .unwrap_or_else(|| panic!("no word after {w} in {:?}", lines[0]))
            .to_string()
    };
    let secs = after("timeout").parse().expect("timeout seconds");
    (after("--ignored"), secs)
}

/// The `timeout` in seconds of the ship step that runs Tier 1, the
/// `--name tier1` line of `ci()` in ship-steps.sh.
fn tier1_guard() -> u32 {
    let path = root().join("scripts/ship/ship-steps.sh");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("--name tier1 "))
        .collect();
    assert_eq!(lines.len(), 1, "one Tier 1 line in {path:?}: {lines:?}");
    let words: Vec<&str> = lines[0].split_whitespace().collect();
    let at = words.iter().position(|w| *w == "timeout");
    at.and_then(|i| words.get(i + 1))
        .unwrap_or_else(|| panic!("no timeout on the Tier 1 line {:?}", lines[0]))
        .parse()
        .expect("timeout seconds")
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
            // the forms read here, and no other: an ignore or a test in
            // any other attribute (`cfg_attr`, two on a line) stops it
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

/// The tier of a test: 1, 2, or 0 for opt-in; `None` when it is
/// ignored but neither Tier 2 nor opt-in, or matched by the Tier 2
/// `filter` but not a Tier 2 test (a lost ignore runs it in Tier 1 too).
/// libtest matches the filter anywhere in a test's path, so a test whose
/// name or file has it is matched; a Tier 2 test's name starts with it.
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
        (Some(Some(r)), false) if OPT_IN.iter().any(|(p, _)| r.starts_with(p)) => Some(0),
        _ => None,
    }
}

/// Every ignored test is a Tier 2 test (named with the ship step's
/// filter and ignored as [`TIER2`]) or is in [`OPT_IN`]; every test named
/// with the filter is a Tier 2 test; and the steps' `timeout`s are the hang
/// guards [`HANG_GUARD_SECS`] and [`TIER1_HANG_GUARD_SECS`], not the tiers'
/// bounds (the tiers are bounded by deterministic work, scripts/ship/tiers.md).
#[test]
fn every_ignored_test_has_a_tier() {
    let (filter, secs) = tier2_step();
    assert_eq!(secs, HANG_GUARD_SECS, "the Tier 2 hang guard");
    assert_eq!(
        tier1_guard(),
        TIER1_HANG_GUARD_SECS,
        "the Tier 1 hang guard"
    );
    let all = tests();
    let wrong: Vec<&Test> = all.iter().filter(|t| tier(t, &filter).is_none()).collect();
    assert!(
        wrong.is_empty(),
        "tests in no tier (Tier 2 is {filter}*, ignored as {TIER2:?}; or OPT_IN): {wrong:#?}"
    );
    let count = |k| all.iter().filter(|t| tier(t, &filter) == Some(k)).count();
    let tier2: Vec<&str> = all
        .iter()
        .filter(|t| tier(t, &filter) == Some(2))
        .map(|t| t.name.as_str())
        .collect();
    println!(
        "tiers: {} tests: Tier 1 {}, opt-in {}, Tier 2 {}: {tier2:?}",
        all.len(),
        count(1),
        count(0),
        tier2.len()
    );
    assert!(!tier2.is_empty(), "no Tier 2 test");
}

/// Near misses of the reading and of the tiers, on a source of its own:
/// an ignore after a doc comment is read, a bare ignore and an undeclared
/// reason are in no tier, nor is a Tier 2 reason on a test without the
/// filter, nor a test with the filter that is not ignored, nor an opt-in
/// test the filter matches. An `#[ignore]` on no `#[test]`, a `cfg_attr`
/// ignore and two attributes on one line each stop the reading.
#[test]
fn each_kind_of_miss_is_in_no_tier() {
    let src = "/// a\n#[test]\n#[ignore = \"tier2\"]\nfn t2_a() {}\n\n#[test]\n#[ignore]\nfn b() {}\n#[test]\n#[ignore = \"slow\"]\nfn c() {}\n#[test]\nfn d() {}\n#[test]\n#[ignore = \"tier2\"]\nfn e() {}\n#[test]\nfn t2_f() {}\n#[test]\n#[ignore = \"needs Z3: x\"]\nfn g() {}\n#[test]\n#[ignore = \"needs Z3: x\"]\nfn check_t2_h() {}\n";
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
        ("g", Some(0)),
        ("check_t2_h", None),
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
