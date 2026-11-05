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
            out.push((format!("suite {}", x.algo.path), x.func, x.lifted));
        }
    }
    for (sym, l) in lifted() {
        if keep(&l) {
            let f = llvm_ir::read(ir::ir(), &sym).expect("read");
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
    assert!(
        inplace >= 4 && unrolled >= 7,
        "{inplace} in place, {unrolled} unrolled"
    );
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
    body.extend(inv(&c));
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

/// The function whose lemmas Z3 does not all decide: `modexp16`'s two
/// `urem i32` by a run-time modulus (#158; its `Claim::LiftStruct` is in
/// the suite's `UNDECIDED`).
const UNDECIDED: &str = "suite suite::arith::modexp16";

/// With Z3: every lemma of the loops proves: the rule and update lemmas,
/// the mark and stop templates, and the bound of each unrolled function
/// (but `wrong_bound`'s, which is refuted below, and [`UNDECIDED`]'s
/// 32-bit divisions).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_loop_lemma_proves() {
    let mut certs = Vec::new();
    for (n, f, l) in looped() {
        if n == "gaps gaps::wrong_bound" {
            continue;
        }
        let lemmas = check(&f, &l).unwrap_or_else(|e| panic!("{n}: {e}")).lemmas;
        let undecided = |c: &cert::Certificate| n == UNDECIDED && c.name == "lift-rule urem";
        certs.extend(lemmas.into_iter().filter(|c| !undecided(c)));
    }
    certs.sort_by(|a, b| a.query.cmp(&b.query));
    certs.dedup_by(|a, b| a.query == b.query);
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
}
