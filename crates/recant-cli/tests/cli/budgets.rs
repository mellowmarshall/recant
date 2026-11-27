//! The work budgets of the test tiers (scripts/ship/tiers.md, #173):
//! every Tier 2 test, and each budgeted Tier 1 test, starts its budget
//! from [`recant_meter_budgets::BUDGETS`]; each tier's budgets sum to no
//! more than its limit in [`recant_meter_budgets::TIER_LIMITS`]; and no
//! work escapes its test's account (a thread spawned without
//! `recant_meter::carry`, a shared value built outside `recant_meter::Once`).

use crate::tiers::{Test, root, sources, tests, tier, tier2_step};
use recant_meter::{UNITS, Unit};
use recant_meter_budgets::{BUDGETS, BY_CRATE, TIER_LIMITS};

/// The line that starts a test's budget: the first of its body.
const START: &str = "let _budget = recant_meter_budgets::budget!();";

/// Tier 2 entries with no positive unit value (an empty budget bounds nothing).
type TieredEntry<'a> = (u8, &'a str, &'a [(Unit, u64)]);

fn empty_tier2<'a>(budgets: &[TieredEntry<'a>]) -> Vec<&'a str> {
    budgets
        .iter()
        .filter(|(t, _, b)| *t == 2 && !b.iter().any(|(_, n)| *n > 0))
        .map(|(_, name, _)| *name)
        .collect()
}

/// The tier sums past their limits: (tier, unit, sum, limit) for each
/// unit of each tier whose budgets (`(tier, budget)`) sum past it.
fn over(budgets: &[(u8, &[(Unit, u64)])], limits: &[(u8, &[(Unit, u64)])]) -> Vec<String> {
    let mut out = Vec::new();
    for t in [1, 2] {
        let limit = |u| {
            let l = limits
                .iter()
                .find(|(k, _)| *k == t)
                .map_or(&[][..], |l| l.1);
            l.iter().find(|(x, _)| *x == u).map_or(0, |(_, n)| *n)
        };
        for u in UNITS {
            let sum: u64 = budgets
                .iter()
                .filter(|(k, _)| *k == t)
                .flat_map(|(_, b)| b.iter().filter(|(x, _)| *x == u))
                .map(|(_, n)| n)
                .sum();
            println!("budgets: Tier {t} {u:?}: {sum} of {}", limit(u));
            if sum > limit(u) {
                out.push(format!(
                    "Tier {t} {u:?}: budgets sum to {sum}, past {}",
                    limit(u)
                ));
            }
        }
    }
    out
}

/// The first line of the body of the test at `at` (`file:line` under
/// `crates/`, the `fn` line).
fn first_line(at: &str) -> String {
    let (file, line) = at.rsplit_once(':').expect("file:line");
    let path = root().join("crates").join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let n: usize = line.parse().expect("a line");
    text.lines().nth(n).unwrap_or("").trim().to_string()
}

/// Every Tier 2 test has a budget; every budget is a Tier 1 or Tier 2
/// test's, named once, whose body starts it; the budgets of each tier sum
/// to no more than its limit.
#[test]
fn every_heavy_test_has_its_budget_within_its_tier() {
    let filter = tier2_step().0;
    let all = tests();
    let named = |n: &str| -> Vec<&Test> { all.iter().filter(|t| t.name == n).collect() };
    let mut tiered = Vec::new();
    for (i, (name, b)) in BUDGETS.iter().enumerate() {
        assert!(
            BUDGETS[..i].iter().all(|(n, _)| n != name),
            "{name}: two budgets"
        );
        let found = named(name);
        assert_eq!(found.len(), 1, "{name}: one test of this name: {found:#?}");
        let t = found[0];
        let k = tier(t, &filter).filter(|k| *k == 1 || *k == 2);
        let k = k.unwrap_or_else(|| panic!("{name}: a budget on a test outside Tier 1/2"));
        assert_eq!(
            first_line(&t.at),
            START,
            "{}: the budget starts its body",
            t.at
        );
        tiered.push((k, *name, *b));
    }
    let empty = empty_tier2(&tiered);
    assert!(
        empty.is_empty(),
        "Tier 2 test(s) with no positive budget: {empty:?}"
    );
    let tiered_limits: Vec<(u8, &[(Unit, u64)])> =
        tiered.iter().map(|(k, _, b)| (*k, *b)).collect();
    for t in all.iter().filter(|t| tier(t, &filter) == Some(2)) {
        assert!(
            BUDGETS.iter().any(|(n, _)| *n == t.name),
            "{}: a Tier 2 test with no budget",
            t.at
        );
    }
    let starts: usize = workspace_sources()
        .iter()
        .map(|(_, text)| text.matches("recant_meter_budgets::budget!()").count())
        .sum();
    assert_eq!(starts, BUDGETS.len(), "a budget started outside BUDGETS");
    // Verify per-crate module ownership so `scripts/ship/ci_select.py` can
    // narrow `recant-meter-budgets/src/<crate>.rs` edits to the owning crate.
    let mut by_crate_total = 0usize;
    let budgets_src = root().join("crates/recant-meter-budgets/src");
    for (crate_dir, entries) in BY_CRATE {
        let stem = crate_dir
            .strip_prefix("recant-")
            .expect("recant-* crate dir")
            .replace('-', "_");
        let mod_file = budgets_src.join(format!("{stem}.rs"));
        assert!(
            mod_file.is_file(),
            "{crate_dir}: expected budget module {}",
            mod_file.display()
        );
        let prefix = format!("{crate_dir}/");
        for (name, _) in *entries {
            let t = named(name)[0];
            assert!(
                t.at.starts_with(&prefix),
                "{name} in recant-meter-budgets/src/{stem}.rs lives in {}, not {crate_dir}",
                t.at
            );
        }
        by_crate_total += entries.len();
    }
    assert_eq!(
        by_crate_total,
        BUDGETS.len(),
        "BY_CRATE must cover every entry in BUDGETS"
    );
    let over = over(&tiered_limits, TIER_LIMITS);
    assert!(over.is_empty(), "tier limits passed: {over:?}");
}

/// Every source file of the workspace's crates but recant-meter's own
/// and this one (its near misses): its path under `crates/` and its text.
fn workspace_sources() -> Vec<(String, String)> {
    let crates = root().join("crates");
    let mut files = Vec::new();
    sources(&crates, &mut files);
    files
        .iter()
        .filter(|f| {
            !f.starts_with(crates.join("recant-meter"))
                && !f.starts_with(crates.join("recant-meter-budgets"))
                && !f.ends_with(file!())
        })
        .map(|f| {
            let text = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{f:?}: {e}"));
            let at = f.strip_prefix(&crates).unwrap_or(f).display().to_string();
            (at, text)
        })
        .collect()
}

/// `rest` past its first argument: after the first comma outside
/// brackets (`""` when there is none).
fn past_first_argument(rest: &str) -> &str {
    let mut depth = 0i32;
    for (k, c) in rest.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => return &rest[k + 1..],
            _ => {}
        }
        if depth < 0 {
            break;
        }
    }
    ""
}

/// The places in `text` where work escapes the account of the thread
/// that asks for it: a thread spawned with a closure not wrapped in
/// `recant_meter::carry` (a process's `.spawn()` takes nothing), a thread
/// spawn named as a value, unchecked or with a turbofish, and a value
/// shared between tests not built in a `recant_meter::Once` (a `OnceLock`,
/// a lazy, a `Mutex` or `RwLock` in a `static`).
fn escapes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices("spawn") {
        let rest = &text[i + "spawn".len()..];
        let called = match rest.strip_prefix("_scoped(") {
            Some(r) => Some(past_first_argument(r)),
            None => rest.strip_prefix('('),
        };
        let bad = match called {
            Some(args) => {
                let args = args.trim_start();
                !args.starts_with(')') && !args.starts_with("recant_meter::carry(")
            }
            None => {
                rest.starts_with("_unchecked")
                    || rest.starts_with("::<")
                    || text[..i].ends_with("thread::") && !rest.starts_with(['_', '('])
            }
        };
        if bad {
            out.push(format!(
                "a thread spawned without carry: {:.40}",
                &text[i..]
            ));
        }
    }
    for shared in ["OnceLock", "LazyLock", "lazy_static", "once_cell"] {
        if text.contains(shared) {
            out.push(format!(
                "a shared value in {shared}, not recant_meter::Once"
            ));
        }
    }
    for line in text.lines() {
        let line = line.trim();
        let is_static = line.starts_with("static ") || line.contains(" static ");
        if is_static && (line.contains("Mutex<") || line.contains("RwLock<")) {
            out.push(format!("a shared value in a static lock: {line:.40}"));
        }
    }
    out
}

/// No source of the workspace lets work escape its test's account.
#[test]
fn no_work_escapes_its_account() {
    let found: Vec<String> = workspace_sources()
        .iter()
        .flat_map(|(at, text)| escapes(text).into_iter().map(move |e| format!("{at}: {e}")))
        .collect();
    assert!(found.is_empty(), "{found:#?}");
}

/// Near misses: an uncarried thread (scoped or not, on a builder, named
/// as a value, unchecked, with a turbofish), a `OnceLock` and a static
/// lock escape; a carried thread, a process, the word in prose and a local
/// lock do not; a tier whose
/// budgets pass its limit by one, or that has no limit for a unit, is
/// over.
#[test]
fn each_kind_of_escape_and_overrun_is_caught() {
    let bad = [
        "s.spawn(|| work())",
        "std::thread::spawn(move || {",
        "b.spawn_scoped(s, || parse(src))",
        "static X: OnceLock<u8> = OnceLock::new();",
        "xs.map(std::thread::spawn)",
        "use std::thread::spawn as go;",
        "std::thread::spawn::<_, u8>(f)",
        "b.spawn_unchecked(f)",
        "b.spawn_scoped(pick(s, t), || parse(src))",
        "static M: Mutex<Vec<u8>> = Mutex::new(Vec::new());",
        "    pub static R: RwLock<u8> = RwLock::new(0);",
    ];
    for b in bad {
        assert_eq!(escapes(b).len(), 1, "{b}");
    }
    let good = [
        "s.spawn(recant_meter::carry(|| work()))",
        "b.spawn_scoped(s, recant_meter::carry(|| parse(src)))",
        "Command::new(z3).spawn()",
        "b.spawn_scoped(pick(s, t), recant_meter::carry(|| parse(src)))",
        "a thread spawned without carry; spawns",
        "let m = Mutex::new(0);",
    ];
    for g in good {
        assert!(escapes(g).is_empty(), "{g}");
    }
    let limits: &[(u8, &[(Unit, u64)])] = &[(1, &[(Unit::Emu, 10)]), (2, &[(Unit::Emu, 10)])];
    let fits: &[(u8, &[(Unit, u64)])] = &[(1, &[(Unit::Emu, 4)]), (1, &[(Unit::Emu, 6)])];
    assert!(over(fits, limits).is_empty());
    let past: &[(u8, &[(Unit, u64)])] = &[(2, &[(Unit::Emu, 5)]), (2, &[(Unit::Emu, 6)])];
    assert_eq!(over(past, limits).len(), 1);
    let unlimited: &[(u8, &[(Unit, u64)])] = &[(1, &[(Unit::Query, 1)])];
    assert_eq!(over(unlimited, limits).len(), 1);
    let entries: &[TieredEntry<'_>] = &[
        (1, "tier1_empty_ok", &[]),
        (2, "tier2_positive_ok", &[(Unit::Emu, 1)]),
        (2, "tier2_empty", &[]),
        (2, "tier2_all_zero", &[(Unit::Emu, 0)]),
    ];
    assert_eq!(empty_tier2(entries), vec!["tier2_empty", "tier2_all_zero"]);
}
