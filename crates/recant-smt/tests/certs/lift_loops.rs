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
use recant_syntax::ast::{BinOp, ExprKind, Stmt, StmtKind, UpdateOp};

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
    for (sym, l) in lifted() {
        if keep(&l) {
            let f = llvm_ir::read(ir::ir_host(), &sym).expect("read");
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
fn one(all: &[(String, Func, Lifted)], name: &str) -> (Func, Lifted) {
    let (_, f, l) = all
        .iter()
        .find(|(n, _, _)| n == name)
        .unwrap_or_else(|| panic!("{name} lifts"));
    (f.clone(), l.clone())
}

#[test]
fn every_lifted_loop_passes_the_structural_check() {
    let _budget = recant_meter::budget!();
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
fn each(body: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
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
fn changed(f: &Func, l: &Lifted, change: &mut dyn FnMut(&mut Stmt)) -> Result<Found, String> {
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
fn by_two(st: &mut Stmt) {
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
fn near_misses_of_in_place_loops_are_refused() {
    let _budget = recant_meter::budget!();
    let (f, l) = one(&looped(), "lifted kernels::ops_loop");
    check(&f, &l).expect("the real lift passes");
    let refused = |what: &str, change: &mut dyn FnMut(&mut Stmt)| {
        let e = changed(&f, &l, change).expect_err(what);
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

/// The relation's near misses: M4 of #146 (the counter stated `Any`), a
/// second `Count`, a wrong `Value`, `Zero` for a written variable, a
/// wrong fact, a header for no loop.
#[test]
fn near_misses_of_the_stated_relation_are_refused() {
    let _budget = recant_meter::budget!();
    let all = looped();
    for name in ["lifted kernels::ops_loops", "gaps gaps::ops_branch_loop"] {
        let (f, l) = one(&all, name);
        check(&f, &l).expect("the real lift passes");
        let refused = |what: &str, change: &dyn Fn(&mut Lifted) -> bool| {
            let mut bad = l.clone();
            assert!(change(&mut bad), "{name}: {what}: nothing to change");
            let e = check(&f, &bad).expect_err(what);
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
}

/// The unrolled loops' near misses: the statement one iteration short or
/// long (the stop within the unrolling, #156), a mark on a counter that
/// is not fresh or not the template, a stop that does not stop, a wrong
/// exit mapping.
#[test]
fn near_misses_of_unrolled_loops_are_refused() {
    let _budget = recant_meter::budget!();
    let (f, l) = one(&looped(), "gaps gaps::ops_const_loop");
    check(&f, &l).expect("the real lift passes");
    for d in [-1isize, 1] {
        let mut bad = l.clone();
        bad.unrolled[0].times = bad.unrolled[0].times.saturating_add_signed(d);
        assert!(check(&f, &bad).is_err(), "times {d:+}: accepted");
    }
    let refused = |what: &str, change: &mut dyn FnMut(&mut Stmt)| {
        let e = changed(&f, &l, change).expect_err(what);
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
    let mut g = recant_smt::llvm_unroll::by(&f, &l.unrolled).expect("unrolls");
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
        recant_smt::lift_struct::check_unrolled(&g, &l).is_err(),
        "a wrong exit mapping: accepted"
    );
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
fn operands(k: &mut llvm_ir::Kind) -> Vec<&mut Arg> {
    use llvm_ir::Kind;
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::NoPanic { c, .. } | Kind::Load { idx: c, .. } => vec![c],
        Kind::Store { idx, val, .. } => vec![idx, val],
        Kind::Intrinsic(_, args) => args.iter_mut().map(|(a, _)| a).collect(),
    }
}

/// The review's near misses of the in-place checks (#180): the reading
/// changed under a real lift (a later instruction reads the old version of
/// an updated value: the currency check and the update's current value; a
/// phi's back-edge value moved), and the program changed (a statement in
/// the return block, a self-update).
#[test]
fn near_misses_of_reads_and_back_edges_are_refused() {
    let _budget = recant_meter::budget!();
    let all = looped();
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
            // a phi's back-edge value moved to another value of the body
            let mut g = f.clone();
            let label = blk.label.clone();
            let other = blk.insts.iter().rev().find_map(|i| i.name.clone());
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
    let (f, l) = one(&all, "lifted kernels::ops_loop");
    let r = changed(&f, &l, &mut |st| {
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

/// `l`'s loop with counter `old` counting with `new` instead: the
/// statement `st` (its loop) and the stated header both moved, so only the
/// counter's freshness can refuse it.
fn recount(l: &mut Lifted, st: &mut Stmt, old: &str, new: &str) {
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
fn recount_stmt(st: &mut Stmt, new: &str) {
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
fn counter_of(st: &Stmt) -> Option<String> {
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
fn changed_with(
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
fn near_misses_of_freshness_joins_and_stops_are_refused() {
    let _budget = recant_meter::budget!();
    let all = looped();
    let input = |l: &Lifted| l.program.vars[0].text.clone();
    let is_loop = |c: &[Stmt], i: usize| counter_of(&c[i]).is_some();
    let recounted = |l: &mut Lifted, c: &mut Vec<Stmt>, i: usize| {
        let old = counter_of(&c[i]).expect("a loop");
        let new = input(l);
        recount(l, &mut c[i], &old, &new);
    };
    for name in ["lifted kernels::ops_loop", "gaps gaps::ops_const_loop"] {
        let (f, l) = one(&all, name);
        let e = changed_with(&f, &l, &is_loop, &recounted).expect_err(name);
        assert!(e.contains("fresh counter"), "{name}: {e}");
    }
    // a branch's condition copied into an ancilla written before (the
    // lifter's form for a branch on a loop value, `cond`): a top-level
    // `if t` on a value's ancilla `t` made `w ^= t; if w`
    let mut conds = 0;
    for (n, f, l) in &all {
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
    let (f, l) = one(&all, "lifted kernels::ops_join_loop");
    let mut tried = 0;
    for (i, x) in l.headers[0].holds.iter().enumerate() {
        let var = &l.program.vars[i].text;
        let value = l.values.iter().find(|(_, v)| *v == var).map(|(n, _)| n);
        if let (Holds::Any, Some(n)) = (x, value) {
            let mut bad = l.clone();
            bad.headers[0].holds[i] = Holds::Value(n.clone());
            let e = check(&f, &bad).expect_err("one arm's value");
            assert!(e.contains("the relation states"), "{e}");
            tried += 1;
        }
    }
    assert!(tried > 0, "no arm-dependent word");
    let mut bad = l.clone();
    bad.headers[0].holds[0] = Holds::Zero;
    assert!(check(&f, &bad).is_err(), "an input stated 0: accepted");
    // a stop on an input
    let (f, l) = one(&all, "gaps gaps::ops_const_loop");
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
    let e = changed_with(&f, &l, &is_stop, &on_input).expect_err("a stop on an input");
    assert!(e.contains("not the stop"), "{e}");
    // a self-update `x op= x` in a loop body
    let (f, l) = one(&all, "lifted kernels::ops_loop");
    let r = changed(&f, &l, &mut |st| {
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
fn near_misses_of_nested_loops_are_refused() {
    let _budget = recant_meter::budget!();
    let (f, l) = one(&looped(), "gaps gaps::nested");
    check(&f, &l).expect("the lifter's statements pass");
    let mut late = l.clone();
    late.unrolled.rotate_left(1);
    let e = check(&f, &late).expect_err("inner before outer");
    assert!(e.contains("no block %bb4~0"), "{e}");
    let mut short = l.clone();
    short.unrolled[2].times -= 1;
    assert!(check(&f, &short).is_err(), "an inner copy one short");
    let mut cross = l.clone();
    let inner = cross
        .headers
        .iter()
        .position(|h| h.block == "bb4~1")
        .expect("an inner header");
    cross.headers[inner].block = "bb3.preheader".to_string();
    assert!(
        check(&f, &cross).is_err(),
        "an inner header stated as outer"
    );
    let mut moved = l.clone();
    let i0 = moved
        .headers
        .iter()
        .position(|h| h.block == "bb4~0" && h.iteration == Some(2))
        .expect("inner header 0.2");
    let i1 = moved
        .headers
        .iter()
        .position(|h| h.block == "bb4~1" && h.iteration == Some(2))
        .expect("inner header 1.2");
    let (a, b) = (moved.headers[i0].clone(), moved.headers[i1].clone());
    moved.headers[i0].holds = b.holds;
    moved.headers[i1].holds = a.holds;
    assert!(check(&f, &moved).is_err(), "two copies' relations swapped");
    // the mark of inner copy 1's iteration 0 on the counter of inner copy
    // 0's iteration 0 (with its header moved there): at that mark the
    // counter is 1, not 0
    let at = |b: &str, j: usize| {
        let h = l
            .headers
            .iter()
            .find(|h| h.block == b && h.iteration == Some(j))
            .expect("a header");
        (h.counter, l.program.vars[h.counter].text.clone())
    };
    let ((o, old), (n, new)) = (at("bb4~1", 0), at("bb4~0", 0));
    let mut shared = l.clone();
    for h in shared.headers.iter_mut().filter(|h| h.counter == o) {
        h.counter = n;
        h.holds.swap(o, n);
        h.holds[o] = Holds::Zero;
    }
    let e = changed(&f, &shared, &mut |st: &mut Stmt| {
        if counter_of(st).as_deref() == Some(old.as_str()) {
            recount_stmt(st, &new);
        }
    })
    .expect_err("an inner mark on another copy's counter");
    assert!(e.contains("not the mark on a fresh counter"), "{e}");
}

/// Is `st` an in-place loop with a guarded rotation (its `r`, #198)?
fn rotates(st: &Stmt) -> bool {
    matches!(&st.kind, StmtKind::Loop { r, .. } if !r.is_empty())
}

/// The labels of the blocks of `f` that jump to themselves.
fn cycles(f: &Func) -> Vec<String> {
    f.blocks
        .iter()
        .filter(
            |b| matches!(&b.term, llvm_ir::Term::CondBr(_, t, e) if *t == b.label || *e == b.label),
        )
        .map(|b| b.label.clone())
        .collect()
}

/// `e` with each literal 1 made 2.
fn two_for_one(e: &recant_syntax::ast::Expr) -> recant_syntax::ast::Expr {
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
fn first(change: impl Fn(&mut Stmt)) -> impl FnMut(&mut Stmt) {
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
fn near_misses_of_guarded_rotations_are_refused() {
    let _budget = recant_meter::budget!();
    let (f, l) = one(&looped(), "suite suite::arith::gcd");
    check(&f, &l).expect("the real lift passes");
    let refused = |what: &str, change: &mut dyn FnMut(&mut Stmt)| {
        let e = changed(&f, &l, change).expect_err(what);
        println!("near miss: {what}: refused: {e}");
    };
    refused(
        "the rotation turns left",
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { r, .. } = &mut st.kind
                && let StmtKind::Update { op, .. } = &mut r[0].kind
            {
                *op = UpdateOp::Rotl;
            }
        }),
    );
    refused(
        "the rotation runs unguarded, in the body",
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { b, r, .. } = &mut st.kind {
                b.push(r.remove(0));
            }
        }),
    );
    refused(
        "the rotation dropped",
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { r, .. } = &mut st.kind {
                r.clear();
            }
        }),
    );
    // every inner loop's counter (inside the unrolled iterations; the
    // first rotating loop is `bb8`'s, before them) steps by 2
    let mut n = 0;
    refused("the inner loops' counter steps by 2", &mut |st| {
        if rotates(st) {
            n += 1;
            if n > 1 {
                by_two(st);
            }
        }
    });
    // the inner loop of the outer loop's iteration 1 in iteration 0's place
    let mut loops = Vec::new();
    let mut c = l.program.procs[0].body.clone();
    each(&mut c, &mut |st| {
        if rotates(st) {
            loops.push(st.clone());
        }
    });
    assert!(loops.len() >= 3, "{} rotating loops", loops.len());
    let mut seen = 0;
    refused("the inner loop in the wrong iteration", &mut |st| {
        if rotates(st) {
            seen += 1;
            if seen == 2 {
                *st = loops[2].clone();
            }
        }
    });
    // a stale value across the inner loop: after it, a read of the outer
    // phi's ancilla (the value before the loop) for the loop's state
    let state = |n: &str| l.values.get(n).cloned().expect("an ancilla");
    let (now, before) = (state("v.sroa.0.1~0"), state("v.sroa.0.1.ph~0"));
    let mut after = false;
    refused("a stale value across the inner loop", &mut |st| {
        if rotates(st) {
            after = true;
        } else if after
            && let StmtKind::Update { e, .. } = &mut st.kind
            && recant_lift::ops::reads(e, &now)
        {
            *e = lift_rules::subst(e, &|x| (x == now).then(|| recant_lift::ops::var(&before)));
            after = false;
        }
    });
    // `bb8`'s guard in the reading is `u & 2`: no rotation is under it (refused by
    // the walk, before the bound), and the bound reads the loop with any
    // value at its exit (no `.in` phi: not as a shift loop)
    let mut g = f.clone();
    for blk in g.blocks.iter_mut().filter(|b| b.label == "bb8") {
        for i in &mut blk.insts {
            if let llvm_ir::Kind::Bin { op, b, .. } = &mut i.kind
                && op == "and"
                && *b == Arg::Int(1)
            {
                *b = Arg::Int(2);
            }
        }
    }
    let e = check(&g, &l).expect_err("bb8's guard is u & 2");
    println!("near miss: bb8's guard is u & 2: refused: {e}");
    assert!(e.contains("left over"), "{e}");
    let bb8 = |f: &Func| {
        let un = recant_smt::llvm_unroll::by(f, &l.unrolled).expect("unrolled");
        let s = recant_smt::llvm_summary::summarized(&un);
        let b = s
            .blocks
            .iter()
            .find(|b| b.label == "bb8")
            .expect("bb8")
            .clone();
        b.phis.iter().any(|p| p.name.ends_with(".in"))
    };
    assert!(bb8(&f), "bb8 is summarized as a shift loop");
    assert!(
        !bb8(&g),
        "bb8 under a wrong guard is summarized as a shift loop"
    );
    // `bb8` going on while `u` is odd (`icmp ne`, the arms kept): not a
    // shift loop either
    let mut odd = f.clone();
    for blk in odd.blocks.iter_mut().filter(|b| b.label == "bb8") {
        for i in &mut blk.insts {
            if let llvm_ir::Kind::Icmp { pred, .. } = &mut i.kind {
                *pred = "ne".to_string();
            }
        }
    }
    assert!(
        !bb8(&odd),
        "bb8 going on while odd is summarized as a shift loop"
    );
    assert!(check(&odd, &l).is_err(), "bb8 going on while odd");
    // a summary's name already the function's: the loop is left (a cycle)
    let mut clash = f.clone();
    let un = recant_smt::llvm_unroll::by(&clash, &l.unrolled).expect("unrolled");
    assert!(cycles(&recant_smt::llvm_summary::summarized(&un)).is_empty());
    clash.blocks[0].insts[0].name = Some("u.sroa.0.1.in".into());
    let un = recant_smt::llvm_unroll::by(&clash, &l.unrolled).expect("unrolled");
    let left = cycles(&recant_smt::llvm_summary::summarized(&un));
    assert_eq!(left, ["bb8"], "a summary over a name the function has");
    // `bb8` shifting twice (`%11b = lshr %u, 1` by the back edge), lifted
    // as two rotations: the second is of a rotated variable
    let mut twice = f.clone();
    let blk = twice
        .blocks
        .iter_mut()
        .find(|b| b.label == "bb8")
        .expect("bb8");
    let at = blk
        .insts
        .iter()
        .position(|i| i.name.as_deref() == Some("11"))
        .expect("%11");
    let mut again = blk.insts[at].clone();
    again.name = Some("11b".into());
    blk.insts.insert(at + 1, again);
    for (a, from) in &mut blk.phis[0].incoming {
        if from == "bb8" {
            *a = Arg::Local("11b".into());
        }
    }
    let mut l2 = l.clone();
    l2.rules.insert("11b".into(), "lshr");
    let e = changed(
        &twice,
        &l2,
        &mut first(|st: &mut Stmt| {
            if let StmtKind::Loop { r, .. } = &mut st.kind {
                r.push(r[0].clone());
            }
        }),
    )
    .expect_err("two rotations of one value");
    println!("near miss: bb8 shifts twice: refused: {e}");
    // `bb6`'s back edge going on while `(u | v) & 2 == 0` (and the lifted
    // exit test so too): its phis are not even at the top
    let mut back = f.clone();
    for blk in back.blocks.iter_mut().filter(|b| b.label == "bb6") {
        for i in &mut blk.insts {
            if let llvm_ir::Kind::Bin { op, b, .. } = &mut i.kind
                && op == "and"
                && *b == Arg::Int(1)
            {
                *b = Arg::Int(2);
            }
        }
    }
    let mut n6 = 0;
    let e = changed(&back, &l, &mut |st: &mut Stmt| {
        if let StmtKind::Loop { b, c, .. } = &mut st.kind
            && b.len() > 2
        {
            n6 += 1;
            if n6 == 1 {
                *c = two_for_one(c);
            }
        }
    })
    .expect_err("bb6's back edge on & 2");
    println!("near miss: bb6's back edge on & 2: refused: {e}");
    assert!(e.contains("bb6"), "{e}");
}
