//! Stores at a run-time index in the `lift-sim` certificate (#423,
//! `recant_smt::sim_lift_mem`): the R-MIR memory against the reading's
//! own memory at each cut. The kernel (`huffman::count_lengths`), the
//! hand-written store forms, and a store before and after a loop (of
//! `u32` and of `u16` words) are certified. The near misses: the lifted
//! programs of `stores` changed (a store one word off, an exchange made an
//! MXOR, the shadow not filled, a copy out of the array, a word after a
//! poison store, a store past its array) are refuted, and so is a store
//! before a loop that never lands, which only the memory claim at the
//! loop's top sees: the segment from the top starts from one memory on
//! both sides, and the copies after the loop read it.

use crate::stores::{KERNEL, at_run_time, both_in, edited};
use crate::support::stores_ir::{branch_ir, looped_ir, poison_ir, put_ir, scoped_ir, update_ir};
use crate::support::{arrays_ir, prove, z3};
use recant_lift::Lifted;
use recant_mir::ir::Instr;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_split, sim_lift};
use recant_syntax::ast::{Expr, ExprKind, MemOp, Stmt, StmtKind};

/// The functions with a run-time store that `lift-sim` certifies: the
/// kernel, the store forms, and the loop forms.
fn certified() -> Vec<(String, (Func, Lifted))> {
    let mut all = vec![(KERNEL.to_string(), both_in(arrays_ir(), KERNEL))];
    for (n, ir) in [
        ("put", put_ir(7)),
        ("update", update_ir()),
        ("branch", branch_ir()),
        ("scoped", scoped_ir()),
        ("poison", poison_ir(true, false)),
        ("looped", looped_ir(false)),
        ("looped16", looped_ir(true)),
    ] {
        all.push((format!("stores::{n}"), both_in(&ir, "f")));
    }
    all
}

fn sim(f: &Func, l: &Lifted, what: &str) -> Certificate {
    sim_lift::lift(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}"))
}

/// `lift-sim` reads every function with a run-time store: the loop forms
/// have one loop top each, whose segment starts from a free memory.
#[test]
fn lift_sim_reads_run_time_stores() {
    for (name, (f, l)) in certified() {
        let c = sim(&f, &l, &name);
        let tops = usize::from(name.starts_with("stores::looped"));
        assert_eq!(l.headers.len(), tops, "{name}");
        assert!(
            c.query
                .contains("at the top of every loop both are one memory")
        );
    }
}

/// Refused by name: a copy out of the shadow made an exchange (it would
/// change the memory the uncompute half runs on, which no mirror block
/// sees), a store under the consuming contract (nothing gives the memory
/// back), and an exchange in a function that loads but never stores at a
/// run-time index (no memory relation for it at a cut). The mirror of
/// the kernel is cut into one piece per store, with every instruction.
#[test]
fn near_misses_of_stores_in_lift_sim_are_refused() {
    let refused = |f: &Func, l: &Lifted, want: &str| {
        let e = sim_lift::lift(f, l, "near miss").expect_err("refused");
        assert!(e.to_string().contains(want), "{want:?} not in {e}");
    };
    let (f, l) = both_in(&update_ir(), "f");
    let exch = edited(&l, |body| {
        for s in body.iter_mut() {
            if let StmtKind::Mem { op, e, .. } = &mut s.kind
                && matches!(e.kind, ExprKind::Lit(a) if a >= 16)
                && *op == MemOp::Xor
            {
                *op = MemOp::Exch;
            }
        }
    });
    refused(&f, &exch, "reads or writes an output outside its copy");
    let mut consume = l.clone();
    consume.contract = recant_lift::Contract::Consume;
    refused(
        &f,
        &consume,
        "a store at a run-time index under the consuming contract",
    );
    let table = "arrays::aes128::sub_bytes_table";
    let (g, t) = both_in(arrays_ir(), table);
    let swapped = edited(&t, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Xor)) {
            if let StmtKind::Mem { op, .. } = &mut s.kind {
                *op = MemOp::Exch;
            }
        }
    });
    sim_lift::lift(&g, &t, table).unwrap_or_else(|e| panic!("{e}"));
    refused(
        &g,
        &swapped,
        "exchanges a word with the data memory (EXCH) and stores at no run-time index",
    );
    // the kernel's one block, and its mirror, in 16 pieces of one store
    // each (the fill is in the first; the compute half ends with a store)
    let (_, k) = both_in(arrays_ir(), KERNEL);
    let h = lift_split::split(&k.module.main, &k.outputs).expect("halves");
    let (c, u, labels) = lift_split::pieces(&h).expect("an uncompute half");
    assert_eq!((c.blocks.len(), u.blocks.len(), labels.len()), (16, 16, 15));
    let exch = |b: &recant_mir::ir::Block| {
        let at = b.body.iter().filter(|i| matches!(i, Instr::Mem { op: recant_mir::ir::MemOp::Exch, addr, .. } if !matches!(addr, recant_mir::ir::Expr::Lit(_))));
        at.count()
    };
    assert!(c.blocks.iter().chain(&u.blocks).all(|b| exch(b) == 1));
    let n = |p: &recant_mir::ir::Proc| p.blocks.iter().map(|b| b.body.len()).sum::<usize>();
    assert_eq!(
        (n(&c), n(&u)),
        (n(&h.undone), n(h.uncompute.as_ref().expect("u")))
    );
}

/// `l` with each memory statement whose address is not a literal and
/// whose operation is `op` changed by `change`.
fn each(l: &Lifted, op: MemOp, change: impl Fn(&mut StmtKind)) -> Lifted {
    edited(l, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, op)) {
            change(&mut s.kind);
        }
    })
}

/// The near misses of `lift` (`stores`'s `near_misses_of_run_time_stores_are_refuted`)
/// against `lift-sim`, and a store before a loop that never lands.
fn near_misses() -> Vec<(&'static str, Func, Lifted)> {
    let mut out = Vec::new();
    let (_, put) = both_in(&put_ir(7), "f");
    let past = put_ir(7).replace(
        "  ret void\n",
        "  %m8 = or disjoint i32 %m, 8\n  %k8 = zext nneg i32 %m8 to i64\n  %p8 = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k8\n  store i32 0, ptr %p8, align 4\n  ret void\n",
    );
    out.push((
        "a store past its array",
        llvm_ir::read(&past, "f").expect("reads"),
        put,
    ));
    let (_, flagged) = both_in(&poison_ir(false, true), "f");
    let nuw = llvm_ir::read(&poison_ir(true, false), "f").expect("reads");
    out.push(("a word after a poison store", nuw, flagged));
    let (f, l) = both_in(&update_ir(), "f");
    let off = each(&l, MemOp::Exch, |k| {
        if let StmtKind::Mem { e, .. } = k {
            let x = std::mem::replace(
                e,
                Expr {
                    kind: ExprKind::Lit(1),
                    span: e.span,
                },
            );
            *e = recant_lift::ops::bin(recant_syntax::ast::BinOp::Add, x, recant_lift::ops::lit(1));
        }
    });
    out.push(("a store one word off", f.clone(), off));
    let mxor = each(&l, MemOp::Exch, |k| {
        if let StmtKind::Mem { op, .. } = k {
            *op = MemOp::Xor;
        }
    });
    out.push(("an exchange made an MXOR", f.clone(), mxor));
    let lit_exch = |s: &Stmt| matches!(&s.kind, StmtKind::Mem { op: MemOp::Exch, e, .. } if matches!(e.kind, ExprKind::Lit(_)));
    let unfilled = edited(&l, |body| body.retain(|s| !lit_exch(s)));
    out.push(("the shadow not filled", f.clone(), unfilled));
    let from_array = edited(&l, |body| {
        for s in body.iter_mut() {
            if let StmtKind::Mem {
                op: MemOp::Xor, e, ..
            } = &mut s.kind
                && let ExprKind::Lit(a) = &mut e.kind
                && *a >= 16
            {
                *a -= 16;
            }
        }
    });
    out.push(("a copy out of the array", f, from_array));
    // the first store (before the loop) never lands: its exchange and
    // its mirror in the uncompute half are dropped, so the R-MIR memory
    // at the loop's top is not the reading's
    let (f, l) = both_in(&looped_ir(false), "f");
    let first = |body: &mut Vec<Stmt>| {
        // the first store of the compute half, and its mirror, the last
        // exchange of the uncompute half
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        let (Some(c), Some(u)) = (at.first(), at.last()) else {
            panic!("no store")
        };
        assert!(c < u, "{at:?}");
        body.remove(*u);
        body.remove(*c);
    };
    out.push((
        "a store before a loop that never lands",
        f,
        edited(&l, first),
    ));
    out
}

/// Needs Z3 (scripts/smt/setup.sh): `lift-sim` certifies the kernel, the
/// store forms and the loop forms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_sim_store_certificates_are_proved() {
    let z3 = z3();
    for (name, (f, l)) in certified() {
        let c = sim(&f, &l, &name);
        let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{name}: {e}"));
        println!("{name} {:?}: {:?} rlimit {}", c.claim, v.outcome, v.rlimit);
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{name}: {:?}",
            v.outcome
        );
    }
}

/// Needs Z3 (scripts/smt/setup.sh): every near miss is refuted by
/// `lift-sim`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_stores_in_lift_sim_are_refuted() {
    let z3 = z3();
    for (what, f, l) in near_misses() {
        let c = sim(&f, &l, what);
        let v = prove(&z3, &c).expect("ran");
        println!("{what}: {:?} rlimit {}", v.outcome, v.rlimit);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
}
