//! The `rewrite` certificates (crate README, The rewrite certificate) of
//! the linear-region pass (`recant-opt`, issue #150) on the real
//! programs: every candidate the pass makes, kept or not, is proved
//! against the module it rewrites; every optimized program is proved
//! against its original, and its backend and inverter certificates still
//! prove. Near misses: a rewrite with one shift amount off by one is
//! refuted (and the interpreter confirms it), and a rewrite that changes
//! a block's head is refused. Needs Z3 (scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::support::opt_programs::{CANDIDATES, CHANGED_PROGRAMS, Real, real_programs};
use crate::support::z3;
use recant_mir::interp::run;
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Link, Module, ShiftOp, UpdateOp, Value};
use recant_mir::wf;
use recant_opt::pass::{optimize, optimize_with};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::rewrite_cert::rewrite;
use recant_smt::rmir::Target;
use recant_smt::{sim_backend, sim_invert};
use std::sync::Arc;

/// The blocks of `after` that differ from those of `before`, counted
/// here (not by the certificate).
fn differing(before: &Module, after: &Module) -> usize {
    let procs = |m: &Module| m.procs.iter().chain([&m.main]).cloned().collect::<Vec<_>>();
    procs(before)
        .iter()
        .zip(procs(after))
        .map(|(p, q)| {
            p.blocks
                .iter()
                .zip(&q.blocks)
                .filter(|(x, y)| x != y)
                .count()
        })
        .sum()
}

/// The rewrite certificates of `after` against `before`: one per block
/// that differs.
pub fn certs(before: &Module, after: &Module, name: &str) -> Vec<Certificate> {
    let (a, b) = (
        wf::check(before).expect("checked"),
        wf::check(after).expect("checked"),
    );
    let out = rewrite(&a, &b, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(
        out.len(),
        differing(before, after),
        "{name}: one certificate per changed block"
    );
    out
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_candidate_rewrite_is_proved() {
    let programs = real_programs();
    let per_prog = recant_smt::cert_par::each(&programs, |p| {
        let (mut pairs, mut k) = (Vec::new(), 0usize);
        optimize_with(&p.module, &mut |before, c| {
            k += 1;
            pairs.push((
                before.clone(),
                (*c.module).clone(),
                format!("{} c{k} {:?}", p.name, c.method),
            ));
        });
        (pairs, k)
    });
    let (mut pairs, mut candidates) = (Vec::new(), 0usize);
    for (ps, k) in per_prog {
        pairs.extend(ps);
        candidates += k;
    }
    let all: Vec<Certificate> =
        recant_smt::cert_par::each(&pairs, |(before, after, name)| certs(before, after, name))
            .into_iter()
            .flatten()
            .collect();
    prove_all("rewrite", &all, &|_, _| String::new());
    assert_eq!(candidates, CANDIDATES);
}

/// The real programs that `opt` changes, each with its optimized module.
pub fn changed_by(opt: &(dyn Fn(&Module) -> Module + Sync)) -> Vec<(Real, Module)> {
    let programs = real_programs();
    recant_smt::cert_par::each(&programs, |p| {
        let o = opt(&p.module);
        (o != p.module).then(|| (p.clone(), o))
    })
    .into_iter()
    .flatten()
    .collect()
}

/// The programs the linear-region pass changes.
fn changed() -> Vec<(Real, Module)> {
    changed_by(&|m| optimize(m).0)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_optimized_program_is_proved_against_its_original() {
    let ch = changed();
    assert_eq!(ch.len(), CHANGED_PROGRAMS);
    let all: Vec<Certificate> = ch
        .iter()
        .flat_map(|(p, o)| certs(&p.module, o, &format!("{} optimized", p.name)))
        .collect();
    prove_all("rewrite-whole", &all, &|_, _| String::new());
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn optimized_programs_keep_their_backend_and_inverter_certificates() {
    let ch = changed();
    assert_eq!(ch.len(), CHANGED_PROGRAMS);
    keep_their_certificates("optimized", &ch);
}

/// The `backend-sim`, `backend-back-sim` and `invert-sim` certificates of
/// the optimized programs `ch` (one of each per program, `invert-sim` per
/// procedure) all prove; their tests are named after `what`.
pub fn keep_their_certificates(what: &str, ch: &[(Real, Module)]) {
    let built = recant_smt::cert_par::each(ch, |(p, o)| {
        let c = wf::check(o).expect("checked");
        let compiled = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        let name = format!("{} {what}", p.name);
        let fwd =
            sim_backend::backend(&c, &compiled, &name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let back = sim_backend::backend_back(&c, &compiled, &name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let inv: Vec<Certificate> = (0..o.procs.len())
            .map(Target::Proc)
            .chain([Target::Main])
            .map(|t| {
                let w = format!("{name} {t:?}");
                sim_invert::invert(&c, t, &w).unwrap_or_else(|e| panic!("{w}: {e}"))
            })
            .collect();
        (fwd, back, inv)
    });
    let (mut fwd, mut back, mut inv) = (Vec::new(), Vec::new(), Vec::new());
    for (f, b, is) in built {
        fwd.push(f);
        back.push(b);
        inv.extend(is);
    }
    let none = |_: &Certificate, _: &[(String, recant_smt::model::Val)]| String::new();
    let test = |claim: &str| format!("{claim}-{what}");
    assert_eq!(prove_all(&test("backend-sim"), &fwd, &none), ch.len());
    assert_eq!(prove_all(&test("backend-back-sim"), &back, &none), ch.len());
    let procs: usize = ch.iter().map(|(_, o)| o.procs.len() + 1).sum();
    assert_eq!(prove_all(&test("invert-sim"), &inv, &none), procs);
}

/// The outcome of the one certificate of example `file`'s module changed
/// by `wrong`, against the module.
fn one_outcome(file: &str, wrong: impl FnOnce(&mut Module)) -> Outcome {
    let p = real_programs()
        .into_iter()
        .find(|p| p.name == file)
        .expect(file);
    let mut m = p.module.clone();
    wrong(&mut m);
    let cs = certs(&p.module, &m, &format!("{file} near miss"));
    assert_eq!(cs.len(), 1, "{file}: one changed block");
    cert::prove(&z3(), &cs[0]).expect("decided").outcome
}

/// Near misses of each part of the claim but the tail words, each on a
/// real program: a call given another word (`dot_product.rc main`, the
/// copy before `uncall dot` changed: the tail words are the call's, so
/// they stay equal), a negated conditional jump (`call_swap.rc p`), and a
/// change that is wrong only when a join is entered by its false label
/// (`call_swap.rc p`). Each is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_call_words_jumps_and_false_entries_are_refuted() {
    let call_word = one_outcome("dot_product.rc", |m| {
        for i in &mut Arc::make_mut(&mut m.main.blocks[0]).body {
            if let Instr::Update { e, .. } = i {
                *e = Expr::Bin(BinOp::Xor, Box::new(e.clone()), Box::new(Expr::Lit(1)));
            }
        }
    });
    let jump = one_outcome("call_swap.rc", |m| {
        let b = m.procs[0]
            .blocks
            .iter_mut()
            .map(Arc::make_mut)
            .find(|b| matches!(b.tail, Link::Fork(_)))
            .expect("the if");
        if let Link::Fork(f) = &mut b.tail {
            f.cond = Expr::Not(Box::new(f.cond.clone()));
        }
    });
    let false_entry = one_outcome("call_swap.rc", |m| {
        let b = m.procs[0]
            .blocks
            .iter_mut()
            .map(Arc::make_mut)
            .find(|b| matches!(b.head, Link::Fork(_)))
            .expect("the join");
        let Link::Fork(f) = &b.head else {
            unreachable!("found by its head")
        };
        let (x, y) = (f.values.at(0), f.values.at(1));
        // y ^= x ^ 12: no change exactly when x == 12, the true entry's assertion
        let fresh = Value(1000);
        b.body.push(Instr::Update {
            op: UpdateOp::Xor,
            dst: fresh,
            src: y,
            e: Expr::Bin(BinOp::Xor, Box::new(Expr::Val(x)), Box::new(Expr::Lit(12))),
        });
        if let Link::Ends(vs) = &mut b.tail {
            vs.edit(|l| l[1] = fresh);
        }
    });
    for (what, o) in [
        ("call word", call_word),
        ("jump", jump),
        ("false entry", false_entry),
    ] {
        assert!(matches!(o, Outcome::Refuted(_)), "{what}: {o:?}");
    }
}

/// A rewrite that changes a call's direction is refused
/// (`dot_product.rc main`: `uncall dot` made `call dot`).
#[test]
fn a_rewrite_that_changes_a_call_is_refused() {
    let p = real_programs()
        .into_iter()
        .find(|p| p.name == "dot_product.rc")
        .expect("the example");
    let mut m = p.module.clone();
    for i in &mut Arc::make_mut(&mut m.main.blocks[0]).body {
        if let Instr::Call { dir, .. } = i {
            *dir = Dir::Forward;
        }
    }
    let (a, b) = (
        wf::check(&p.module).expect("checked"),
        wf::check(&m).expect("checked"),
    );
    let e = rewrite(&a, &b, "call changed").expect_err("refused");
    assert!(e.to_string().contains("calls"), "{e}");
}

/// `m` with the first left shift in a `^=` of `main`, at an instruction
/// the pass wrote, one place further (`None`: the pass wrote no shift).
fn shift_off_by_one(original: &Module, m: &Module) -> Option<Module> {
    fn bump(e: &mut Expr) -> bool {
        match e {
            Expr::Shift(ShiftOp::Left, _, k) if *k < 31 => {
                *k += 1;
                true
            }
            Expr::Bin(_, a, b) => bump(a) || bump(b),
            Expr::Not(a) | Expr::Shift(_, a, _) => bump(a),
            _ => false,
        }
    }
    let mut out = m.clone();
    for (b, ob) in out
        .main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .zip(&original.main.blocks)
    {
        for i in b.body.iter_mut().filter(|i| !ob.body.contains(i)) {
            if let Instr::Update { e, .. } = i
                && bump(e)
            {
                return Some(out);
            }
        }
    }
    None
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_rewrite_with_a_wrong_shift_is_refuted() {
    let z3 = z3();
    // the first of these small kernels whose optimized program has a
    // shift the pass wrote (the quarter round's rotations are `rotl=`
    // updates in place since #258, with no shift to rewrite; since #751
    // the backend splits a disjoint-bit `|` itself, and of these only
    // `ops_unsigned` keeps a rewritten shift)
    const SMALL: [&str; 7] = [
        "lifted kernels::ops_unsigned",
        "lifted kernels::ops_sext",
        "lifted kernels::ops_branches",
        "lifted kernels::ops_narrow",
        "lifted kernels::ops_loop",
        "lifted kernels::ops_signed",
        "lifted kernels::ops_join_loop",
    ];
    let (p, wrong) = real_programs()
        .into_iter()
        .filter(|p| SMALL.contains(&p.name.as_str()))
        .find_map(|p| {
            let (o, _) = optimize(&p.module);
            shift_off_by_one(&p.module, &o).map(|w| (p, w))
        })
        .expect("a small kernel with a rewritten shift");
    let refuted = certs(&p.module, &wrong, "one shift off by one")
        .iter()
        .map(|c| cert::prove(&z3, c).expect("decided").outcome)
        .filter(|v| matches!(v, Outcome::Refuted(_)))
        .count();
    assert_eq!(refuted, 1, "the changed block is refuted");
    // the interpreter sees it too, on the program's own starts
    let (a, b) = (
        wf::check(&p.module).expect("checked"),
        wf::check(&wrong).expect("checked"),
    );
    let differs = p.starts.iter().any(|st| {
        let fuel = recant_lift::FUEL;
        run(&a, Dir::Forward, fuel, 0, st) != run(&b, Dir::Forward, fuel, 0, st)
    });
    assert!(differs, "the interpreter shows the wrong shift");
}

/// A rewrite that changes a block's head (here: the order of `begin`'s
/// values, which R-MIR's check allows) is refused: the certificate
/// compares bodies under one head only.
#[test]
fn a_rewrite_that_changes_a_head_is_refused() {
    let p = real_programs()
        .into_iter()
        .find(|p| p.name == "shift_rotate.rc")
        .expect("the example");
    let (o, _) = optimize(&p.module);
    let mut wrong = o.clone();
    let b = Arc::make_mut(&mut wrong.main.blocks[0]);
    if let recant_mir::ir::Link::Ends(vs) = &mut b.head {
        vs.edit(|l| l.swap(0, 1));
    }
    let (a, c) = (
        wf::check(&p.module).expect("checked"),
        wf::check(&wrong).expect("still well formed"),
    );
    let e = rewrite(&a, &c, "head changed").expect_err("refused");
    assert!(e.to_string().contains("head"), "{e}");
}

#[test]
fn park_rewrite_backward_checks_both_entry_assertions() {
    let parse_mod = |src: &str| {
        let p = recant_syntax::parse_checked(src).expect("parses");
        recant_mir::lower::lower(&p).expect("lowers")
    };
    let before =
        parse_mod("x\nprocedure main\n  parkz x; wakez x; if x then skip else skip fi 0\n");
    let after = parse_mod("x\nprocedure main\n  parkz x; wakez x; if 0 then skip else skip fi 0\n");
    let (a, b) = (
        wf::check(&before).expect("wf"),
        wf::check(&after).expect("wf"),
    );
    let cs = rewrite(&a, &b, "nullzero").expect("builds certs");
    let back = cs
        .iter()
        .find(|c| c.name.ends_with(" backward"))
        .expect("backward cert");
    assert!(
        back.query.contains("(define-fun g0 () Bool")
            && back.query.contains("(define-fun g1 () Bool"),
        "expected both entry assertions in backward cert:\n{}",
        back.query
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn park_rewrite_with_changed_tail_condition_is_refuted_backward() {
    let z3 = z3();
    let parse_mod = |src: &str| {
        let p = recant_syntax::parse_checked(src).expect("parses");
        recant_mir::lower::lower(&p).expect("lowers")
    };
    let before =
        parse_mod("x\nprocedure main\n  parkz x; wakez x; if x then skip else skip fi 0\n");
    let after = parse_mod("x\nprocedure main\n  parkz x; wakez x; if 0 then skip else skip fi 0\n");
    let (a, b) = (
        wf::check(&before).expect("wf"),
        wf::check(&after).expect("wf"),
    );
    let cs = rewrite(&a, &b, "nullzero").expect("builds certs");
    let back = cs
        .iter()
        .find(|c| c.name.ends_with(" backward"))
        .expect("backward cert");
    let v = cert::prove(&z3, back).expect("decided");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "expected backward refutation, got {:?}",
        v.outcome
    );
}

#[path = "rewrite_mem.rs"]
mod mem;
