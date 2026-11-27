//! The bound by per-step facts (#241, `lift_steps`), and the integer
//! reading it rests on (`llvm_int`). With no solver: the reading agrees
//! with concrete words for every function of its table (the R-MIR
//! interpreter where it has the operator, native words elsewhere), and
//! refuses what the table does not have; `isqrt_newton` states its
//! Newton levels, and its facts are the entry, one per step, and the
//! exit, on the reading's lemmas at its widths. With Z3: each reading
//! lemma proves; `isqrt_newton`'s bound proves by its steps; and a wrong
//! level fails its own fact (the entry, a middle step, the exit), so the
//! bound falls back to the whole lemma.

use crate::support::{accepted, z3};
use recant_lift::{Steps, Unrolled};
use recant_mir::ir::{BinOp, Expr, Value};
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::lift_steps;
use recant_smt::llvm_int::{self, Refused, S, T};
use recant_smt::llvm_ir::Func;
use std::collections::HashMap;

/// The algorithm's Rust path.
const PATH: &str = "suite::arith::isqrt_newton";

/// The function and its one unrolled loop, as the lifter states.
fn fixture() -> (Func, Unrolled) {
    let x = accepted()
        .iter()
        .find(|x| x.algo.path == PATH)
        .unwrap_or_else(|| panic!("{PATH} lifts"));
    (x.func.clone(), x.lifted.unrolled[0].clone())
}

/// `(f a b)` (or `(f a)`) read at width `w` and evaluated on `a`, `b`.
fn int(f: &str, w: u32, a: u64, b: u64) -> i128 {
    let env: HashMap<String, (T, S)> = [("a", a), ("b", b)]
        .into_iter()
        .map(|(n, _)| (n.to_string(), (T::Var(n.into()), S::W(w))))
        .collect();
    let (t, _) = llvm_int::read(f, &env, &mut Vec::new()).unwrap_or_else(|e| panic!("{f}: {e}"));
    let vals = HashMap::from([("a".to_string(), a.into()), ("b".to_string(), b.into())]);
    t.eval(&vals).unwrap_or_else(|| panic!("{f} at {a}, {b}"))
}

/// The edge words of width `w`, then seeded random ones.
fn words(w: u32) -> Vec<u64> {
    let m = (1u64 << w) - 1;
    let mut v = vec![
        0,
        1,
        2,
        3,
        m,
        m - 1,
        m >> 1,
        (m >> 1) + 1,
        u64::from(w - 1),
        u64::from(w),
        u64::from(w + 1),
    ];
    let mut s: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..24 {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        v.push(s & m);
    }
    v
}

/// The R-MIR interpreter's `a op b` on 32-bit words.
fn rmir(op: BinOp, a: u64, b: u64) -> i128 {
    let e = Expr::Bin(
        op,
        Box::new(Expr::Val(Value(0))),
        Box::new(Expr::Val(Value(1))),
    );
    let read = |v: Value| Some([a as u32, b as u32][v.0 as usize]);
    recant_mir::eval::eval(&e, &read).expect("evaluates").into()
}

/// Every function of the reading's table, on edge and random words at
/// 8, 16 and 32 bits (the evaluator's `i128` holds the products of
/// these), equals its concrete value: the R-MIR
/// interpreter's at 32 bits for its operators (`+ - * & | == <` and the
/// constant shifts), native words otherwise (SMT-LIB's division by 0:
/// all ones, and the dividend).
#[test]
fn the_integer_reading_agrees_with_concrete_words() {
    for w in [8u32, 16, 32] {
        let m: u128 = (1u128 << w) - 1;
        let n = |x: u128| (x & m) as i128;
        let s = |x: u64| -> i128 {
            if (x as u128) > m >> 1 {
                x as i128 - (m as i128 + 1)
            } else {
                x as i128
            }
        };
        for &a in &words(w) {
            for &b in &words(w) {
                let (ua, ub) = (u128::from(a), u128::from(b));
                let sh = |x: u64| {
                    if x >= u64::from(w) {
                        None
                    } else {
                        Some(x as u32)
                    }
                };
                let want: [(&str, i128); 14] = [
                    ("(bvadd a b)", n(ua + ub)),
                    ("(bvsub a b)", n(ua.wrapping_sub(ub))),
                    ("(bvmul a b)", n(ua.wrapping_mul(ub))),
                    (
                        "(bvudiv a b)",
                        a.checked_div(b).map_or(m as i128, i128::from),
                    ),
                    (
                        "(bvurem a b)",
                        a.checked_rem(b).map_or(a.into(), i128::from),
                    ),
                    ("(bvshl a b)", sh(b).map_or(0, |k| n(ua << k))),
                    ("(bvlshr a b)", sh(b).map_or(0, |k| (a >> k).into())),
                    ("(bvult a b)", (a < b).into()),
                    ("(bvule a b)", (a <= b).into()),
                    ("(bvugt a b)", (a > b).into()),
                    ("(bvuge a b)", (a >= b).into()),
                    ("(bvslt a b)", (s(a) < s(b)).into()),
                    ("(bvsge a b)", (s(a) >= s(b)).into()),
                    ("(= a b)", (a == b).into()),
                ];
                for (f, v) in want {
                    assert_eq!(int(f, w, a, b), v, "{f} at w{w}, {a}, {b}");
                }
                if w == 32 {
                    for (f, op) in [
                        ("(bvadd a b)", BinOp::Add),
                        ("(bvsub a b)", BinOp::Sub),
                        ("(bvmul a b)", BinOp::Mul),
                        ("(bvult a b)", BinOp::Lt),
                        ("(= a b)", BinOp::Eq),
                    ] {
                        assert_eq!(
                            int(f, w, a, b),
                            rmir(op, a, b),
                            "{f} against R-MIR at {a}, {b}"
                        );
                    }
                }
            }
            for c in [1u64, 4, 6, 255, 1 << (w - 1)] {
                let (ua, uc) = (u128::from(a), u128::from(c));
                let lit = format!("(_ bv{c} {w})");
                assert_eq!(
                    int(&format!("(bvor a {lit})"), w, a, 0),
                    n(ua | uc),
                    "or {c}"
                );
                assert_eq!(
                    int(&format!("(bvand a {lit})"), w, a, 0),
                    n(ua & uc),
                    "and {c}"
                );
            }
            assert_eq!(int("((_ extract 0 0) a)", w, a, 0), (a & 1).into());
            assert_eq!(
                int(&format!("((_ extract {} 1) a)", w - 1), w, a, 0),
                (a >> 1).into()
            );
            assert_eq!(int("((_ zero_extend 8) a)", w, a, 0), a.into());
        }
        if w == 32 {
            for &a in &words(32) {
                for k in [0u32, 1, 4, 16, 31] {
                    let lit = format!("(_ bv{k} 32)");
                    let rm = |op| {
                        let e = Expr::Shift(op, Box::new(Expr::Val(Value(0))), k);
                        i128::from(recant_mir::eval::eval(&e, &|_| Some(a as u32)).expect("shifts"))
                    };
                    assert_eq!(
                        int(&format!("(bvshl a {lit})"), 32, a, 0),
                        rm(recant_mir::ir::ShiftOp::Left)
                    );
                    assert_eq!(
                        int(&format!("(bvlshr a {lit})"), 32, a, 0),
                        rm(recant_mir::ir::ShiftOp::Right)
                    );
                }
            }
        }
    }
    // a word past the reading's width is refused, as is its lemma
    let none = HashMap::new();
    assert_eq!(
        llvm_int::read("(_ bv1 65)", &none, &mut Vec::new()),
        Err(Refused::Width(65))
    );
    assert!(llvm_int::lemmas("bvadd", 65).is_none());
    // what the table does not have is refused, by name
    for f in [
        "(bvxor a b)",
        "(bvor a b)",
        "(bvand a b)",
        "(bvashr a b)",
        "((_ sign_extend 1) a)",
        "(bvneg a)",
    ] {
        let env: HashMap<String, (T, S)> = ["a", "b"]
            .into_iter()
            .map(|n| (n.to_string(), (T::Var(n.into()), S::W(8))))
            .collect();
        assert!(
            matches!(
                llvm_int::read(f, &env, &mut Vec::new()),
                Err(Refused::Function(_))
            ),
            "{f}: not refused"
        );
    }
}

/// The steps certificate of `f` with `levels` in place of the stated
/// ones, with a fallback that is never proved (vacuous): proved exactly
/// when the steps are.
fn steps_with(f: &Func, u: &Unrolled, levels: &[Option<u32>]) -> Certificate {
    let Some(Steps::Newton { g, x, .. }) = &u.steps else {
        panic!("no Newton steps");
    };
    let u = Unrolled {
        block: u.block.clone(),
        times: levels.len(),
        steps: Some(Steps::Newton {
            g: g.clone(),
            x: x.clone(),
            levels: levels.to_vec(),
        }),
    };
    let never = Certificate {
        claim: Claim::LiftBound,
        name: "never".into(),
        query: "(assert false)\n(check-sat)\n(reset)\n(assert false)\n(check-sat)\n".into(),
        inputs: Vec::new(),
        lemmas: Vec::new(),
        refine: None,
    };
    lift_steps::bound(f, &u, never)
}

/// The levels rule 4 states for 32 bits.
const LEVELS: [Option<u32>; 5] = [Some(2), Some(5), Some(11), Some(23), None];

/// `isqrt_newton` states its Newton levels, and its steps certificate is
/// the reading's lemmas at 32 bits (`bvshl` at 8 and 16, which Z3
/// decides), then the entry, the four steps and the exit, each a query
/// on 32-bit words.
#[test]
fn isqrt_newton_states_its_levels_and_its_facts_are_built() {
    let _budget = recant_meter_budgets::budget!();
    let (f, u) = fixture();
    assert_eq!(u.times, 5);
    assert!(
        matches!(&u.steps, Some(Steps::Newton { levels, .. }) if levels[..] == LEVELS),
        "{:?}",
        u.steps
    );
    let c = steps_with(&f, &u, &LEVELS);
    let names: Vec<&str> = c.lemmas.iter().map(|l| l.name.as_str()).collect();
    let facts: Vec<&str> = names
        .iter()
        .filter(|n| n.contains("by steps"))
        .copied()
        .collect();
    assert_eq!(facts.len(), 6, "{names:?}");
    for (fact, what) in facts.iter().zip([
        "the entry",
        "step 1",
        "step 2",
        "step 3",
        "step 4",
        "the exit",
    ]) {
        assert!(fact.ends_with(&format!("(by steps: {what})")), "{fact}");
    }
    for want in ["(bvudiv w32)", "(bvadd w32)", "(bvult w32)", "(bvor 4 w32)"] {
        assert!(
            names.iter().any(|n| n.ends_with(want)),
            "no reading lemma {want}: {names:?}"
        );
    }
    // a shift's lemma at 32 bits by its amount: 0 to 31, and 32 or more
    for f in ["bvshl", "bvlshr"] {
        let cases: Vec<&&str> = names
            .iter()
            .filter(|n| n.contains(&format!("int reading ({f} w32, b ")))
            .collect();
        assert_eq!(cases.len(), 33, "{f}: {cases:?}");
        for k in 0..32 {
            assert!(
                cases.iter().any(|n| n.ends_with(&format!(", b = {k})"))),
                "{f} b = {k}"
            );
        }
        assert!(
            cases.iter().any(|n| n.ends_with(", b >= 32)")),
            "{f} b >= 32"
        );
    }
    assert!(
        !names.iter().any(|n| n.contains("int reading (bvshl w32)")),
        "a 32-bit bvshl is never claimed whole"
    );
    // the claims: each step's arrival implies the next level; the exit's
    // arrival is excluded (one back edge)
    let claim = |l: &Certificate| {
        l.query
            .lines()
            .rev()
            .find(|x| x.starts_with("(assert (not "))
            .unwrap_or_default()
            .to_string()
    };
    for l in c.lemmas.iter().filter(|l| l.name.contains("by steps")) {
        let got = claim(l);
        match l.name.ends_with("the exit)") {
            true => {
                assert!(
                    got.starts_with("(assert (not (and true (not i"),
                    "{}: {got}",
                    l.name
                );
                assert_eq!(got.matches("(not i").count(), 1, "{}: {got}", l.name);
            }
            false => {
                assert!(
                    got.starts_with("(assert (not (and true (=> i"),
                    "{}: {got}",
                    l.name
                );
                assert_eq!(got.matches("(=> i").count(), 1, "{}: {got}", l.name);
            }
        }
    }
    // the same text on every build: the cache keys on it
    let again = steps_with(&f, &u, &LEVELS);
    let texts = |c: &Certificate| c.lemmas.iter().map(|l| l.query.clone()).collect::<Vec<_>>();
    assert_eq!(
        texts(&c),
        texts(&again),
        "the facts' text differs between builds"
    );
    // near misses refused: `x` a value the loop defines (the quotient), a
    // level at the width of `g`
    let Some(Steps::Newton { g, .. }) = &u.steps else {
        panic!("steps")
    };
    match lift_steps::facts(&f, &u.block, g, "_22", &LEVELS) {
        Err(e) => assert!(e.contains("%_22 is defined in the loop"), "{e}"),
        Ok(_) => panic!("x defined in the loop: not refused"),
    }
    let wide = [Some(2), Some(5), Some(11), Some(32), None];
    match lift_steps::facts(&f, &u.block, g, "x", &wide) {
        Err(e) => assert!(e.contains("not below the width 32"), "{e}"),
        Ok(_) => panic!("a level at the width: not refused"),
    }
    // every free word of a step is a 32-bit word: g and x below 2^32
    for l in c
        .lemmas
        .iter()
        .filter(|l| l.name.contains("by steps") && !l.name.contains("the entry"))
    {
        let frees = l.query.matches("(< i1 4294967296)").count()
            + l.query.matches("(< i2 4294967296)").count();
        assert_eq!(
            frees, 4,
            "{}: g and x are 32-bit words in both checks",
            l.name
        );
    }
}

/// Every reading lemma at 8, 16 and 32 bits proves (a shift by each of
/// its amounts, as `llvm_int::lemmas` splits it).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_reading_lemma_proves() {
    let z3 = z3();
    let fs = [
        "bvadd",
        "bvsub",
        "bvmul",
        "bvudiv",
        "bvurem",
        "bvshl",
        "bvlshr",
        "bvult",
        "bvule",
        "bvugt",
        "bvuge",
        "bvslt",
        "bvsle",
        "bvsgt",
        "bvsge",
        "=",
        "bvor 4",
        "bvand 6",
        "extract 0 0",
        "zero_extend 8",
        "concat 8",
    ];
    for w in [8u32, 16, 32] {
        for f in fs {
            for (case, decl, neg) in llvm_int::lemmas(f, w).unwrap_or_else(|| panic!("{f}")) {
                let q = format!("{decl}(check-sat)\n(reset)\n{decl}(assert {neg})\n(check-sat)\n");
                let c = Certificate {
                    claim: Claim::LiftBound,
                    name: format!("reading {f} w{w} {case}"),
                    query: q,
                    inputs: vec!["a".into(), "b".into()],
                    lemmas: Vec::new(),
                    refine: None,
                };
                let v = cert::prove(&z3, &c).expect("ran");
                assert_eq!(v.outcome, Outcome::Proved, "{}", c.name);
            }
        }
    }
}

/// `isqrt_newton`'s bound proves by its steps: each fact and lemma, with
/// no fallback.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_newton_bound_proves_by_its_steps() {
    let (f, u) = fixture();
    let c = steps_with(&f, &u, &LEVELS);
    for l in &c.lemmas {
        assert_eq!(
            cert::prove(&z3(), l).expect("ran").outcome,
            Outcome::Proved,
            "{}",
            l.name
        );
    }
    assert_eq!(
        cert::prove(&z3(), &c).expect("ran").outcome,
        Outcome::Proved
    );
}

/// A wrong level fails its own fact, and the others prove: so no fact can
/// be left out. The entry (a first level of 23), a middle step (5 to 12: entry 3 has level 11 on some input, #241),
/// and the exit (4 levels, a bound one too small).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_level_fails_its_own_fact() {
    let (f, u) = fixture();
    let cases: [(&[Option<u32>], &str); 3] = [
        (&[Some(23), None, None, None, None], "the entry"),
        (&[Some(2), Some(5), Some(12), Some(23), None], "step 2"),
        (&[Some(2), Some(5), Some(11), Some(23)], "the exit"),
    ];
    for (levels, fails) in cases {
        let c = steps_with(&f, &u, levels);
        for l in &c.lemmas {
            let v = cert::prove(&z3(), l).expect("ran").outcome;
            match l.name.ends_with(&format!("(by steps: {fails})")) {
                true => assert!(matches!(v, Outcome::Refuted(_)), "{}: {v:?}", l.name),
                false => assert_eq!(v, Outcome::Proved, "{} ({fails} wrong)", l.name),
            }
        }
        // not proved: the fallback's verdict (vacuous here)
        assert_eq!(
            cert::prove(&z3(), &c).expect("ran").outcome,
            Outcome::Vacuous,
            "{fails}"
        );
    }
}
