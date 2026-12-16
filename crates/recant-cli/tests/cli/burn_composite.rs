//! `burn` of a record or array place (#2192) on the real `recant` binary:
//! each leaf word is burned in declaration order on both engines, the
//! static erased bits are the leaf words times 32 (so a `#[budget]` at that
//! count holds and one word below it fails), the backward run stops at the
//! horizon as for a scalar `burn`, the refusals (secret leaves, enums,
//! local records and arrays, shared borrows, the 4096-word cap) and the
//! `avoidable-burn` and `idle-park` lints and the `--zero-burn` scan on a
//! composite `burn`.

use crate::stdlib_fips::erased;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const TYPES: &str = "edition \"2027\"\nstruct In { a: u32, b: u64 }\nstruct Out { p: u32, i: In, v: [u32; 3], w: [i64; 2] }\n";

/// Eleven leaf words for each `Out` (`p`, `i.a`, `i.b` two, `v` three,
/// `w` four), three for each `In` (and `g.i`), four for `arr`: 35 words
/// in `main`.
const PLACES: &str = "r: Out
g: Out
recs: [In; 2]
arr: [u32; 4]

#[budget(erased_bits <= 11 * 32)]
fn drop_out(o: &mut Out) {
  burn o
}

#[budget(erased_bits <= 35 * 32)]
fn main() {
  cant drop_out(&mut r)
  burn g.i
  burn g
  burn recs
  burn arr
}
";

const SETS: [&str; 19] = [
    "r.p=5",
    "r.i.a=6",
    "r.i.b=81985529216486895",
    "r.v[0]=1",
    "r.v[2]=3",
    "r.w[0]=-1",
    "r.w[1]=-2",
    "g.p=9",
    "g.i.a=10",
    "g.i.b=4294967296",
    "g.v[1]=11",
    "g.w[0]=12",
    "recs[0].a=13",
    "recs[0].b=14",
    "recs[1].a=15",
    "recs[1].b=4294967296",
    "arr[0]=16",
    "arr[1]=17",
    "arr[3]=18",
];

fn source(tag: &str, body: &str) -> Temp {
    Temp::with(tag, &format!("{TYPES}{body}"))
}

fn path(file: &Temp) -> &str {
    file.path().to_str().expect("a UTF-8 path")
}

fn run_both(file: &Temp, sets: &[&str]) -> String {
    let mut args = vec![
        "run",
        path(file),
        "--engine",
        "both",
        "--named",
        "--budget",
        "100000",
    ];
    for set in sets {
        args.extend(["--set", set]);
    }
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.contains("engines: match"), "{}", result.out);
    result.out
}

fn check(file: &Temp) -> crate::support::Ran {
    recant(&["check", path(file)])
}

#[test]
fn burn_composite_places_burn_every_leaf_word_on_both_engines() {
    let file = source("burn-composite.rc", PLACES);
    let out = run_both(&file, &SETS);
    for engine in ["mir", "emu"] {
        let line = out
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{engine}: [")))
            .unwrap_or_else(|| panic!("{engine} in {out}"));
        assert!(
            line.trim_end_matches(']').split(", ").all(|w| w == "0"),
            "{engine}: {out}"
        );
    }
    for line in [
        "r = { p: 0, i: { a: 0, b: 0 }, v: [0, 0, 0], w: [0, 0] }",
        "g = { p: 0, i: { a: 0, b: 0 }, v: [0, 0, 0], w: [0, 0] }",
        "recs = [{ a: 0, b: 0 }, { a: 0, b: 0 }]",
        "arr = [0, 0, 0, 0]",
    ] {
        assert!(out.lines().any(|l| l == line), "{line}: {out}");
    }
    let kept = source(
        "burn-composite-kept.rc",
        &PLACES.replace("  burn recs\n", ""),
    );
    let out = run_both(&kept, &SETS);
    assert!(
        out.lines()
            .any(|l| l == "recs = [{ a: 13, b: 14 }, { a: 15, b: 4294967296 }]"),
        "{out}"
    );
}

#[test]
fn burn_composite_erased_bits_are_the_leaf_words_and_budgets_are_exact() {
    let file = source("burn-composite-cost.rc", PLACES);
    let result = check(&file);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let procedures = erased(path(&file));
    assert!(
        procedures.contains(&("main".to_owned(), 35 * 32)),
        "{procedures:?}"
    );
    assert!(
        procedures
            .iter()
            .any(|(name, bits)| name.starts_with("drop_out") && *bits == 11 * 32),
        "{procedures:?}"
    );
    for (limit, tighter) in [
        ("erased_bits <= 11 * 32", "erased_bits <= 10 * 32"),
        ("erased_bits <= 35 * 32", "erased_bits <= 34 * 32"),
    ] {
        let file = source("burn-composite-tight.rc", &PLACES.replace(limit, tighter));
        let result = check(&file);
        assert_eq!(result.code, Exit::Diagnostics, "{tighter}: {result:?}");
        assert!(result.err.contains("R-NRG-003"), "{tighter}: {result:?}");
    }
}

#[test]
fn burn_composite_backward_run_stops_at_the_horizon_as_a_scalar_burn() {
    for (tag, body) in [
        (
            "composite",
            "r: In\narr: [u32; 2]\nfn main() {\n  r.a += 5\n  r.b += 6\n  arr[1] += 7\n  burn r\n  burn arr\n}\n",
        ),
        ("scalar", "x: u32\nfn main() {\n  x += 5\n  burn x\n}\n"),
    ] {
        let program = format!("{TYPES}{body}");
        let parsed = recant_syntax::contracts::parse(&program)
            .unwrap_or_else(|e| panic!("{program}\n{e:?}"));
        let zero = vec![0u32; parsed.program.vars.len()];
        for horizon in [" with horizon", ""] {
            let file = Temp::with(
                "burn-composite-horizon.rc",
                &format!(
                    "{program}// run: {zero:?} -> {zero:?} with fuel 10000 with budget 1000{horizon}\n"
                ),
            );
            let result = recant(&["test", path(&file), "--engine", "both"]);
            if horizon.is_empty() {
                assert_ne!(result.code, Exit::Ok, "{tag}: {result:?}");
                let all = format!("{}{}", result.out, result.err);
                assert!(all.contains("SHorizon"), "{tag}: {result:?}");
            } else {
                assert_eq!(result.code, Exit::Ok, "{tag}{horizon}: {result:?}");
            }
        }
    }
}

#[test]
fn burn_composite_refusals() {
    for (tag, body, code, count, text) in [
        (
            "secret",
            "struct K { a: u32, b: secret u32, c: secret u64 }\nk: K\nsa: secret [u32; 4]\nfn main() {\n  burn k\n  burn sa\n}\n",
            "R-SEC-003",
            3,
            "`burn` of secret `sa`",
        ),
        (
            "enum",
            "enum Phase { Idle, Active(u32) }\nstruct Box { p: Phase, n: u32 }\nb: Box\nfn main() {\n  burn b\n}\n",
            "R-WF-020",
            1,
            "burn cannot erase enums or records containing enums",
        ),
        (
            "local-record",
            "fn main() {\n  with {\n    let q: In\n  } do {\n    burn q\n  }\n}\n",
            "R-WF-020",
            1,
            "`q` is a struct of type `In` and cannot be used as a scalar variable",
        ),
        (
            "local-array",
            "fn main() {\n  local w: [u32; 2] = [0, 0] {\n    burn w\n  } delocal w = [0, 0]\n}\n",
            "R-WF-016",
            1,
            "`w` is an array and cannot be used as a scalar variable",
        ),
        (
            "shared-record",
            "r: In\nfn drop_in(p: &In) {\n  burn p\n}\nfn main() {\n  cant drop_in(&r)\n}\n",
            "R-CHG-009",
            2,
            "cannot write `p.a` through a shared borrow",
        ),
        (
            "shared-array",
            "a: [u32; 4]\nfn drop_a(v: &[u32; 4]) {\n  burn v\n}\nfn main() {\n  cant drop_a(&a)\n}\n",
            "R-CHG-009",
            1,
            "cannot write `v` through a shared borrow",
        ),
        (
            "cap",
            "struct Big { a: [u32; 4000], b: [u64; 50] }\nbig: Big\nfn main() {\n  burn big\n}\n",
            "R-SYN-002",
            1,
            "composite operation exceeds 4096 leaf words",
        ),
        (
            "const",
            "const C: [u32; 2] = [1, 2]\nfn main() {\n  burn C\n}\n",
            "R-WF-017",
            1,
            "`C` is a const and cannot be modified",
        ),
    ] {
        let result = check(&source("burn-composite-refused.rc", body));
        assert_eq!(result.code, Exit::Diagnostics, "{tag}: {result:?}");
        assert_eq!(result.err.matches(code).count(), count, "{tag}: {result:?}");
        assert!(result.err.contains(text), "{tag}: {result:?}");
    }
    let legacy = Temp::with(
        "burn-composite-legacy.rc",
        "struct Pair { a, b }\nstruct Pair p\nprocedure main\n  burn p\n",
    );
    let result = check(&legacy);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(
        result.err.contains("R-WF-020") && result.err.contains("`p` is a struct of type `Pair`"),
        "{result:?}"
    );
    let cap = source(
        "burn-composite-cap.rc",
        "a: [u32; 4096]\nfn main() {\n  burn a\n}\n",
    );
    let result = check(&cap);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn burn_composite_keeps_the_scalar_burn() {
    let file = source(
        "burn-scalar.rc",
        "x: u32\nw: u64\nr: In\n#[budget(erased_bits <= 6 * 32)]\nfn main() {\n  burn x\n  burn w\n  burn r.a\n  burn r.b\n}\n",
    );
    let result = check(&file);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(erased(path(&file)), [("main".to_owned(), 6 * 32)]);
    let out = run_both(&file, &["x=1", "w=4294967297", "r.a=2", "r.b=3"]);
    for line in ["x = 0", "w = 0", "r = { a: 0, b: 0 }"] {
        assert!(out.lines().any(|l| l == line), "{line}: {out}");
    }
}

#[test]
fn burn_composite_is_never_an_avoidable_burn_and_the_zero_burn_scan_finds_it() {
    let head = "struct P { a: u32, b: u32 }\nstruct One { v: u32 }\nr: P\no: One\nx: u32\ny: u32\n";
    for (tag, body, finding) in [
        (
            "all zero",
            "fn main() {\n  assert r.a == 0\n  assert r.b == 0\n  burn r\n}\n",
            None,
        ),
        (
            "part zero",
            "fn main() {\n  assert r.a == 0\n  burn r\n}\n",
            None,
        ),
        (
            "after an update",
            "fn main() {\n  assert r.a == 0\n  assert r.b == 0\n  r.a += y\n  burn r\n}\n",
            None,
        ),
        (
            "one word after an update",
            "fn main() {\n  assert o.v == 0\n  o.v += y\n  burn o\n}\n",
            None,
        ),
        (
            "one word zero",
            "fn main() {\n  assert o.v == 0\n  burn o\n}\n",
            Some("o already holds zero"),
        ),
        (
            "scalar after an update",
            "fn main() {\n  assert x == 0\n  x += y\n  burn x\n}\n",
            Some("x can be restored to zero by reversing its last update"),
        ),
    ] {
        let file = source("burn-composite-lint.rc", &format!("{head}{body}"));
        let result = recant(&["lint", path(&file), "--json"]);
        let lints = result.out.matches("\"code\":\"LINT-002\"").count();
        match finding {
            None => {
                assert_eq!(result.code, Exit::Ok, "{tag}: {result:?}");
                assert!(result.out.contains("\"lints\":[]"), "{tag}: {result:?}");
            }
            Some(message) => {
                assert_eq!(lints, 1, "{tag}: {result:?}");
                assert!(result.out.contains(message), "{tag}: {result:?}");
            }
        }
    }
    let fields: Vec<String> = (0..60).map(|k| format!("f{k}: u32")).collect();
    let wide = source(
        "burn-composite-idle.rc",
        &format!(
            "struct Wide {{ {} }}\nw: Wide\nfn main() {{\n  burn w\n}}\n",
            fields.join(", ")
        ),
    );
    let result = recant(&["lint", path(&wide), "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(!result.out.contains("LINT-003"), "{result:?}");
    let file = source("burn-composite-scan.rc", PLACES);
    let result = recant(&["check", path(&file), "--zero-burn"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    let all = format!("{}{}", result.out, result.err);
    assert_eq!(all.matches("R-NRG-003").count(), 5, "{all}");
    assert!(
        all.contains("`drop_out` contains a burn/unburn instruction"),
        "{all}"
    );
}

/// `idle-park` (LINT-003) does not report a word that a composite `burn`
/// erased while only composite burns run, and it still reports a scalar
/// that is zero and idle across scalar burns or across a composite burn.
#[test]
fn burn_composite_words_are_not_idle_park_findings_and_scalars_still_are() {
    let idle = "x0 holds zero and is idle for";
    let fields: Vec<String> = (0..60).map(|k| format!("f{k}: u32")).collect();
    let big = format!("struct Big {{ {} }}\n", fields.join(", "));
    let wides: Vec<String> = (0..25).map(|k| format!("y{k}: u64\n")).collect();
    let burns: Vec<String> = (0..25).map(|k| format!("  burn y{k}\n")).collect();
    let scalars = format!(
        "x0: u32\n{}fn main() {{\n  burn x0\n{}  x0 += 1\n}}\n",
        wides.concat(),
        burns.concat()
    );
    let array = "struct Wide { h: u32, a: [u32; 60], t: u32 }\nw: Wide\nfn main() {\n  burn w\n}\n";
    let pair = format!("{big}a: Big\nb: Big\nfn main() {{\n  burn a\n  burn b\n}}\n");
    let across =
        format!("{big}x0: u32\nb: Big\nfn main() {{\n  burn x0\n  burn b\n  x0 += 1\n}}\n");
    for (tag, body, reported) in [
        ("scalar burns", scalars.as_str(), true),
        ("array field", array, false),
        ("two records", pair.as_str(), false),
        ("scalar across a record", across.as_str(), true),
    ] {
        let file = source("burn-composite-park.rc", body);
        let result = recant(&["lint", path(&file), "--json"]);
        if reported {
            assert!(result.out.contains("LINT-003"), "{tag}: {result:?}");
            assert!(result.out.contains(idle), "{tag}: {result:?}");
        } else {
            assert_eq!(result.code, Exit::Ok, "{tag}: {result:?}");
            assert!(!result.out.contains("LINT-003"), "{tag}: {result:?}");
        }
    }
}
