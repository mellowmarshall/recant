//! Production `recant_workloads::q16::div` (#1224) in the independent
//! checker. Tier 1: both readers lower it to one text
//! (`wide128_arith::lowered`) on the whole crate at `debuginfo=0` and on
//! `q16.rs` alone at `debuginfo=0` and `2`, and on every semantic IR
//! mutant; the checker keeps a group of each new kind (`sdiv`, `sub` from
//! a constant, `icmp slt`, `icmp sge`); both readers refuse every near
//! miss by name; `lift-struct`, `backend-sim` and `backend-back-sim` are
//! deterministic, with zero backend fallbacks. The whole-run `lift` and
//! `lift-sim` run its four-word groups as their effect (#1227,
//! `recant_smt::rmir_wide`): 15 walks of 15 groups, 44 outputs, each walk
//! run as its effect (and undone, in `lift`), each certificate built
//! twice to the same text; no group of a semantic IR mutant, or of a lift
//! with a walk's statement changed, runs as its effect (the structural
//! check refuses them).
//!
//! Tier 3, live Z3 5.3.3 (`Cache::standard()`): `lift-struct` (every rule
//! lemma and every `lift-wide128` lemma it rests on, the `sdiv` group's
//! with its plan: **first**, **stage**, **zero**, **unique** with **ring**
//! and **bound**, **compose**, the four word chains and **signs**) proves
//! on the whole crate and on `q16.rs` alone at `debuginfo=2`, and so do
//! `backend-sim` and `backend-back-sim`; the long-division reading's pin
//! against `bvsdiv` proves at 3 bits a word; each semantic mutant is
//! refused by `lift-struct` against the real lifted program; each new
//! group with a field changed is refuted (an `sdiv` group in the plan
//! lemma that reads the broken line). The whole-run `lift` and `lift-sim`
//! prove at the attempt limit, each with the structural check's lemmas.
//! With the real lift's groups, a program with a walk's statement changed
//! (its code no longer the generator's, so it runs as its own code) and
//! one with the result's copy outside every group changed are refuted, and the
//! `lift` with one of its lemmas replaced by a refuted one is not proved.
//! `lift-mem` has no memory to cover (a pure scalar function).

#[path = "../../../recant-lift/tests/support/q16_div_ir.rs"]
pub(crate) mod q16_div_ir;

use crate::key_gen_ir;
use crate::support::z3;
use recant_ast::ast::{ExprKind, Stmt, StmtKind};
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
#[cfg(feature = "opt-in")]
use recant_smt::lift_wide128;
use recant_smt::llvm_ir::{self, Func};
#[cfg(feature = "opt-in")]
use recant_smt::llvm_wide128::Group;
use recant_smt::llvm_wide128::Op;
use recant_smt::rmir_div::Chains;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_struct, lift_wide128_div_plan, sim_lift, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn alone(dbg: u8) -> &'static str {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    match dbg {
        0 => q16_div_ir::standalone_dbg0(m, t),
        _ => q16_div_ir::standalone_dbg2(m, t),
    }
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn lowered(ir: &str, sym: &str) -> Vec<(usize, String)> {
    let a = recant_lift::wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|(n, e)| panic!("lifter lowered ({sym}) line {n}: {e}"));
    let b = recant_smt::llvm_wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|e| panic!("checker lowered ({sym}): {e}"));
    assert_eq!(a, b, "byte-for-byte wide128_arith::lowered parity ({sym})");
    a
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

/// `lift-struct`, `backend-sim`, `backend-back-sim`, the whole-run `lift`
/// and `lift-sim` of `q16::div`, each built twice to the same text, with
/// zero backend fallbacks.
fn certificates(f: &Func, l: &Lifted) -> Vec<(&'static str, Certificate)> {
    let checked = l.checked().expect("checked R-MIR");
    let pisa = recant_backend::compile(&checked).expect("compiles to PISA-T");
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&checked, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "zero backend fallbacks (backward: {back})"
        );
    }
    let build = |k: &str| match k {
        "lift-struct" => lift_struct::certificate(f, l, "q16::div").expect(k),
        "backend-sim" => sim_backend::backend(&checked, &pisa, "q16::div").expect(k),
        "backend-back-sim" => sim_backend::backend_back(&checked, &pisa, "q16::div").expect(k),
        "lift" => cert_lift::lift(f, &checked, &Io::of(l), "q16::div").expect(k),
        _ => sim_lift::lift(f, l, "q16::div").expect(k),
    };
    [
        "lift-struct",
        "backend-sim",
        "backend-back-sim",
        "lift",
        "lift-sim",
    ]
    .into_iter()
    .map(|k| {
        let c = build(k);
        same_cert(&c, &build(k));
        (k, c)
    })
    .collect()
}

#[test]
fn q16_div_readers_agree_refuse_near_misses_and_build_certificates() {
    let ir = ir();
    let sym = q16_div_ir::div(ir);
    let low = lowered(ir, &sym);
    assert!(
        !low.iter().any(|(_, l)| l.contains("i128")),
        "no i128 line left"
    );
    // the same instructions; `debuginfo=2` adds its debug records
    let code = |ls: &[(usize, String)]| {
        ls.iter()
            .filter(|(_, l)| !l.trim_start().starts_with("#dbg_"))
            .count()
    };
    for dbg in [0, 2] {
        let other = alone(dbg);
        let osym = q16_div_ir::div(other);
        assert_eq!(
            code(&lowered(other, &osym)),
            code(&low),
            "alone, debuginfo={dbg}"
        );
    }
    let (f, l) = both(ir, &sym);
    assert_eq!(f.rets, [8, 8, 32], "Result<i32, Q16Error> layout");
    let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
    for (kind, has) in [
        ("sdiv", ops.iter().any(|o| matches!(o, Op::Sdiv(_)))),
        ("sub_from", ops.iter().any(|o| matches!(o, Op::SubFrom(0)))),
        (
            "icmp slt",
            ops.iter()
                .any(|o| matches!(o, Op::Icmp(p, _) if p == "slt")),
        ),
        (
            "icmp sge",
            ops.iter()
                .any(|o| matches!(o, Op::Icmp(p, _) if p == "sge")),
        ),
        ("ashr 127", ops.iter().any(|o| matches!(o, Op::Ashr(127)))),
        ("mul_gen", ops.iter().any(|o| matches!(o, Op::MulGen(_)))),
    ] {
        assert!(has, "a {kind} group");
    }
    let c = lift_struct::certificate(&f, &l, "q16::div").expect("lift-struct");
    same_cert(
        &c,
        &lift_struct::certificate(&f, &l, "q16::div").expect("again"),
    );
    assert!(
        c.lemmas
            .iter()
            .any(|m| m.name == "lift-wide128 sdiv" && m.lemmas.len() == 10),
        "the sdiv lemma and its plan"
    );
    for m in q16_div_ir::mutants(ir) {
        let _ = lowered(&m.ir, &m.sym);
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        no_summary(&f_bad, &l, m.what);
    }
    groups_run_as_their_effect(&f, &l);
    no_summary(&f, &shifted(&l, "_q_i_i_e6"), "a walk's statement changed");
    for m in q16_div_ir::near_misses(ir) {
        let (lifter, checker) = match m.lowered {
            false => (
                recant_lift::lift(&m.ir, &m.read)
                    .expect_err(m.what)
                    .to_string(),
                llvm_ir::read(&m.ir, &m.read).expect_err(m.what),
            ),
            true => (
                recant_lift::wide128_arith::lowered(&m.ir, &m.read)
                    .expect_err(m.what)
                    .1,
                recant_smt::llvm_wide128_arith::lowered(&m.ir, &m.read).expect_err(m.what),
            ),
        };
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
        assert!(
            llvm_ir::read(&m.ir, &m.read).is_err(),
            "checker reads {}",
            m.what
        );
    }
}

/// The groups of `q16::div` are kept, and each walk runs as its effect in
/// `lift` (and is undone there) and in `lift-sim`.
fn groups_run_as_their_effect(f: &Func, l: &Lifted) {
    let checked = l.checked().expect("checked R-MIR");
    let d = Chains::of(f, l).expect("the groups");
    let w = d.wide().expect("four-word groups");
    assert_eq!(
        (d.len(), w.len(), w.outputs()),
        (0, 15, 44),
        "walks, outputs"
    );
    let lift = cert_lift::lift_with(f, &checked, &Io::of(l), "q16::div", Some(&d)).expect("lift");
    assert_eq!(
        (w.runs(), w.undone()),
        (15, 15),
        "lift: walks run and undone"
    );
    assert!(
        lift.query.contains(recant_smt::rmir_wide::MARK),
        "lift marked"
    );
    let d = Chains::of(f, l).expect("the groups");
    let sim = sim_lift::lift_with(f, l, "q16::div", Some(&d)).expect("lift-sim");
    let w = d.wide().expect("four-word groups");
    assert_eq!((w.runs(), w.undone()), (15, 0), "lift-sim: walks run");
    assert!(
        sim.query.contains(recant_smt::rmir_wide::MARK),
        "lift-sim marked"
    );
    same_cert(
        &lift,
        &cert_lift::lift(f, &checked, &Io::of(l), "q16::div").expect("again"),
    );
    same_cert(&sim, &sim_lift::lift(f, l, "q16::div").expect("again"));
    for c in [&lift, &sim] {
        let names: Vec<&str> = c.lemmas.iter().map(|m| m.name.as_str()).collect();
        assert!(
            names.contains(&"lift-wide128 sdiv"),
            "{}: the check's lemmas",
            c.name
        );
        let mut queries: Vec<&str> = c.lemmas.iter().map(|m| m.query.as_str()).collect();
        queries.sort_unstable();
        queries.dedup();
        assert_eq!(queries.len(), c.lemmas.len(), "{}: each lemma once", c.name);
    }
}

/// No group of a lift of `f` that the structural check refuses runs as
/// its effect: `l` has no chain and no group.
fn no_summary(f: &Func, l: &Lifted, what: &str) {
    assert!(Chains::of(f, l).is_none(), "{what}: a summary");
}

/// `l` with the shift of the first statement that updates a variable
/// named `..{var}` one more, its module lowered again.
pub(crate) fn shifted(l: &Lifted, var: &str) -> Lifted {
    changed(l, var, &|k| match k {
        ExprKind::Shift(_, _, n) => *n += 1,
        k => panic!("not a shift: {k:?}"),
    })
}

/// `l` with the first statement that updates a variable named `..{var}`
/// changed by `edit`, its module lowered again.
pub(crate) fn changed(l: &Lifted, var: &str, edit: &dyn Fn(&mut ExprKind)) -> Lifted {
    fn first(body: &mut [Stmt], var: &str, edit: &dyn Fn(&mut ExprKind)) -> bool {
        body.iter_mut().any(|s| match &mut s.kind {
            StmtKind::Update { x, e, .. } if x.text.ends_with(var) => {
                edit(&mut e.kind);
                true
            }
            StmtKind::If { t, f, .. } => first(t, var, edit) || first(f, var, edit),
            _ => false,
        })
    }
    let mut m = l.clone();
    let main = m.program.procs.last_mut().expect("main");
    assert!(first(&mut main.body, var, edit), "a statement of `{var}`");
    m.module = recant_mir::lower::lower(&m.program).expect("lowers");
    m
}

fn prove(c: &Certificate) -> cert::Verdict {
    cert::prove_in(&z3(), &Cache::standard(), c, solver::ATTEMPT_RLIMIT).expect("solver runs")
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16::div certificates and the reading's pin"]
fn q16_div_certificates_prove_with_z3() {
    let start = std::time::Instant::now();
    for (label, ir) in [
        ("whole crate, debuginfo=0", ir()),
        ("q16.rs, debuginfo=2", alone(2)),
    ] {
        let (f, l) = both(ir, &q16_div_ir::div(ir));
        for (kind, c) in certificates(&f, &l) {
            let v = prove(&c);
            println!(
                "q16::div ({label}) {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                c.query.len(),
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "q16::div ({label}) {kind}");
        }
    }
    let v = prove(&lift_wide128_div_plan::pin(3));
    println!(
        "the reading's pin at 3 bits a word: {:?} in {:.3} s",
        v.outcome, v.secs
    );
    assert_eq!(v.outcome, Outcome::Proved, "pin");
    println!(
        "q16::div: 10 certificates and the pin proved in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}

/// `f`'s first group that `pick` takes, with `change` made to it.
#[cfg(feature = "opt-in")]
fn bad(
    f: &Func,
    what: &str,
    pick: impl Fn(&Group) -> bool,
    change: impl Fn(&mut Group),
) -> (String, Group) {
    let mut g = f
        .wide
        .iter()
        .find(|g| pick(g))
        .unwrap_or_else(|| panic!("{what}"))
        .clone();
    change(&mut g);
    (what.to_string(), g)
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: extended q16::div mutant and group refutations"]
fn opt_in_q16_div_mutants_and_bad_groups_refute_with_z3() {
    let ir = ir();
    let (f, l) = both(ir, &q16_div_ir::div(ir));
    for m in q16_div_ir::mutants(ir) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let e = lift_struct::certificate(&f_bad, &l, m.what).expect_err(m.what);
        println!("semantic mutant `{}`: lift-struct refused ({e})", m.what);
    }
    let sdiv = |g: &Group| matches!(g.op, Op::Sdiv(_));
    let groups = [
        bad(&f, "sdiv: word 1 of |n| from word 2", sdiv, |g| {
            g.words[1].from = format!("{}.w2", g.operand)
        }),
        bad(
            &f,
            "sdiv: result word 0 negates quotient word 1",
            sdiv,
            |g| g.words[0].off = 1,
        ),
        bad(
            &f,
            "sub_from: word 1 drops its borrow",
            |g| matches!(g.op, Op::SubFrom(_)),
            |g| g.words[1].off = 0,
        ),
        bad(
            &f,
            "icmp slt: word 3 of the wrong first word",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "slt"),
            |g| g.words[3].from = format!("{}.w2", g.operand),
        ),
        bad(
            &f,
            "icmp sge: word 0 of the wrong first word",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "sge"),
            |g| g.words[0].from = format!("{}.w1", g.operand),
        ),
    ];
    for (what, g) in groups {
        let c = lift_wide128::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = prove(&c);
        println!(
            "bad group `{what}`: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        // the `sdiv` group's lemma rests on its plan: a broken group is
        // refuted in the plan lemma that reads the broken line
        let refuted = match &v.outcome {
            Outcome::Refuted(_) => true,
            Outcome::Unknown(m) => {
                m.starts_with("lemma lift-wide128 sdiv plan ") && m.contains(": Refuted(")
            }
            _ => false,
        };
        assert!(refuted, "{what}: {:?}", v.outcome);
    }
}

/// With the real lift's groups (`Chains::of` of the real lift), a program
/// whose walk has a statement changed runs that walk as its own code (its
/// code is not the generator's) and is refuted, and so is a program with
/// the result's copy outside every group changed; the real `lift` with its
/// `sub_from` group lemma replaced by a refuted one is not proved.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: extended q16::div summary refutations"]
fn opt_in_q16_div_summaries_refute_broken_walks_and_lemmas_with_z3() {
    let ir = ir();
    let (f, l) = both(ir, &q16_div_ir::div(ir));
    let refuted = |what: &str, v: &cert::Verdict| {
        println!(
            "{what}: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    };
    let broken = [
        ("a walk's shift one more", shifted(&l, "_q_i_i_e6")),
        (
            "the result's copy 0",
            changed(&l, "out2", &|k| *k = ExprKind::Lit(0)),
        ),
    ];
    for (what, bad) in broken {
        let checked = bad.checked().expect("checked R-MIR");
        let d = Chains::of(&f, &l).expect("the real lift's groups");
        let lift = cert_lift::lift_with(&f, &checked, &Io::of(&bad), what, Some(&d)).expect("lift");
        refuted(&format!("{what}: lift"), &prove(&lift));
        let d = Chains::of(&f, &l).expect("the real lift's groups");
        let sim = sim_lift::lift_with(&f, &bad, what, Some(&d)).expect("lift-sim");
        refuted(&format!("{what}: lift-sim"), &prove(&sim));
    }
    let checked = l.checked().expect("checked R-MIR");
    let mut lift = cert_lift::lift(&f, &checked, &Io::of(&l), "q16::div").expect("lift");
    let (_, good) = bad(&f, "sub_from", |g| matches!(g.op, Op::SubFrom(_)), |_| {});
    let (what, wrong) = bad(
        &f,
        "sub_from: word 1 drops its borrow",
        |g| matches!(g.op, Op::SubFrom(_)),
        |g| g.words[1].off = 0,
    );
    let good = lift_wide128::lemma(&good).expect("the group lemma");
    let at = lift
        .lemmas
        .iter()
        .position(|m| m.query == good.query)
        .expect("attached");
    lift.lemmas[at] = lift_wide128::lemma(&wrong).expect("the broken lemma");
    let v = prove(&lift);
    println!("lift with `{what}`: {:?} in {:.3} s", v.outcome, v.secs);
    assert!(
        matches!(&v.outcome, Outcome::Unknown(m) if m.contains("Refuted")),
        "{what}: {:?}",
        v.outcome
    );
}
