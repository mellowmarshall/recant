//! The folding of the R-MIR word encoding (`rmir_word::step`: an update
//! that undoes the one that defined its source word gives back the word
//! before it) against plain terms. Each case is a real program, lowered
//! and encoded; its plain term is written here with one SMT-LIB
//! operation per statement, without folding. Every rule folds to the
//! start word (no solver), and Z3 proves every encoded end word equal to
//! its plain term, the near misses included (the same operator twice,
//! another operand, another amount, an operand changed in between),
//! whether they fold or not.

use crate::support::z3;
use recant_mir::ir::Dir;
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::rmir::{Target, encode};
use recant_smt::smtlib::{Script, Sort, app, eq, lit, not};

/// A rotation of `x` by the low five bits of `n`, left or right.
fn rot(x: &str, n: &str, left: bool) -> String {
    let k = app("bvand", &[n, &lit(32, 31)]);
    let back = app("bvsub", &[&lit(32, 32), &k]);
    let (a, b) = match left {
        true => ("bvshl", "bvlshr"),
        false => ("bvlshr", "bvshl"),
    };
    app("bvor", &[&app(a, &[x, &k]), &app(b, &[x, &back])])
}

/// Each case: the statements on `x y z`, whether it folds back to `x`,
/// and the plain end word of `x` over the start words `x0 y0 z0`.
fn cases() -> Vec<(&'static str, bool, String)> {
    let add = |a: &str, b: &str| app("bvadd", &[a, b]);
    let sub = |a: &str, b: &str| app("bvsub", &[a, b]);
    let xor = |a: &str, b: &str| app("bvxor", &[a, b]);
    let seven = lit(32, 7);
    vec![
        ("x += y; x -= y", true, sub(&add("x0", "y0"), "y0")),
        ("x -= y; x += y", true, add(&sub("x0", "y0"), "y0")),
        ("x ^= y; x ^= y", true, xor(&xor("x0", "y0"), "y0")),
        (
            "x rotl= y; x rotr= y",
            true,
            rot(&rot("x0", "y0", true), "y0", false),
        ),
        (
            "x rotr= y; x rotl= y",
            true,
            rot(&rot("x0", "y0", false), "y0", true),
        ),
        (
            "x rotl= 7; x rotr= 7",
            true,
            rot(&rot("x0", &seven, true), &seven, false),
        ),
        ("x += y; x += y", false, add(&add("x0", "y0"), "y0")),
        ("x -= y; x -= y", false, sub(&sub("x0", "y0"), "y0")),
        ("x ^= y; x += y", false, add(&xor("x0", "y0"), "y0")),
        (
            "x rotl= y; x rotl= y",
            false,
            rot(&rot("x0", "y0", true), "y0", true),
        ),
        (
            "x rotl= 7; x rotr= 8",
            false,
            rot(&rot("x0", &seven, true), &lit(32, 8), false),
        ),
        ("x += y; x -= z", false, sub(&add("x0", "y0"), "z0")),
        (
            "x += y; y += 1; x -= y",
            false,
            sub(&add("x0", "y0"), &add("y0", &lit(32, 1))),
        ),
    ]
}

/// The script with `x0 y0 z0` declared, and the encoded end word of `x`.
fn encoded(stmts: &str) -> (Script, String) {
    let src = format!(
        "x y z\n\nprocedure main\n  {}\n",
        stmts.replace("; ", ";\n  ")
    );
    let p = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{stmts}: {d:?}"));
    let m = lower(&p).unwrap_or_else(|d| panic!("{stmts}: {d:?}"));
    let c = wf::check(&m).expect("checked");
    let mut s = Script::new();
    let x: Vec<String> = ["x0", "y0", "z0"]
        .iter()
        .map(|n| s.declare(n, Sort::Bv(32)))
        .collect();
    let run = encode(&mut s, &c, Target::Main, Dir::Forward, &x).expect("encoded");
    let end = run.store[0].clone();
    (s, end)
}

#[test]
fn every_rule_folds_to_the_start_word() {
    for (stmts, folds, _) in cases() {
        let (_, end) = encoded(stmts);
        assert_eq!(end == "x0", folds, "{stmts}: the end word is {end}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_folded_word_equals_its_plain_term() {
    let z3 = z3();
    let mut wrong = Vec::new();
    for (stmts, _, plain) in cases() {
        let (s, end) = encoded(stmts);
        wrong.push((s, eq(&end, &plain), stmts));
    }
    for (mut s, same, stmts) in wrong {
        s.assert(&not(&same));
        s.raw("(check-sat)");
        let ans = z3.run(s.text()).expect("z3");
        assert_eq!(
            ans.stdout.trim(),
            "unsat",
            "{stmts}: the encoded word is not the plain term"
        );
    }
}
