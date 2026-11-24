//! The countdown form of an erased slice loop (#787,
//! `recant_lift::inplace`, `recant_smt::lift_loop_down`) on RV32IM's
//! `kernels::crc32::checksum` at cap 43: `rem ^= len` before the loop,
//! `from i == 0 do rem -= 1; U loop skip until rem == 0`, and the header's
//! `Holds::Left(len)` at `rem`. Tier 1: the lifter emits it for the erased
//! slice loop only (a slice loop that is not erased, `checksum` with a
//! second loop after it, and the words-only loops `ops_loops`,
//! `qr_rounds_a` and `suite::arith::gcd` keep the counter `k`);
//! `lift-struct` takes it and refuses each near miss by name (`rem ^= len
//! + 1`, `rem -= 2`, `until rem == 1`, `from rem == 0`, `rem` written
//! again in the body, a `Left` stated elsewhere, of another value or not
//! at all, a `Count` stated at the counter).
//! Tier 3: Z3 proves the countdown lemma and `lift-sim`, refutes the
//! lemma stepping by 2, and refutes `lift-sim` on the first three near
//! misses (the fourth has no loop top for `lift-sim`).

use crate::lift_loop_crc::{CHECKSUM, KERNELS, around, both, mutant, two_loops, var_at, var_named};
use crate::support::{prove, z3};
use recant_lift::relation::Holds;
use recant_lift::walk::{Role, update};
use recant_lift::{Lifted, ops};
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir::Func;
use recant_smt::{lift_erase_loop, lift_struct, sim_lift};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
const OPS_LOOPS: &str = "7kernels9ops_loops(";
const QR_ROUNDS_A: &str = "7kernels11qr_rounds_a(";
const GCD: &str = "5suite5arith3gcd(";

/// The countdown's statement before the loop (the loop at `at`).
fn pre(s: &mut [Stmt], at: usize) -> &mut Stmt {
    let rem = |s: &Stmt| matches!(&s.kind, StmtKind::Update { x, .. } if x.text.contains("_rem_"));
    let i = (0..at).rev().find(|i| rem(&s[*i])).expect("`rem ^= len`");
    &mut s[i]
}

/// The first loop of `stmts`, at any depth.
fn first_loop(stmts: &[Stmt]) -> Option<&Stmt> {
    stmts.iter().find_map(|s| match &s.kind {
        StmtKind::Loop { .. } => Some(s),
        StmtKind::If { t, f, .. } => first_loop(t).or_else(|| first_loop(f)),
        _ => None,
    })
}

/// The entry assertion's variable and the first statement of `l`'s first
/// loop (its form: spans aside).
fn entry(l: &Lifted) -> (String, StmtKind) {
    let s = first_loop(&l.program.procs[0].body).expect("a loop");
    let StmtKind::Loop { a, b, .. } = &s.kind else {
        unreachable!()
    };
    let ExprKind::Bin(BinOp::Eq, x, _) = &a.kind else {
        panic!("{a:?}")
    };
    let ExprKind::Var(k) = &x.kind else {
        panic!("{x:?}")
    };
    (k.text.clone(), b[0].kind.clone())
}

fn eq0(v: &str) -> Expr {
    ops::bin(BinOp::Eq, ops::var(v), ops::lit(0))
}

/// `l` lowered again after its program changed.
fn lowered(mut l: Lifted) -> Lifted {
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

fn refused(f: &Func, l: &Lifted, what: &str, want: &str) {
    let e = lift_struct::check(f, l).expect_err(what);
    assert!(e.contains(want), "{what}: want {want:?}, got {e:?}");
}

/// The four near misses of the form, each with the refusal it gets.
fn near_misses(l: &Lifted) -> Vec<(&'static str, Lifted, &'static str)> {
    let rem = var_named(l, "_rem_");
    let i = var_named(l, "i_sroa");
    vec![
        (
            "rem ^= len + 1",
            around(l, |s, at| {
                let len = ops::bin(BinOp::Add, ops::var("in0_data_1"), ops::lit(1));
                *pre(s, at) = update(UpdateOp::Xor, &rem, len);
            }),
            "the countdown is not a fresh ancilla set to the slice's length",
        ),
        (
            "rem -= 2",
            mutant(l, |b| b[0] = update(UpdateOp::Sub, &rem, ops::lit(2))),
            "the countdown does not step by 1 first",
        ),
        (
            "until rem == 1",
            around(l, |s, at| {
                let StmtKind::Loop { c, .. } = &mut s[at].kind else {
                    unreachable!()
                };
                *c = ops::bin(BinOp::Eq, ops::var(&rem), ops::lit(1));
            }),
            "the exit test is not `rem == 0`",
        ),
        (
            "from rem == 0",
            around(l, |s, at| {
                let StmtKind::Loop { a, .. } = &mut s[at].kind else {
                    unreachable!()
                };
                assert_eq!(a.kind, eq0(&i).kind);
                *a = eq0(&rem);
            }),
            "the entry assertion is not `i == 0` of the slice's counter phi",
        ),
    ]
}

#[test]
fn the_erased_slice_loop_counts_down_and_passes_the_structural_check() {
    let (f, l) = both(KERNELS, CHECKSUM);
    assert!(l.erased);
    let (rem, i) = (var_named(&l, "_rem_"), var_named(&l, "i_sroa"));
    // `from i == 0 do rem -= 1; …`, `i` the counter phi's ancilla
    let down = update(UpdateOp::Sub, &rem, ops::lit(1)).kind;
    assert_eq!(entry(&l), (i.clone(), down));
    assert!(!l.roles.contains(&Role::Counter), "{:?}", l.roles);
    assert_eq!(l.stats.counters, 0);
    let h = &l.headers[0];
    assert_eq!(h.counter, var_at(&l, "i_sroa"));
    assert_eq!(h.holds[h.counter], Holds::Value("i.sroa.0.0.i".into()));
    assert_eq!(h.holds[var_at(&l, "_rem_")], Holds::Left("data.1".into()));
    assert!(!h.holds.contains(&Holds::Count));
    let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<&str> = found.lemmas.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"lift-rule countdown loop exit, slice length, step 1"),
        "{names:?}"
    );
    sim_lift::lift(&f, &l, "checksum").expect("lift-sim");
}

#[test]
fn near_misses_of_the_countdown_are_refused() {
    let (f, l) = both(KERNELS, CHECKSUM);
    for (what, m, want) in near_misses(&l) {
        refused(&f, &m, what, want);
    }
    let rem = var_named(&l, "_rem_");
    // `rem` written again in the body
    let m = mutant(&l, |b| b.push(update(UpdateOp::Add, &rem, ops::lit(0))));
    refused(
        &f,
        &m,
        "rem written again",
        "the loop writes the countdown again",
    );
    // `Left` stated at another variable, or with another length; `Count`
    // stated at the counter
    let (r, t) = (var_at(&l, "_rem_"), var_at(&l, "crc_t"));
    let mut m = l.clone();
    m.headers[0].holds[t] = m.headers[0].holds[r].clone();
    refused(&f, &m, "Left elsewhere", "as Left(\"data.1\")");
    let mut m = l.clone();
    m.headers[0].holds[r] = Holds::Any;
    refused(&f, &m, "Left not stated", "does not state the countdown");
    let mut m = l.clone();
    m.headers[0].holds[r] = Holds::Left("data.0".into());
    refused(&f, &m, "Left of another value", "as Left(\"data.0\")");
    let mut m = l.clone();
    let c = m.headers[0].counter;
    m.headers[0].holds[c] = Holds::Count;
    refused(&f, &m, "Count at the counter", "as Count");
}

#[test]
fn a_slice_loop_that_is_not_erased_and_words_only_loops_keep_the_counter() {
    let ir = two_loops();
    let (f, l) = both(&ir, CHECKSUM);
    let mut lifts = vec![("two loops", l.clone())];
    lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    for (ir, at) in [(KERNELS, OPS_LOOPS), (KERNELS, QR_ROUNDS_A), (SUITE, GCD)] {
        let s = crate::lift_loop_crc::sym(ir, at);
        lifts.push((
            at,
            recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("{e}")),
        ));
    }
    for (at, l) in lifts {
        assert!(!l.roles.contains(&Role::Down), "{at}: {:?}", l.roles);
        assert!(
            l.headers
                .iter()
                .all(|h| !h.holds.iter().any(|x| matches!(x, Holds::Left(_))))
        );
        if let Some(s) = first_loop(&l.program.procs[0].body) {
            let (k, first) = entry(&l);
            // the roles are the ancillas', after the inputs and outputs
            let off = l.program.vars.len() - l.roles.len();
            let role = l
                .program
                .vars
                .iter()
                .position(|v| v.text == k)
                .map(|i| l.roles[i - off]);
            assert_eq!(role, Some(Role::Counter), "{at}: {s:?}");
            assert_eq!(first, update(UpdateOp::Add, &k, ops::lit(1)).kind, "{at}");
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_countdown_is_proved_and_its_near_misses_refuted() {
    let z3 = z3();
    let verdict = |c: &recant_smt::cert::Certificate| {
        let v = prove(&z3, c).expect("z3");
        println!(
            "{}: {:?} rlimit {} in {:.2}s",
            c.name, v.outcome, v.rlimit, v.secs
        );
        v.outcome
    };
    assert_eq!(
        verdict(&lift_erase_loop::down_lemma(1).expect("lemma")),
        Outcome::Proved
    );
    let two = lift_erase_loop::down_lemma(2).expect("lemma");
    assert!(matches!(verdict(&two), Outcome::Refuted(_)));
    let (f, l) = both(KERNELS, CHECKSUM);
    let c = sim_lift::lift(&f, &l, "checksum countdown").expect("lift-sim");
    assert_eq!(verdict(&c), Outcome::Proved);
    for (what, m, _) in near_misses(&l) {
        let m = lowered(m);
        match sim_lift::lift(&f, &m, what) {
            Ok(c) => assert!(matches!(verdict(&c), Outcome::Refuted(_)), "{what}"),
            // `from rem == 0`: no loop top counts with the counter
            Err(e) => assert!(
                what == "from rem == 0" && e.to_string().contains("no loop top"),
                "{what}: {e}"
            ),
        }
    }
}
