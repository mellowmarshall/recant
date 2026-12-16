//! Deep chains of nested casts and nested array literals (#2181): `recant`
//! reads them in time linear in the depth (each `(` or `[` read what
//! follows it more than once, so the time grew about seven times for each
//! cast level and about three times for each array level), with the
//! results and diagnostics of a short chain. Every run here stops and
//! fails after [`LIMIT`], so a regression fails and does not hang.

use crate::support::{Ran, Temp, recant_within};
use recant_cli::exit::Exit;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(15);

const PAIRS: [(&str, &str); 3] = [("i8", "i16"), ("u8", "u16"), ("bool", "u32")];

/// A chain of a depth, the text after it, and how many of its last
/// characters are cut: a program with a syntax error at its last line.
type Broken = (fn(usize) -> String, &'static str, usize);

fn chain(depth: usize, pairs: &[(&str, &str)]) -> String {
    (0..depth).fold("x".to_string(), |e, k| {
        let (a, b) = pairs[k % pairs.len()];
        format!("(({e} as {a}) as {b})")
    })
}

fn indexed(depth: usize, atom: &str) -> String {
    (0..depth).fold(atom.to_string(), |e, _| format!("[{e}][0]"))
}

fn program(expr: &str, tail: &str) -> String {
    format!("edition \"2027\"\nx: u32\no: u32\nfn main() {{\n  o ^= {expr}{tail}\n}}\n")
}

fn arrays(depth: usize) -> [String; 4] {
    let (ed, vars) = ("edition \"2027\"\n", "x: u32\no: u32\n");
    let nested = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
    let ty = (0..depth).fold("u32".to_string(), |t, _| format!("[{t}; 1]"));
    let one = indexed(depth, "1");
    [
        format!("{ed}const A: {ty} = {nested}\n{vars}fn main() {{\n  o ^= x\n}}\n"),
        format!("{ed}const A: u32 = {one}\n{vars}fn main() {{\n  o ^= x + A\n}}\n"),
        program(&format!("x + {one}"), ""),
        format!("{ed}{vars}fn main() {{\n  with {{ let v: u32 = {one} }} {{ o ^= v }}\n}}\n"),
    ]
}

fn on(args: &[&str], src: &str) -> (Ran, String) {
    let file = Temp::with("deep-casts.rc", src);
    let path = file.path().to_str().expect("path").to_string();
    let mut all = vec![args[0], path.as_str()];
    all.extend(&args[1..]);
    (recant_within(&all, LIMIT), path)
}

#[test]
fn deep_cast_chains_of_each_pair_check() {
    for pair in PAIRS {
        let (ran, _) = on(&["check"], &program(&chain(24, &[pair]), " as u32"));
        assert_eq!(ran.code, Exit::Ok, "{pair:?}: {ran:?}");
    }
}

#[test]
fn deep_wide_and_mixed_cast_chains_check() {
    let wide = chain(24, &[("u64", "i64")]);
    let mixed = chain(
        24,
        &[
            ("i8", "u16"),
            ("bool", "i64"),
            ("u64", "i32"),
            ("u8", "i16"),
        ],
    );
    for expr in [wide, mixed] {
        let (ran, _) = on(&["check"], &program(&expr, " as u32"));
        assert_eq!(ran.code, Exit::Ok, "{ran:?}");
    }
}

#[test]
fn deep_nested_array_literals_check() {
    for src in arrays(24) {
        let (ran, _) = on(&["check"], &src);
        assert_eq!(ran.code, Exit::Ok, "{src}\n{ran:?}");
    }
}

#[test]
fn deep_syntax_errors_match_a_short_chain() {
    let cases: [Broken; 3] = [
        (|d| chain(d, &PAIRS), " as", 0),
        (|d| chain(d, &PAIRS), " as u32", 1),
        (|d| indexed(d, "x"), " +", 1),
    ];
    for (expr, tail, cut) in cases {
        let diagnostic = |depth| {
            let expr = expr(depth);
            let (ran, path) = on(&["check"], &program(&expr[..expr.len() - cut], tail));
            assert_eq!(ran.code, Exit::Diagnostics, "{ran:?}");
            ran.err.replace(&path, "deep-casts.rc")
        };
        let short = diagnostic(2);
        assert!(
            short.starts_with("deep-casts.rc:6:1: R-SYN-001 syntax:"),
            "{short}"
        );
        assert_eq!(diagnostic(24), short);
    }
}

#[test]
fn short_cast_chains_run_alike_on_both_engines() {
    for (depth, pair, want) in [
        (2, PAIRS[0], "[305419904, 4294967168]"),
        (3, PAIRS[0], "[305419904, 4294967168]"),
        (2, PAIRS[1], "[305419904, 128]"),
        (3, PAIRS[2], "[305419904, 1]"),
    ] {
        let src = program(&chain(depth, &[pair]), " as u32");
        let (ran, _) = on(&["run", "--store", "305419904,0", "--engine", "both"], &src);
        assert_eq!(ran.code, Exit::Ok, "{ran:?}");
        assert!(ran.out.contains(&format!("mir: {want}")), "{ran:?}");
        assert!(ran.out.contains(&format!("emu: {want}")), "{ran:?}");
        assert!(ran.out.contains("engines: match"), "{ran:?}");
    }
}
