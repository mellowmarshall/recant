//! `recant check` against recant-syntax's renderings: real examples with
//! mistakes that, together, give every code of the one code table, and the
//! clean examples. `mir`, `build` and `run` stop at the same diagnostics.

use crate::support::{Temp, example, examples, recant};
use recant_cli::exit::Exit;
use recant_syntax::diag::{CODES, Code};
use recant_syntax::parse_checked;
use recant_syntax::render::{human_all, json_all};
use std::collections::BTreeSet;

/// A case: its tag, the example, and the edits.
type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// Example `name` with each edit `(from, to)` made on the first line of
/// code (not a comment) that contains `from`.
fn edited(name: &str, edits: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = example(name).lines().map(String::from).collect();
    for (from, to) in edits {
        let at = lines
            .iter()
            .position(|l| !l.starts_with("//") && l.contains(from))
            .unwrap_or_else(|| panic!("{name}: no line of code has {from:?}"));
        lines[at] = lines[at].replacen(from, to, 1);
    }
    lines.join("\n") + "\n"
}

/// The malformed programs: one mistake or more each, in real examples.
fn malformed() -> Vec<(String, String)> {
    let deep = format!("x1 += {}1{}", "(".repeat(1200), ")".repeat(1200));
    let many: String = (0..120).map(|_| "x9 += 1; ").collect();
    let cases: [Case; 13] = [
        ("character", "sum_loop.rc", &[("x1 += x0", "x1 += x0 @")]),
        (
            "literal",
            "call_swap.rc",
            &[("x1 += 1", "x1 += 99999999999")],
        ),
        ("syntax", "call_swap.rc", &[("  fi x0 == 12", "  x0 == 12")]),
        ("deep", "call_swap.rc", &[("x1 += 1", &deep)]),
        ("duplicate", "call_swap.rc", &[("x0 x1", "x0 x1 x0")]),
        (
            "no-main",
            "call_swap.rc",
            &[("procedure main", "procedure mane")],
        ),
        ("undeclared", "call_swap.rc", &[("x1 ^= 2", "x1 ^= x9")]),
        ("self-update", "call_swap.rc", &[("x0 += x1", "x0 += x0")]),
        ("self-swap", "call_swap.rc", &[("x0 <=> x1", "x0 <=> x0")]),
        ("unknown", "call_swap.rc", &[("call p;", "call q;")]),
        ("main-call", "fibonacci.rc", &[("call fib;", "call main;")]),
        (
            "too-many",
            "call_swap.rc",
            &[("x1 ^= 2", &format!("{many}x1 ^= 2"))],
        ),
        (
            "two",
            "sum_loop.rc",
            &[("x1 += x0", "x1 += += x0"), ("    call add", "    call")],
        ),
    ];
    cases
        .iter()
        .map(|(tag, name, edits)| (tag.to_string(), edited(name, edits)))
        .collect()
}

#[test]
fn check_json_is_the_library_json_for_every_code() {
    let mut seen = BTreeSet::new();
    for (tag, src) in malformed() {
        let ds = parse_checked(&src).expect_err(&tag);
        seen.extend(ds.iter().map(|d| d.code));
        let f = Temp::with(&format!("{tag}.rc"), &src);
        let r = recant(&["check", "--json", f.path().to_str().expect("UTF-8")]);
        assert_eq!(r.code, Exit::Diagnostics, "{tag}: {r:?}");
        assert_eq!(r.err, "", "{tag}");
        assert_eq!(r.out, json_all(&ds, &src) + "\n", "{tag}");
    }
    let every: BTreeSet<Code> = CODES.iter().map(|c| c.code).collect();
    assert_eq!(seen, every, "the cases give every code");
}

#[test]
fn every_stage_reports_the_diagnostics_for_people() {
    for (tag, src) in malformed() {
        let ds = parse_checked(&src).expect_err(&tag);
        let f = Temp::with(&format!("human-{tag}.rc"), &src);
        let p = f.path().to_str().expect("UTF-8");
        let want: String = human_all(&ds, &src)
            .lines()
            .map(|l| format!("{p}:{l}\n"))
            .collect();
        let commands: [&[&str]; 5] = [
            &["check", p],
            &["mir", p],
            &["build", p],
            &["run", p],
            &["run", p, "--engine", "emu"],
        ];
        for args in commands {
            let r = recant(args);
            assert_eq!(
                (r.code, r.out.as_str()),
                (Exit::Diagnostics, ""),
                "{tag} {args:?}"
            );
            assert_eq!(r.err, want, "{tag} {args:?}");
        }
    }
}

#[test]
fn clean_examples_check_clean() {
    for ex in examples() {
        let p = ex.path.to_str().expect("UTF-8");
        let r = recant(&["check", "--json", p]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{}", ex.file);
        assert_eq!(r.out, json_all(&[], &ex.src) + "\n", "{}", ex.file);
        let r = recant(&["check", p]);
        assert_eq!((r.code, r.out.as_str(), r.err.as_str()), (Exit::Ok, "", ""));
    }
}
