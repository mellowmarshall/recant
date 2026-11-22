//! Stores at a run-time index in the `lift-sim` certificate (#423,
//! `recant_smt::sim_lift_mem`): the R-MIR memory against the reading's
//! own memory at each cut. The kernel (`huffman::count_lengths`), the
//! hand-written store forms, and a store before and after a loop (of
//! `u32` and of `u16` words) are certified. The near misses: the lifted
//! programs of `stores` changed (a store one word off, an exchange made an
//! MXOR, the shadow not filled, a copy out of the array, a word after a
//! poison store, a store past its array) are refuted, and so is a store
//! before a loop that never lands, which only the memory claim at the
//! loop's entry sees: the segment from the top starts from one memory on
//! both sides, and the copies after the loop read it. A loop that
//! exchanges the stored word on each pass but the last (the review's near
//! miss, which runs wrong on the interpreter) is refuted too, which only
//! the memory claim at the loop's back edge sees: the pass that exits
//! makes no exchange.

use crate::stores::{KERNEL, at_run_time, both_in, edited, moved, rmw_forms};
use crate::support::stores_ir::{
    branch_ir, looped_ir, poison_ir, put_ir, rmw_ir, scoped_ir, update_ir,
};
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
    all.extend(rmw_forms());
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
/// the kernel is cut into one piece per store, with every instruction; a
/// mirror block of another length is not cut.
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
    // Forwarded read-only loads in `sub_bytes_table` (#683) live at the copy
    // point, so flipping them to EXCH fails the output-copy check; on
    // `crc32::update_block` the run-time loads remain in the compute half, so
    // flipping them to EXCH hits the non-written-memory EXCH refusal.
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
    refused(&g, &swapped, "reads or writes an output outside its copy");
    let crc = "arrays::crc32::update_block";
    let (cg, ct) = both_in(arrays_ir(), crc);
    let crc_swapped = edited(&ct, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Xor)) {
            if let StmtKind::Mem { op, .. } = &mut s.kind {
                *op = MemOp::Exch;
            }
        }
    });
    sim_lift::lift(&cg, &ct, crc).unwrap_or_else(|e| panic!("{e}"));
    refused(
        &cg,
        &crc_swapped,
        "exchanges a word with the data memory (EXCH) and stores at no run-time index",
    );
    // the kernel's one block, and its mirror, in 32 pieces of one exchange
    // each (two per narrow read-modify-write; the fill is in the first)
    let (_, k) = both_in(arrays_ir(), KERNEL);
    let h = lift_split::split(&k.module.main, &k.outputs).expect("halves");
    let (c, u, labels) = lift_split::pieces(&h).expect("an uncompute half");
    assert_eq!((c.blocks.len(), u.blocks.len(), labels.len()), (32, 32, 31));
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
    // a mirror block of another length is not cut: the pair stays whole
    let mut short = h.clone();
    let u = short.uncompute.as_mut().expect("u");
    std::sync::Arc::make_mut(&mut u.blocks[0]).body.pop();
    let (c, u, labels) = lift_split::pieces(&short).expect("an uncompute half");
    assert_eq!((c.blocks.len(), u.blocks.len()), (1, 1));
    assert_eq!(labels, short.labels);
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
        "  %m8 = or disjoint i32 %m, 8\n  %k8 = zext nneg i32 %m8 to i64\n  %p8 = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k8\n  store i32 %v, ptr %p8, align 4\n  ret void\n",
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
        f.clone(),
        edited(&l, first),
    ));
    out.push((
        "an exchange on each pass but the last",
        f,
        swapped_each_pass(&l),
    ));
    let (f, l) = both_in(&rmw_ir(32, None, false), "f");
    out.push((
        "a read-modify-write's second exchange one word on",
        f,
        moved(&l),
    ));
    out
}

/// `text` (a lifted `main` of `looped_ir(false)`) with its loop changed:
/// the compute loop exchanges the stored word `t1_store_7` with its word
/// on each pass but the last, and the uncompute loop undoes it, so the
/// program is still reversible. The address keeps `& 7`, so no run goes
/// past `msize` (which would refute it for another reason).
fn swap_each_pass(text: &str) -> String {
    let swap = "    if t2_n == in0_i then\n      skip\n    else\n      t1_store_7 <=> m[8 + (t0_m & 7)]\n    fi t2_n == in0_i";
    let compute = "    t2_n += 1\n  loop";
    let uncompute = "  from t2_n == in0_i do\n";
    assert_eq!(text.matches(compute).count(), 1, "{text}");
    assert_eq!(text.matches(uncompute).count(), 1, "{text}");
    text.replace(compute, &format!("    t2_n += 1;\n{swap}\n  loop"))
        .replace(uncompute, &format!("{uncompute}{swap};\n"))
}

/// `l` (of `looped_ir(false)`) with both its `main`s (scalar and wrapped)
/// changed by [`swap_each_pass`]: a lifter that wrote them so.
fn swapped_each_pass(l: &Lifted) -> Lifted {
    let retext = |p: &recant_syntax::ast::Program| {
        let text = swap_each_pass(&recant_syntax::print::print(p));
        let p = recant_syntax::parse::parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
        let m = recant_mir::lower::lower(&p).expect("lowers");
        (p, m)
    };
    let mut l = l.clone();
    (l.program, l.module) = retext(&l.program);
    let w = l.memory.as_mut().expect("memory");
    (w.program, w.module) = retext(&w.program);
    l
}

/// The review's near miss runs wrong on the interpreter (no solver): the
/// loop makes `i - 1` exchanges, which cancel in pairs, so for an even `i`
/// word `t[i & 7]` keeps its old word, not `v`, unless the store after
/// the loop writes that word too (`i` of 9). For an odd `i` it runs right.
#[test]
fn an_exchange_on_each_pass_but_the_last_runs_wrong() {
    let (_, l) = both_in(&looped_ir(false), "f");
    let wrong = swapped_each_pass(&l);
    let w = wrong.memory.as_ref().expect("the data memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let vars = w.module.vars.len();
    let v = 0xdead_beef;
    for (i, right) in [(1, true), (2, false), (3, true), (9, true), (26, false)] {
        let mem: Vec<u32> = (0..16u32).map(|k| (k * 0x111) & 0x7fff).collect();
        let mut start = w.store(&wrong, &[i, v]);
        start.extend_from_slice(&mem);
        let end = recant_mir::interp::run(
            &c,
            recant_mir::ir::Dir::Forward,
            recant_lift::wrap::FUEL,
            64,
            &start,
        )
        .expect("runs");
        let mut want = mem.clone();
        want[(i & 7) as usize] = v;
        want[((i >> 3) & 7) as usize] = v;
        assert_eq!(end[vars..] == want[..], right, "i {i}: {:x?}", &end[vars..]);
    }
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
