//! Shared helpers and fast Tier 1 representative checks for `lift_loops` (#526).

use crate::lift_checker_cases::lift_sym;
use crate::lift_loops::{by_two, changed, changed_with, counter_of, each, operands, recount};
use crate::support::{gaps_ir, ir, suite};
use crate::target32::target32_ir::KERNELS32;
use recant_ast::ast::{BinOp, ExprKind, Stmt, StmtKind, UpdateOp};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_smt::lift_rules;
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Arg, Func};

/// The kernels IR for both the host (`x86_64`) and RV32IM (`KERNELS32`).
fn kernel_irs() -> [(&'static str, &'static str); 2] {
    [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)]
}

#[test]
fn every_lifted_loop_sample_passes_the_structural_check() {
    let sample = vec![
        lift_sym(ir::ir_host(), "kernels::ops_loop"),
        lift_sym(KERNELS32, "kernels::ops_loop"),
        lift_sym(gaps_ir(), "gaps::ops_const_loop"),
        lift_sym(suite::ir(), "suite::arith::gcd"),
    ];
    for (n, f, l) in &sample {
        check(f, l).unwrap_or_else(|e| panic!("{n}: {e}"));
    }
}

pub(super) fn check_in_place_near_misses(f: &Func, l: &Lifted) {
    check(f, l).expect("the real lift passes");
    let refused = |what: &str, change: &mut dyn FnMut(&mut Stmt)| {
        let e = changed(f, l, change).expect_err(what);
        println!("near miss: {what}: refused: {e}");
    };
    // M1b: the counter steps by 2, or by 1 but second
    refused("the counter steps by 2", &mut by_two);
    refused("the counter steps after an update", &mut |st| {
        if let StmtKind::Loop { b, .. } = &mut st.kind {
            b.swap(0, 1);
        }
    });
    refused("the entry assertion is k == 1", &mut |st| {
        if let StmtKind::Loop { a, .. } = &mut st.kind
            && let ExprKind::Bin(BinOp::Eq, _, z) = &mut a.kind
        {
            **z = recant_lift::ops::lit(1);
        }
    });
    refused("the back edge's update dropped", &mut |st| {
        if let StmtKind::Loop { b, .. } = &mut st.kind {
            b.pop();
        }
    });
    refused("the exit test negated", &mut |st| {
        if let StmtKind::Loop { c, .. } = &mut st.kind {
            *c = recant_lift::ops::not(c.clone());
        }
    });
    // the counter not fresh: a value's ancilla, written before the loop
    let taken = l.values.values().next().cloned().expect("a value");
    refused("the counter is not fresh", &mut |st| {
        if let StmtKind::Loop { a, b, .. } = &mut st.kind {
            if let ExprKind::Bin(_, x, _) = &mut a.kind {
                **x = recant_lift::ops::var(&taken);
            }
            if let Some(Stmt {
                kind: StmtKind::Update { x, .. },
                ..
            }) = b.first_mut()
            {
                x.text = taken.clone();
            }
        }
    });
}

#[test]
fn near_misses_of_in_place_loops_sample_are_refused() {
    for (_tag, text) in kernel_irs() {
        let (_, f, l) = lift_sym(text, "kernels::ops_loop");
        check_in_place_near_misses(&f, &l);
    }
}

pub(super) fn check_stated_relation_near_misses(name: &str, f: &Func, l: &Lifted) {
    check(f, l).expect("the real lift passes");
    let refused = |what: &str, change: &dyn Fn(&mut Lifted) -> bool| {
        let mut bad = l.clone();
        assert!(change(&mut bad), "{name}: {what}: nothing to change");
        let e = check(f, &bad).expect_err(what);
        println!("near miss: {name}: {what}: refused: {e}");
    };
    refused("M4: the counter stated Any", &|b| {
        let h = &mut b.headers[0];
        h.holds[h.counter] = Holds::Any;
        true
    });
    refused("a second Count", &|b| {
        let h = &mut b.headers[0];
        let i = (0..h.holds.len()).find(|i| *i != h.counter);
        i.map(|i| h.holds[i] = Holds::Count).is_some()
    });
    refused("a Value moved to another variable", &|b| {
        let h = &mut b.headers.last_mut().expect("a header");
        let v = h.holds.iter().position(|x| matches!(x, Holds::Value(_)));
        let z = h.holds.iter().position(|x| *x == Holds::Zero);
        match (v, z) {
            (Some(v), Some(z)) => {
                h.holds.swap(v, z);
                true
            }
            _ => false,
        }
    });
    refused("a Value of another LLVM value", &|b| {
        let h = &mut b.headers.last_mut().expect("a header");
        let vs: Vec<usize> = (0..h.holds.len())
            .filter(|i| matches!(h.holds[*i], Holds::Value(_)))
            .collect();
        let [.., a, c] = vs[..] else { return false };
        h.holds.swap(a, c);
        true
    });
    refused("Zero for a written variable", &|b| {
        let h = &mut b.headers.last_mut().expect("a header");
        let v = h
            .holds
            .iter()
            .rposition(|x| matches!(x, Holds::Value(_) | Holds::Any));
        v.map(|v| h.holds[v] = Holds::Zero).is_some()
    });
    refused("a header for no loop", &|b| {
        let mut h = b.headers[0].clone();
        h.block = "nowhere".into();
        b.headers.push(h);
        true
    });
    refused("a fact added", &|b| {
        b.headers[0].facts.push(("c".into(), true));
        true
    });
}

#[test]
fn near_misses_of_the_stated_relation_sample_are_refused() {
    for (tag, text) in kernel_irs() {
        let (_, f, l) = lift_sym(text, "kernels::ops_loops");
        check_stated_relation_near_misses(&format!("lifted kernels::ops_loops ({tag})"), &f, &l);
    }
}

pub(super) fn check_unrolled_near_misses(f: &Func, l: &Lifted) {
    check(f, l).expect("the real lift passes");
    for d in [-1isize, 1] {
        let mut bad = l.clone();
        bad.unrolled[0].times = bad.unrolled[0].times.saturating_add_signed(d);
        assert!(check(f, &bad).is_err(), "times {d:+}: accepted");
    }
    let refused = |what: &str, change: &mut dyn FnMut(&mut Stmt)| {
        let e = changed(f, l, change).expect_err(what);
        println!("near miss: {what}: refused: {e}");
    };
    refused("a mark that exits on 0", &mut |st| {
        if let StmtKind::Loop { c, .. } = &mut st.kind {
            *c = recant_lift::ops::lit(0);
        }
    });
    refused("a mark that steps by 2", &mut by_two);
    refused("a stop that does not stop", &mut |st| {
        if let StmtKind::If { c, d, .. } = &mut st.kind
            && matches!(c.kind, ExprKind::Lit(1))
            && matches!(d.kind, ExprKind::Lit(0))
        {
            *d = recant_lift::ops::lit(1);
        }
    });
    // a wrong exit mapping: an exit phi takes iteration 0's value for
    // iteration 1's edge (the reading changed, the lift kept)
    let mut g = recant_smt::llvm_unroll::by(f, &l.unrolled).expect("unrolls");
    let mut moved = false;
    for b in &mut g.blocks {
        for p in &mut b.phis {
            let first = p.incoming.iter().find_map(|(a, _)| match a {
                Arg::Local(n) if n.ends_with("~0") => Some(n.clone()),
                _ => None,
            });
            for (a, _) in p.incoming.iter_mut() {
                if let (Arg::Local(n), Some(z)) = (&mut *a, &first)
                    && n.ends_with("~1")
                    && !moved
                {
                    *n = z.clone();
                    moved = true;
                }
            }
        }
    }
    assert!(moved, "no exit phi to change");
    assert!(
        recant_smt::lift_struct::check_unrolled(&g, l).is_err(),
        "a wrong exit mapping: accepted"
    );
}

#[test]
fn near_misses_of_unrolled_loops_sample_are_refused() {
    let (_, f, l) = lift_sym(gaps_ir(), "gaps::ops_const_loop");
    check_unrolled_near_misses(&f, &l);
}

pub(super) fn check_reads_and_back_edges(all: &[(String, Func, Lifted)]) {
    let mut stale = (0, 0);
    for (n, f, l) in all.iter().filter(|(_, _, l)| l.unrolled.is_empty()) {
        for (b, blk) in f.blocks.iter().enumerate() {
            let looping = match &blk.term {
                llvm_ir::Term::CondBr(_, t, e) => *t == blk.label || *e == blk.label,
                _ => false,
            };
            if !looping {
                continue;
            }
            // each instruction `v = op(u, ..)` and a later reader of `v`:
            // the reader reads `u`, the old version, instead
            for (i, def) in blk.insts.iter().enumerate() {
                // an update's kind: never the identity on `u`
                let kind = lift_rules::matched(def).map(|m| m.rule.name);
                if !matches!(kind, Ok("add" | "sub" | "xor" | "fshl" | "fshr")) {
                    continue;
                }
                let mut d = def.clone();
                let u = operands(&mut d.kind).into_iter().find_map(|a| match a {
                    Arg::Local(x) => Some(x.clone()),
                    _ => None,
                });
                let (Some(v), Some(u)) = (&def.name, u) else {
                    continue;
                };
                for j in i + 1..blk.insts.len() {
                    let mut g = f.clone();
                    let mut hit = false;
                    for a in operands(&mut g.blocks[b].insts[j].kind) {
                        if matches!(a, Arg::Local(x) if x == v) {
                            *a = Arg::Local(u.clone());
                            hit = true;
                        }
                    }
                    if !hit {
                        continue;
                    }
                    let e = check(&g, l).expect_err(&format!("{n}: `%{v}` read as `%{u}`"));
                    stale.0 += 1;
                    stale.1 += usize::from(e.contains("is read after"));
                }
            }
            // a phi's back-edge value moved to another value of the body,
            // of the phi's width (another width is the width pass's, #572)
            let mut g = f.clone();
            let label = blk.label.clone();
            let pw = blk.phis[0].width;
            let other = blk
                .insts
                .iter()
                .rev()
                .filter(|i| i.width == pw)
                .find_map(|i| i.name.clone());
            let p = &mut g.blocks[b].phis[0];
            let back = p
                .incoming
                .iter_mut()
                .find(|(_, l)| *l == label)
                .expect("a back edge");
            if let Some(o) = other.filter(|o| back.0 != Arg::Local(o.clone())) {
                back.0 = Arg::Local(o);
                let e = check(&g, l).expect_err(&format!("{n}: the back edge moved"));
                assert!(e.contains("back edge"), "{n}: {e}");
            }
        }
    }
    println!(
        "near miss: {} stale reads refused, {} by the currency check",
        stale.0, stale.1
    );
    assert!(stale.1 > 0, "no stale read met the currency check");
    if let Some((_, f, l)) = all.iter().find(|(n, _, _)| n == "lifted kernels::ops_loop") {
        let r = changed(f, l, &mut |st| {
            if let StmtKind::Loop { b, r, .. } = &mut st.kind
                && let Some(Stmt {
                    kind: StmtKind::Update { x, .. },
                    ..
                }) = b.get(1)
            {
                r.push(recant_lift::walk::update(
                    UpdateOp::Xor,
                    &x.text.clone(),
                    recant_lift::ops::lit(1),
                ));
            }
        });
        assert!(r.is_err(), "a statement in the return block: accepted");
    }
}

#[test]
fn near_misses_of_reads_and_back_edges_sample_are_refused() {
    for (_tag, text) in kernel_irs() {
        check_reads_and_back_edges(&[lift_sym(text, "kernels::ops_loop")]);
    }
}

pub(super) fn check_freshness_joins_and_stops(all: &[(String, Func, Lifted)]) {
    let input = |l: &Lifted| l.program.vars[0].text.clone();
    let is_loop = |c: &[Stmt], i: usize| counter_of(&c[i]).is_some();
    let recounted = |l: &mut Lifted, c: &mut Vec<Stmt>, i: usize| {
        let old = counter_of(&c[i]).expect("a loop");
        let new = input(l);
        recount(l, &mut c[i], &old, &new);
    };
    for (n, f, l) in all {
        if n == "lifted kernels::ops_loop" || n == "gaps gaps::ops_const_loop" {
            let e = changed_with(f, l, &is_loop, &recounted).expect_err(n);
            assert!(e.contains("fresh counter"), "{n}: {e}");
        }
    }
    // a branch's condition copied into an ancilla written before (the
    // lifter's form for a branch on a loop value, `cond`): a top-level
    // `if t` on a value's ancilla `t` made `w ^= t; if w`
    let mut conds = 0;
    for (n, f, l) in all {
        let is_if = |c: &[Stmt], i: usize| {
            i > 0
                && matches!(&c[i].kind, StmtKind::If { c: e, .. }
                    if matches!(&e.kind, ExprKind::Var(t) if l.values.values().any(|v| *v == t.text)))
        };
        let n_c = l.program.procs[0].body.len() / 2;
        if !(0..n_c).any(|i| is_if(&l.program.procs[0].body[..n_c], i)) {
            continue;
        }
        let reused = |l: &mut Lifted, c: &mut Vec<Stmt>, i: usize| {
            let StmtKind::If { c: t, .. } = c[i].kind.clone() else {
                return;
            };
            let mut written = Vec::new();
            each(&mut c[..i].to_vec(), &mut |s| {
                if let StmtKind::Update { x, .. } = &s.kind {
                    written.push(x.text.clone());
                }
            });
            // (else an input: no ancilla either)
            let w = written
                .into_iter()
                .chain(l.program.vars.iter().map(|v| v.text.clone()))
                .find(|x| !recant_lift::ops::reads(&t, x))
                .expect("a variable");
            if let StmtKind::If { c: e, d, .. } = &mut c[i].kind {
                *e = recant_lift::ops::var(&w);
                *d = recant_lift::ops::var(&w);
            }
            c.insert(i, recant_lift::walk::update(UpdateOp::Xor, &w, t));
        };
        let e = changed_with(f, l, &is_if, &reused).expect_err(n);
        assert!(e.contains("not a fresh ancilla holding"), "{n}: {e}");
        conds += 1;
    }
    assert!(conds > 0, "no branch on a value");
    // a value of one arm stated as held after the join
    if let Some((_, f, l)) = all
        .iter()
        .find(|(n, _, _)| n == "lifted kernels::ops_join_loop")
    {
        let mut tried = 0;
        for (i, x) in l.headers[0].holds.iter().enumerate() {
            let var = &l.program.vars[i].text;
            let value = l.values.iter().find(|(_, v)| *v == var).map(|(n, _)| n);
            if let (Holds::Any, Some(n)) = (x, value) {
                let mut bad = l.clone();
                bad.headers[0].holds[i] = Holds::Value(n.clone());
                let e = check(f, &bad).expect_err("one arm's value");
                assert!(e.contains("the relation states"), "{e}");
                tried += 1;
            }
        }
        assert!(tried > 0, "no arm-dependent word");
        let mut bad = l.clone();
        bad.headers[0].holds[0] = Holds::Zero;
        assert!(check(f, &bad).is_err(), "an input stated 0: accepted");
    }
    // a stop on an input
    if let Some((_, f, l)) = all
        .iter()
        .find(|(n, _, _)| n == "gaps gaps::ops_const_loop")
    {
        let is_stop = |c: &[Stmt], i: usize| {
            let mut found = false;
            let mut seen = |s: &mut Stmt| {
                found |= matches!(&s.kind, StmtKind::If { c, d, .. }
                    if matches!(c.kind, ExprKind::Lit(1)) && matches!(d.kind, ExprKind::Lit(0)));
            };
            each(&mut [c[i].clone()], &mut seen);
            found
        };
        let on_input = |l: &mut Lifted, c: &mut Vec<Stmt>, i: usize| {
            let to = input(l);
            each(&mut c[i..=i], &mut |s| {
                if let StmtKind::If { c, d, t, f: e } = &mut s.kind
                    && matches!(c.kind, ExprKind::Lit(1))
                    && matches!(d.kind, ExprKind::Lit(0))
                {
                    for st in t.iter_mut().chain(e.iter_mut()) {
                        if let StmtKind::Update { x, .. } = &mut st.kind {
                            x.text = to.clone();
                        }
                    }
                }
            });
        };
        let e = changed_with(f, l, &is_stop, &on_input).expect_err("a stop on an input");
        assert!(e.contains("not the stop"), "{e}");
    }
    // a self-update `x op= x` in a loop body
    if let Some((_, f, l)) = all.iter().find(|(n, _, _)| n == "lifted kernels::ops_loop") {
        let r = changed(f, l, &mut |st| {
            if let StmtKind::Loop { b, .. } = &mut st.kind
                && let Some(Stmt {
                    kind: StmtKind::Update { x, e, .. },
                    ..
                }) = b.get_mut(1)
            {
                *e = recant_lift::ops::var(&x.text);
            }
        });
        assert!(r.is_err(), "a self-update: accepted");
    }
}

#[test]
fn near_misses_of_freshness_joins_and_stops_sample_are_refused() {
    for (_tag, text) in kernel_irs() {
        let mut gaps_item = lift_sym(gaps_ir(), "gaps::ops_const_loop");
        gaps_item.0 = "gaps gaps::ops_const_loop".to_string();
        let sample = vec![
            lift_sym(text, "kernels::ops_loop"),
            lift_sym(text, "kernels::ops_join_loop"),
            gaps_item,
        ];
        assert!(
            sample
                .iter()
                .any(|(n, _, _)| n == "gaps gaps::ops_const_loop"),
            "sample must match the gaps label checked by check_freshness_joins_and_stops"
        );
        check_freshness_joins_and_stops(&sample);
    }
}
