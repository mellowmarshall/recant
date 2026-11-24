//! The closed-form erase (#762, `recant_smt::lift_struct_erase`,
//! `recant_smt::lift_erase_loop`, the erased mode of `recant_smt::sim_lift`)
//! on RV32IM's real loops: `kernels::crc32::checksum` at cap 43 (a slice
//! counter, one branch) and `suite::checksum::crc32c_word` (a counter to
//! 32). Tier 1: `lift-struct` takes both with the loop-exit lemma, and
//! refuses each near miss by name (a wrong erase constant, a missing erase,
//! an input written, a branch on another condition or after a write to its
//! variable, a masked erase with another constant, an ancilla left not 0,
//! a store-through wrapper forged around an erased program). Tier 3: Z3
//! proves both loop-exit lemmas and refutes their off-by-one near misses,
//! proves `lift-sim` on both, and refutes `lift-sim` of a wrong erase
//! constant, a changed input and an ancilla left not 0.

use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::lift_erase_loop::{self, Form};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind, UpdateOp};

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
const WORD: &str = "5suite8checksum11crc32c_word(";
const CHECKSUM: &str = "7kernels5crc328checksum(";
const CAP: u32 = 43;

fn sym(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .unwrap_or_else(|| panic!("{at}"));
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// The checker's reading and the lift of function `at` of `ir`.
fn both(ir: &str, at: &str) -> (Func, Lifted) {
    let caps: &[(&str, u32)] = match at == CHECKSUM {
        true => &[("data.0", CAP)],
        false => &[],
    };
    let s = sym(ir, at);
    let f = llvm_ir::read_with(ir, &s, caps).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift_with(ir, &s, caps).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// The index of the copy into `out` in `l`'s main.
fn copy_at(body: &[Stmt]) -> usize {
    body.iter()
        .position(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == "out"))
        .expect("the copy")
}

/// `l` with its erase half changed by `with` (the module lowered again).
fn mutant(l: &Lifted, with: impl FnOnce(&mut Vec<Stmt>)) -> Lifted {
    let mut m = l.clone();
    let body = &mut m.program.procs[0].body;
    let at = copy_at(body) + 1;
    let mut erase = body.split_off(at);
    with(&mut erase);
    body.extend(erase);
    m.module = recant_mir::lower::lower(&m.program).expect("lowers");
    m
}

/// The erase statement of `x` in `stmts` (at any depth).
fn erase_of<'s>(stmts: &'s mut [Stmt], x: &str) -> &'s mut Stmt {
    fn find<'s>(stmts: &'s mut [Stmt], x: &str) -> Option<&'s mut Stmt> {
        for s in stmts {
            let hit = matches!(&s.kind, StmtKind::Update { x: y, .. } if y.text == x);
            if hit {
                return Some(s);
            }
            if let StmtKind::If { t, f, .. } = &mut s.kind {
                if let Some(s) = find(t, x) {
                    return Some(s);
                }
                if let Some(s) = find(f, x) {
                    return Some(s);
                }
            }
        }
        None
    }
    find(stmts, x).unwrap_or_else(|| panic!("no erase of {x}"))
}

fn var(l: &Lifted, prefix: &str) -> String {
    l.program
        .vars
        .iter()
        .find(|v| v.text.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix}"))
        .text
        .clone()
}

fn lit(e: &mut Expr) -> &mut u32 {
    match &mut e.kind {
        ExprKind::Lit(v) => v,
        _ => panic!("not a literal"),
    }
}

#[test]
fn both_crc_loops_are_erased_and_pass_the_structural_check() {
    for (ir, at) in [(SUITE, WORD), (KERNELS, CHECKSUM)] {
        let (f, l) = both(ir, at);
        assert!(l.erased, "{at}");
        let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{at}: {e}"));
        let exits: Vec<&str> = found
            .lemmas
            .iter()
            .filter(|c| c.name.starts_with("lift-rule erase loop exit"))
            .map(|c| c.name.as_str())
            .collect();
        let want = match at == WORD {
            true => "lift-rule erase loop exit, counter from 0 to 32, 32 passes",
            false => "lift-rule erase loop exit, slice length, step 1",
        };
        assert_eq!(exits, [want], "{at}");
    }
}

#[test]
fn near_misses_of_the_erase_half_are_refused() {
    let refused = |f: &Func, l: &Lifted, want: &str| {
        let e = lift_struct::check(f, l).expect_err(want);
        assert!(e.contains(want), "want {want:?}, got {e:?}");
    };
    // crc32c_word: a wrong erase constant of the counter (`k -= 31`) and of
    // the counter phi, an erase missing, an input written, an ancilla
    // written after its erase
    let (f, l) = both(SUITE, WORD);
    for prefix in ["t3_k", "t2_iter"] {
        let k = var(&l, prefix);
        let bad = mutant(&l, |e| match &mut erase_of(e, &k).kind {
            StmtKind::Update { e, .. } => *lit(e) = 31,
            _ => unreachable!(),
        });
        refused(&f, &bad, &format!("the erase half leaves `{k}` not 0"));
    }
    let crc = var(&l, "t1_crc");
    let bad = mutant(&l, |e| {
        e.retain(|s| !matches!(&s.kind, StmtKind::Update { x, .. } if x.text == crc))
    });
    refused(&f, &bad, &format!("the erase half leaves `{crc}` not 0"));
    let bad = mutant(&l, |e| {
        e.push(recant_lift::walk::update(
            UpdateOp::Add,
            "in0_crc1",
            recant_lift::ops::lit(1),
        ))
    });
    refused(&f, &bad, "`in0_crc1`, an input, is written");
    let t4 = var(&l, "t4_crc_t");
    let bad = mutant(&l, |e| {
        e.push(recant_lift::walk::update(
            UpdateOp::Xor,
            &t4,
            recant_lift::ops::lit(5),
        ))
    });
    refused(&f, &bad, &format!("the erase half leaves `{t4}` not 0"));
    // crc32::checksum: the erase's `if` on another expression of the same
    // condition, and a loop in the erase half
    let (f, l) = both(KERNELS, CHECKSUM);
    let bad = mutant(&l, |e| {
        let StmtKind::If { c, d, .. } = &mut e[0].kind else {
            panic!("the erase's if");
        };
        let same = recant_lift::ops::bin(
            recant_syntax::ast::BinOp::Eq,
            recant_lift::ops::var("in0_data_1"),
            recant_lift::ops::lit(0),
        );
        (*c, *d) = (same.clone(), same);
    });
    refused(
        &f,
        &bad,
        "the erase half branches on a condition the compute half did not",
    );
    // the same condition after a write to the variable it reads (the
    // snapshot rule), and the masked erase of the state word with another `K`
    let t0 = var(&l, "t0_");
    let bad = mutant(&l, |e| {
        let again = recant_lift::ops::bin(
            recant_syntax::ast::BinOp::Eq,
            recant_lift::ops::var("in0_data_1"),
            recant_lift::ops::lit(0),
        );
        for _ in 0..2 {
            e.insert(
                0,
                recant_lift::walk::update(UpdateOp::Xor, &t0, again.clone()),
            );
        }
    });
    refused(
        &f,
        &bad,
        "the erase half branches on a condition the compute half did not",
    );
    let state = var(&l, "t3_init");
    let bad = mutant(&l, |e| match &mut erase_of(e, &state).kind {
        StmtKind::Update { e, .. } => match &mut e.kind {
            ExprKind::Bin(_, _, k) => *lit(k) = 0xffff_fffe,
            _ => panic!("not `out ^ K`"),
        },
        _ => unreachable!(),
    });
    refused(&f, &bad, &format!("the erase half leaves `{state}` not 0"));
    // a store-through wrapper is never taken for an erased program
    let (cf, cl) = {
        let s = sym(KERNELS, "7kernels8chacha206rounds(");
        let f = llvm_ir::read_with(KERNELS, &s, &[]).expect("reads");
        (f, recant_lift::lift_copy(KERNELS, &s).expect("lifts"))
    };
    lift_mem::wrapper(&cf, &cl, "rounds").expect("store-through lift-mem");
    let mut forged = cl.clone();
    forged.erased = true;
    let e = lift_mem::wrapper(&cf, &forged, "rounds").expect_err("forged");
    assert!(
        e.to_string().contains("nor a valid store-through wrapper"),
        "{e}"
    );
}

fn verdict(z3: &recant_smt::solver::Z3, c: &Certificate) -> Outcome {
    let v = prove(z3, c).expect("z3");
    println!(
        "{}: {:?} rlimit {} in {:.2}s",
        c.name, v.outcome, v.rlimit, v.secs
    );
    v.outcome
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_exit_lemmas_and_lift_sim_are_proved_and_their_near_misses_refuted() {
    let z3 = z3();
    let slice = Form::SliceLen {
        phi: "i".into(),
        len: "len".into(),
    };
    let counter = Form::Counter {
        phi: "i".into(),
        start: 0,
        end: 32,
        trips: 32,
    };
    for form in [&slice, &counter] {
        let c = lift_erase_loop::lemma(form).expect("lemma");
        assert_eq!(verdict(&z3, &c), Outcome::Proved, "{form:?}");
    }
    assert_eq!(
        verdict(
            &z3,
            &lift_erase_loop::counter_lemma(5, 37, 32).expect("lemma")
        ),
        Outcome::Proved
    );
    // off by one: 31 or 33 passes, a phi stepping by 2
    let near = [
        lift_erase_loop::counter_lemma(0, 32, 31),
        lift_erase_loop::counter_lemma(0, 32, 33),
        lift_erase_loop::slice_lemma(2),
    ];
    for c in near {
        let c = c.expect("lemma");
        assert!(
            matches!(verdict(&z3, &c), Outcome::Refuted(_)),
            "{}",
            c.name
        );
    }
    for (ir, at) in [(SUITE, WORD), (KERNELS, CHECKSUM)] {
        let (f, l) = both(ir, at);
        let c = sim_lift::lift(&f, &l, at).expect("lift-sim");
        assert_eq!(verdict(&z3, &c), Outcome::Proved, "{at}");
        for lem in lift_struct::check(&f, &l).expect("lift-struct").lemmas {
            assert_eq!(verdict(&z3, &lem), Outcome::Proved, "{at}: {}", lem.name);
        }
    }
    // a wrong erase constant (`k -= 31`): `lift-sim` refuted
    let (f, l) = both(SUITE, WORD);
    let k = var(&l, "t3_k");
    let bad = mutant(&l, |e| match &mut erase_of(e, &k).kind {
        StmtKind::Update { e, .. } => *lit(e) = 31,
        _ => unreachable!(),
    });
    let c = sim_lift::lift(&f, &bad, "k -= 31").expect("lift-sim");
    assert!(matches!(verdict(&z3, &c), Outcome::Refuted(_)));
    // an input changed, and an ancilla left not 0: `lift-sim` refuted
    let t4 = var(&l, "t4_crc_t");
    let input = mutant(&l, |e| {
        e.push(recant_lift::walk::update(
            UpdateOp::Add,
            "in0_crc1",
            recant_lift::ops::lit(1),
        ))
    });
    let left = mutant(&l, |e| {
        e.push(recant_lift::walk::update(
            UpdateOp::Xor,
            &t4,
            recant_lift::ops::lit(5),
        ))
    });
    for (what, bad) in [("input", input), ("ancilla", left)] {
        let c = sim_lift::lift(&f, &bad, what).expect("lift-sim");
        assert!(matches!(verdict(&z3, &c), Outcome::Refuted(_)), "{what}");
    }
}
