//! The structural lift check of loops (#180, `lift_loop`, `lift_marks`):
//! it accepts every lifted function with a loop (in place or unrolled) of
//! the suite, the kernels and the gaps fixture with no solver; it refuses
//! near misses of the counter, the relation, the back edge, the exit test,
//! the marks and the stops; and, with Z3, its lemmas prove, a wrong bound
//! is refuted by its bound lemma, and a wrong update is refuted.

use crate::proofs::prove_all;
use crate::support::{accepted, demangled, gaps_lifted, ir, lifted, z3};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_smt::cert::{self, Claim, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_rules::{self, Step};
use recant_smt::lift_struct::{Found, check};
use recant_smt::llvm_ir::{self, Arg, Func};
use recant_syntax::ast::{ExprKind, Stmt, StmtKind, UpdateOp};

/// Every lifted function with a loop: the suite's, the kernels' and the
/// gaps fixture's, read (not unrolled: the check unrolls by the
/// statement).
pub(crate) fn looped() -> Vec<(String, Func, Lifted)> {
    let keep = |l: &Lifted| !l.headers.is_empty() || !l.unrolled.is_empty();
    let mut out = Vec::new();
    for x in accepted() {
        if keep(&x.lifted) {
            out.push((
                format!("suite {}", x.algo.path),
                x.func.clone(),
                x.lifted.clone(),
            ));
        }
    }
    let smt_gated = llvm_ir::gate(ir::ir_host()).expect("gate");
    for (sym, l) in lifted() {
        if keep(&l) {
            let f = llvm_ir::read_gated(&smt_gated, &sym).expect("read");
            out.push((format!("lifted {}", demangled(&sym)), f, l));
        }
    }
    for (sym, f, l) in gaps_lifted() {
        if keep(&l) {
            out.push((format!("gaps {}", demangled(&sym)), f, l));
        }
    }
    out
}

/// Every lifted function with a loop, by name: one that stops lifting
/// fails the test.
const LOOPED: &[&str] = &[
    "suite suite::arith::gcd_euclid",
    "suite suite::arith::isqrt_newton",
    "suite suite::arith::gcd",
    "suite suite::arith::modexp16",
    "suite suite::arith::fix16_div",
    "suite suite::checksum::crc32c_word",
    "lifted kernels::qr_rounds_a",
    "lifted kernels::ops_join_loop",
    "lifted kernels::ops_loop",
    "lifted kernels::ops_loops",
    "gaps gaps::wrong_bound",
    "gaps gaps::panic_in_loop",
    "gaps gaps::shift_in_loop",
    "gaps gaps::ops_const_loop",
    "gaps gaps::ops_branch_loop",
    "gaps gaps::nested",
    "gaps gaps::ops_pow",
    "gaps gaps::ops_halve",
];

/// The function of `all` named `name`.
pub(super) fn one(all: &[(String, Func, Lifted)], name: &str) -> (Func, Lifted) {
    let (_, f, l) = all
        .iter()
        .find(|(n, _, _)| n == name)
        .unwrap_or_else(|| panic!("{name} lifts"));
    (f.clone(), l.clone())
}

#[test]
#[ignore = "tier2"]
fn tier2_every_lifted_loop_passes_the_structural_check() {
    let _budget = recant_meter_budgets::budget!();
    let all = looped();
    let found: Vec<Found> = all
        .iter()
        .map(|(n, f, l)| check(f, l).unwrap_or_else(|e| panic!("{n}: {e}")))
        .collect();
    let instances: usize = found.iter().map(|f| f.instances).sum();
    let mut lemmas: Vec<&str> = found
        .iter()
        .flat_map(|f| f.lemmas.iter().map(|c| c.query.as_str()))
        .collect();
    lemmas.sort_unstable();
    lemmas.dedup();
    let (inplace, unrolled) =
        all.iter()
            .fold((0, 0), |(a, b), (_, _, l)| match l.unrolled.is_empty() {
                true => (a + 1, b),
                false => (a, b + 1),
            });
    println!(
        "lift-loops: {} functions ({inplace} in place, {unrolled} unrolled), {instances} rule instances, {} distinct lemmas",
        all.len(),
        lemmas.len()
    );
    let names: Vec<&str> = all.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, LOOPED, "the functions with a loop that lift");
    assert_eq!((inplace, unrolled), (4, 14));
}

/// Apply `f` to each statement of `body`, nested ones included.
pub(super) fn each(body: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
    for st in body.iter_mut() {
        f(st);
        match &mut st.kind {
            StmtKind::If { t, f: e, .. } => {
                each(t, f);
                each(e, f);
            }
            StmtKind::Loop { b, r, .. } => {
                each(b, f);
                each(r, f);
            }
            _ => {}
        }
    }
}

/// `l` with its compute half changed by `change` (its uncompute half the
/// change inverted, the module lowered again), checked against `f`.
pub(super) fn changed(
    f: &Func,
    l: &Lifted,
    change: &mut dyn FnMut(&mut Stmt),
) -> Result<Found, String> {
    let mut bad = l.clone();
    let body = &mut bad.program.procs[0].body;
    let n = body.len() / 2;
    let mut c: Vec<_> = body[..n].to_vec();
    each(&mut c, change);
    assert_ne!(c[..], body[..n], "the change changed nothing");
    let out = body[n].clone();
    *body = c.clone();
    body.push(out);
    body.extend(inv(&c).expect("no burn"));
    bad.module = recant_mir::lower::lower(&bad.program).map_err(|d| format!("{d:?}"))?;
    check(f, &bad)
}

/// A loop's counter step (`k += 1`, its first statement) set to `k += 2`.
pub(super) fn by_two(st: &mut Stmt) {
    if let StmtKind::Loop { b, .. } = &mut st.kind
        && let Some(Stmt {
            kind: StmtKind::Update { e, .. },
            ..
        }) = b.first_mut()
    {
        *e = recant_lift::ops::lit(2);
    }
}

/// The in-place loops' near misses: the counter (M1b, M4 of #146), the
/// entry assertion, the back edge and the exit test.
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_in_place_loops_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let (f, l) = one(&looped(), "lifted kernels::ops_loop");
    crate::lift_loops_cases::check_in_place_near_misses(&f, &l);
}

/// The relation's near misses: M4 of #146 (the counter stated `Any`), a
/// second `Count`, a wrong `Value`, `Zero` for a written variable, a
/// wrong fact, a header for no loop.
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_the_stated_relation_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let all = looped();
    for name in ["lifted kernels::ops_loops", "gaps gaps::ops_branch_loop"] {
        let (f, l) = one(&all, name);
        crate::lift_loops_cases::check_stated_relation_near_misses(name, &f, &l);
    }
}

/// The unrolled loops' near misses: the statement one iteration short or
/// long (the stop within the unrolling, #156), a mark on a counter that
/// is not fresh or not the template, a stop that does not stop, a wrong
/// exit mapping.
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_unrolled_loops_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let (f, l) = one(&looped(), "gaps gaps::ops_const_loop");
    crate::lift_loops_cases::check_unrolled_near_misses(&f, &l);
}

/// With Z3: every lemma of the loops proves: the rule and update lemmas,
/// the mark and stop templates, and the bound of each unrolled function
/// (but `wrong_bound`'s, which is refuted below), and the division
/// chains' lemmas, 32-bit run-time ones included (#158).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_loop_lemma_proves() {
    let mut certs = Vec::new();
    for (n, f, l) in looped() {
        if n == "gaps gaps::wrong_bound" {
            continue;
        }
        certs.extend(check(&f, &l).unwrap_or_else(|e| panic!("{n}: {e}")).lemmas);
    }
    // the same query and lemmas once: a bound by steps has the same own
    // query as every other (#243), and its lemmas tell it apart
    let key = |c: &recant_smt::cert::Certificate| {
        let lemmas: Vec<&str> = c.lemmas.iter().map(|l| l.query.as_str()).collect();
        (c.query.clone(), lemmas.join("\n"))
    };
    certs.sort_by_key(key);
    certs.dedup_by(|a, b| key(a) == key(b));
    let bounds = certs.iter().filter(|c| c.claim == Claim::LiftBound).count();
    let t = std::time::Instant::now();
    let n = prove_all("lift-loops", &certs, &|_, _| String::new());
    println!(
        "lift-loops: {n} lemmas ({bounds} bounds) proved in {:.1} s",
        t.elapsed().as_secs_f64()
    );
    assert_eq!(n, certs.len());
}

/// With Z3: a wrong bound guess (`wrong_bound`, #156) is refuted by its
/// bound lemma, and an update with the wrong operator by its lemma.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_bound_and_a_wrong_update_are_refuted() {
    let z3 = z3();
    let all = looped();
    let (f, l) = one(&all, "gaps gaps::wrong_bound");
    let found = check(&f, &l).expect("structurally sound");
    let bound = found
        .lemmas
        .iter()
        .find(|c| c.claim == Claim::LiftBound)
        .expect("a bound lemma");
    let v = cert::prove(&z3, bound).expect("ran");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
    let (f, _) = one(&all, "lifted kernels::ops_loop");
    let i = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| lift_rules::matched(i).is_ok_and(|m| m.rule.name == "add"))
        .expect("an add");
    let m = lift_rules::matched(i).expect("matched");
    for (op, u, e) in [(UpdateOp::Sub, 0, 1), (UpdateOp::Xor, 0, 1)] {
        let c = lift_rules::update_lemma(i, &m, Step { op, u, e }).expect("built");
        let v = cert::prove(&z3, &c).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "add as {op:?}: {:?}",
            v.outcome
        );
    }
    // an 8-bit add in place (the check takes 32-bit updates only): its
    // 32-bit word passes 2^8
    let ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine noundef i8 @w8(i8 noundef %a, i8 noundef %b) unnamed_addr {\nstart:\n  %r = add i8 %a, %b\n  ret i8 %r\n}\n";
    let g = llvm_ir::read(ir, "w8").expect("read");
    let i = &g.blocks[0].insts[0];
    let m = lift_rules::matched(i).expect("matched");
    let step = Step {
        op: UpdateOp::Add,
        u: 0,
        e: 1,
    };
    let c = lift_rules::update_lemma(i, &m, step).expect("built");
    let v = cert::prove(&z3, &c).expect("ran");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "an 8-bit update: {:?}",
        v.outcome
    );
}

/// The local operands of `k`, to change.
pub(super) fn operands(k: &mut llvm_ir::Kind) -> Vec<&mut Arg> {
    use llvm_ir::Kind;
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::NoPanic { c, .. } | Kind::Load { idx: c, .. } => vec![c],
        Kind::Store { idx, val, .. } => vec![idx, val],
        Kind::Intrinsic(_, args) => args.iter_mut().map(|(a, _)| a).collect(),
        Kind::Call(_, args) => args.iter_mut().map(|(_, a)| a).collect(),
    }
}

/// The review's near misses of the in-place checks (#180): the reading
/// changed under a real lift (a later instruction reads the old version of
/// an updated value: the currency check and the update's current value; a
/// phi's back-edge value moved), and the program changed (a statement in
/// the return block, a self-update).
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_reads_and_back_edges_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let all = looped();
    crate::lift_loops_cases::check_reads_and_back_edges(&all);
}

/// `l`'s loop with counter `old` counting with `new` instead: the
/// statement `st` (its loop) and the stated header both moved, so only the
/// counter's freshness can refuse it.
pub(super) fn recount(l: &mut Lifted, st: &mut Stmt, old: &str, new: &str) {
    recount_stmt(st, new);
    let at = |v: &str| l.program.vars.iter().position(|x| x.text == v);
    let (o, n) = (at(old).expect("old"), at(new).expect("new"));
    for h in l.headers.iter_mut().filter(|h| h.counter == o) {
        h.counter = n;
        h.holds.swap(o, n);
        h.holds[o] = Holds::Zero;
    }
}

/// Loop statement `st` with its counter's entry test and step on `new`.
pub(super) fn recount_stmt(st: &mut Stmt, new: &str) {
    if let StmtKind::Loop { a, b, .. } = &mut st.kind {
        if let ExprKind::Bin(_, x, _) = &mut a.kind {
            **x = recant_lift::ops::var(new);
        }
        if let Some(Stmt {
            kind: StmtKind::Update { x, .. },
            ..
        }) = b.first_mut()
        {
            x.text = new.to_string();
        }
    }
}

/// The counter of loop statement `st`, if it is a loop.
pub(super) fn counter_of(st: &Stmt) -> Option<String> {
    match &st.kind {
        StmtKind::Loop { a, .. } => match &a.kind {
            ExprKind::Bin(_, x, _) => match &x.kind {
                ExprKind::Var(k) => Some(k.text.clone()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// `l` with the first top-level statement `pick` takes changed by
/// `change` (with `l`, to move the header too), and the uncompute half
/// the change inverted, checked against `f`.
pub(super) fn changed_with(
    f: &Func,
    l: &Lifted,
    pick: &dyn Fn(&[Stmt], usize) -> bool,
    change: &dyn Fn(&mut Lifted, &mut Vec<Stmt>, usize),
) -> Result<Found, String> {
    let mut bad = l.clone();
    let n = bad.program.procs[0].body.len() / 2;
    let mut c: Vec<_> = bad.program.procs[0].body[..n].to_vec();
    let i = (0..n)
        .find(|i| pick(&c, *i))
        .expect("a statement to change");
    change(&mut bad, &mut c, i);
    let body = &mut bad.program.procs[0].body;
    let out = body[n].clone();
    *body = c.clone();
    body.push(out);
    body.extend(inv(&c).expect("no burn"));
    bad.module = recant_mir::lower::lower(&bad.program).map_err(|d| format!("{d:?}"))?;
    check(f, &bad)
}

/// The review's near misses of freshness, joins and stops (#180): an
/// in-place counter and a mark's counter on an input (header moved too), a
/// branch condition into a written ancilla, a join's one-armed value stated
/// as held, an input stated 0, a stop on an input, a self-update.
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_freshness_joins_and_stops_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let all = looped();
    crate::lift_loops_cases::check_freshness_joins_and_stops(&all);
}

/// Near misses of a loop inside a loop (#198, `gaps::nested`): the
/// lifter's statements, the outer loop's first, then one per copy of the
/// inner loop, pass the structural check. Refused: the inner copies'
/// statements before the outer one's (the checker has no block `%bb4~0`
/// to unroll); an inner copy unrolled one iteration short (its last
/// iteration's top has no copy); two inner copies' relations swapped
/// (each names the values of the other copy); an inner iteration's header
/// stated as the outer loop's (the inner counter then reads as the outer
/// loop's, which the walk does not meet); an inner copy's mark on another
/// copy's counter (not fresh: it is 1 there).
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_nested_loops_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let (f, l) = one(&looped(), "gaps gaps::nested");
    crate::lift_rotations_cases::check_nested_near_misses(&f, &l);
}

/// Is `st` an in-place loop with a guarded rotation (its `r`, #198)?
pub(super) fn rotates(st: &Stmt) -> bool {
    matches!(&st.kind, StmtKind::Loop { r, .. } if !r.is_empty())
}

/// The labels of the blocks of `f` that jump to themselves.
pub(super) fn cycles(f: &Func) -> Vec<String> {
    f.blocks
        .iter()
        .filter(
            |b| matches!(&b.term, llvm_ir::Term::CondBr(_, t, e) if *t == b.label || *e == b.label),
        )
        .map(|b| b.label.clone())
        .collect()
}

/// `e` with each literal 1 made 2.
pub(super) fn two_for_one(e: &recant_syntax::ast::Expr) -> recant_syntax::ast::Expr {
    let mut e = e.clone();
    fn go(e: &mut recant_syntax::ast::Expr) {
        match &mut e.kind {
            ExprKind::Lit(v) if *v == 1 => *v = 2,
            ExprKind::Bin(_, a, b) => {
                go(a);
                go(b);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => go(a),
            _ => {}
        }
    }
    go(&mut e);
    e
}

/// `change` applied to the first rotating loop only.
pub(super) fn first(change: impl Fn(&mut Stmt)) -> impl FnMut(&mut Stmt) {
    let mut done = false;
    move |st: &mut Stmt| {
        if !done && rotates(st) {
            change(st);
            done = true;
        }
    }
}

/// The near misses of the in-place shift loops (#198), on `gcd`: its two
/// shift loops lift in place, as rotations under their even guards, one
/// of them inside each unrolled iteration of the outer loop.
#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_guarded_rotations_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let (f, l) = one(&looped(), "suite suite::arith::gcd");
    crate::lift_rotations_cases::check_guarded_rotations_near_misses(&f, &l);
}
