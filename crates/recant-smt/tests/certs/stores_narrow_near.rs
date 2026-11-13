//! Narrow read-modify-write and stepped-store Z3 near-miss refutation and
//! soundness tests (#482).
//!
//! Verifies:
//! - Wrong narrow (`8`- and `16`-bit) RMW liftings (wrong rotate/shift `32 - w - 1`,
//!   missing `rotr` paired with its mirror `rotl`, unshifted addend, and dirty
//!   shadow fill `>= 2^w`) are refuted by both `cert_lift::lift` and `sim_lift::lift`.
//! - Corrupting a single middle store (#7 out of 16) in `arrays::huffman::count_lengths`
//!   (wrong shift `16 -> 15`, or missing `rotr`) is refuted with concrete
//!   counterexamples by both `cert_lift::lift` and `sim_lift::lift` via
//!   `Refine::Steps` fallback.
//! - Soundness (zero unproved trust): if any step lemma is not proved (and
//!   `refine` is absent), `cert::prove` returns `Outcome::Unknown("lemma ...")`
//!   and never `Outcome::Proved`.
//! - Cold Z3 budget: `arrays::huffman::count_lengths` (`Lift` and `LiftSim`)
//!   proves in a fresh temporary cache well below `ATTEMPT_RLIMIT`.

use crate::stores::{KERNEL, at_run_time, both_in, edited, lift};
use crate::support::stores_ir::rmw_ir;
use crate::support::{arrays_ir, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::{llvm_ir, sim_lift, solver};
use recant_syntax::ast::{BinOp, Expr, ExprKind, MemOp, ShiftOp, StmtKind, UpdateOp};

fn sim(f: &recant_smt::llvm_ir::Func, l: &Lifted, what: &str) -> Certificate {
    sim_lift::lift(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}"))
}

fn replace_shift(e: &mut Expr, from: u32, to: u32) {
    match &mut e.kind {
        ExprKind::Lit(n) if *n == from => *n = to,
        ExprKind::Bin(_, a, b) => {
            replace_shift(a, from, to);
            replace_shift(b, from, to);
        }
        ExprKind::Shift(_, a, k) => {
            replace_shift(a, from, to);
            if *k == from {
                *k = to;
            }
        }
        ExprKind::Not(a) => replace_shift(a, from, to),
        _ => {}
    }
}

/// Mutate the `target`-th forward RMW bracket (and its mirror uncompute bracket
/// `k_total - 1 - target`) by changing every shift/rotate constant `s` to `s - 1`.
fn wrong_shift_at(l: &Lifted, target: usize, k_total: usize, s: u32) -> Lifted {
    edited(l, |body| {
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        assert_eq!(at.len(), 4 * k_total);
        let j = k_total - 1 - target;
        for (lo, hi) in [
            (at[2 * target], at[2 * target + 1]),
            (at[2 * k_total + 2 * j], at[2 * k_total + 2 * j + 1]),
        ] {
            for stmt in &mut body[lo + 1..hi] {
                if let StmtKind::Update { e, .. } = &mut stmt.kind {
                    replace_shift(e, s, s - 1);
                }
            }
        }
    })
}

/// Mutate ONLY the mirror uncompute bracket `k_total - 1 - target` (leaving all
/// forward RMW brackets intact) so `store 0..k_total` all hold and only
/// `unstore target` catches the asymmetric uncompute corruption.
fn bwd_wrong_shift_at(l: &Lifted, target: usize, k_total: usize, s: u32) -> Lifted {
    edited(l, |body| {
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        assert_eq!(at.len(), 4 * k_total);
        let j = k_total - 1 - target;
        let (lo, hi) = (at[2 * k_total + 2 * j], at[2 * k_total + 2 * j + 1]);
        for stmt in &mut body[lo + 1..hi] {
            if let StmtKind::Update { e, .. } = &mut stmt.kind {
                replace_shift(e, s, s - 1);
            }
        }
    })
}

/// Drop `rotr` in the `target`-th forward RMW bracket and its mirror `rotl`
/// in uncompute bracket `k_total - 1 - target` (keeping R-MIR reversible).
fn drop_rotr_at(l: &Lifted, target: usize, k_total: usize) -> Lifted {
    edited(l, |body| {
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        assert_eq!(at.len(), 4 * k_total);
        let j = k_total - 1 - target;
        let b_lo = at[2 * k_total + 2 * j];
        assert!(matches!(
            body[b_lo + 1].kind,
            StmtKind::Update {
                op: UpdateOp::Rotl,
                ..
            }
        ));
        body.remove(b_lo + 1);
        let f_hi = at[2 * target + 1];
        assert!(matches!(
            body[f_hi - 1].kind,
            StmtKind::Update {
                op: UpdateOp::Rotr,
                ..
            }
        ));
        body.remove(f_hi - 1);
    })
}

/// Strip `<< s` from the addend in forward RMW 0 and its mirror in uncompute 0.
fn unshifted_addend(l: &Lifted) -> Lifted {
    edited(l, |body| {
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        assert_eq!(at.len(), 4);
        for idx in [at[0] + 2, at[2] + 2] {
            if let StmtKind::Update {
                op: UpdateOp::Add | UpdateOp::Sub,
                e,
                ..
            } = &mut body[idx].kind
                && let ExprKind::Shift(ShiftOp::Left, inner, _) = &e.kind
            {
                *e = (**inner).clone();
            } else {
                panic!("expected shifted addend at {idx}");
            }
        }
    })
}

/// Dirty high bit (`^ 0x1_0000`) on the first shadow word before `fill` (and
/// undone after `unfill`) so the shadow word breaks `< 2^w`.
fn dirty_shadow_fill(l: &Lifted) -> Lifted {
    edited(l, |body| {
        let first_lit = body
            .iter()
            .position(|s| matches!(&s.kind, StmtKind::Mem { op: MemOp::Exch, e, .. } if matches!(e.kind, ExprKind::Lit(_))))
            .expect("fill");
        let last_lit = body
            .iter()
            .rposition(|s| matches!(&s.kind, StmtKind::Mem { op: MemOp::Exch, e, .. } if matches!(e.kind, ExprKind::Lit(_))))
            .expect("unfill");
        let StmtKind::Mem { x: first_var, .. } = &body[first_lit].kind else {
            panic!("exch");
        };
        let StmtKind::Mem { x: last_var, .. } = &body[last_lit].kind else {
            panic!("exch");
        };
        let flip_first = recant_lift::walk::update(
            UpdateOp::Xor,
            &first_var.text,
            recant_lift::ops::lit(1 << 16),
        );
        let flip_last = recant_lift::walk::update(
            UpdateOp::Xor,
            &last_var.text,
            recant_lift::ops::lit(1 << 16),
        );
        body.insert(last_lit + 1, flip_last);
        body.insert(first_lit, flip_first);
    })
}

/// Tier 1 (no solver): `count_lengths` uses stepped store lemmas (`33` for
/// `lift`: `fill` + `16` `store` + `16` `unstore`; `17` for `lift-sim`: `fill`
/// + `16` `store`), each carrying `Refine::Steps`.
#[test]
fn count_lengths_builds_per_store_lemmas_with_fallback() {
    let (f, l) = both_in(arrays_ir(), KERNEL);
    let c_lift = lift(&f, &l, KERNEL);
    let c_sim = sim(&f, &l, KERNEL);
    assert_eq!(c_lift.lemmas.len(), 33);
    assert_eq!(c_sim.lemmas.len(), 17);
    assert!(c_lift.refine.is_some());
    assert!(c_sim.refine.is_some());
}

/// Needs Z3: narrow (`8`- and `16`-bit) RMW near-misses and dirty shadow fill
/// are refuted by both `cert_lift::lift` and `sim_lift::lift`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn narrow_rmw_near_misses_are_refuted() {
    let z3 = z3();
    for (w, s) in [(8u32, 24u32), (16u32, 16u32)] {
        let (f, l) = both_in(&rmw_ir(w, None, false), "f");
        for (tag, bad) in [
            ("wrong shift", wrong_shift_at(&l, 0, 1, s)),
            ("missing rotr", drop_rotr_at(&l, 0, 1)),
            ("unshifted addend", unshifted_addend(&l)),
            ("dirty shadow fill", dirty_shadow_fill(&l)),
        ] {
            for c in [lift(&f, &bad, tag), sim(&f, &bad, tag)] {
                let v = prove(&z3, &c).unwrap_or_else(|e| panic!("w={w} {tag}: {e}"));
                println!("w={w} {tag} {:?}: rlimit {}", c.claim, v.rlimit);
                assert!(
                    matches!(v.outcome, Outcome::Refuted(_)),
                    "w={w} {tag} {:?}: {:?}",
                    c.claim,
                    v.outcome
                );
            }
        }
    }
}

/// Needs Z3: corrupting a single middle store (#7 of 16) in `count_lengths`
/// is refuted by both `cert_lift::lift` and `sim_lift::lift`, an unproved
/// lemma without fallback never yields `Proved`, and cold Z3 proves both
/// `count_lengths` certificates well under `ATTEMPT_RLIMIT`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn count_lengths_middle_store_near_misses_and_cold_budget() {
    let z3 = z3();
    let (f, l) = both_in(arrays_ir(), KERNEL);

    // 1. Cold-cache proof budget check
    let dir = std::env::temp_dir().join(format!("recant-482-cold-{}", std::process::id()));
    let cold = Cache::at(&dir, &solver::pin());
    for c in [lift(&f, &l, KERNEL), sim(&f, &l, KERNEL)] {
        let v = cert::prove_in(&z3, &cold, &c, solver::ATTEMPT_RLIMIT).expect("cold prove");
        println!(
            "COLD {KERNEL} {:?}: {:?} in {:.2}s, rlimit {}",
            c.claim, v.outcome, v.secs, v.rlimit
        );
        assert_eq!(v.outcome, Outcome::Proved, "cold {:?}", c.claim);
        assert!(
            v.rlimit < 20_000_000,
            "cold {:?} rlimit {}",
            c.claim,
            v.rlimit
        );
    }
    let _ = std::fs::remove_dir_all(&dir);

    // 2. Soundness: an unproved `(store 7)` lemma without fallback never proves
    let bad7 = wrong_shift_at(&l, 7, 16, 16);
    for mut c in [lift(&f, &bad7, KERNEL), sim(&f, &bad7, KERNEL)] {
        c.refine = None;
        let v = cert::prove(&z3, &c).expect("ran");
        assert!(
            matches!(&v.outcome, Outcome::Unknown(why) if why.contains("(store 7)")),
            "{:?}: {:?}",
            c.claim,
            v.outcome
        );
    }

    // 3. Corrupting ONLY store #7 out of 16 is refuted with a concrete model
    for (tag, bad) in [
        ("store 7 shift 15", wrong_shift_at(&l, 7, 16, 16)),
        ("store 7 drop rotr", drop_rotr_at(&l, 7, 16)),
    ] {
        let c_lift = lift(&f, &bad, tag);
        let c_sim = sim(&f, &bad, tag);
        assert_eq!(c_lift.lemmas.len(), 33, "{tag} still uses stepped path");
        assert_eq!(c_sim.lemmas.len(), 17, "{tag} still uses stepped path");
        for c in [c_lift, c_sim] {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{tag}: {e}"));
            println!(
                "{KERNEL} {tag} {:?}: refuted in {:.2}s, rlimit {}",
                c.claim, v.secs, v.rlimit
            );
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{tag} {:?}: {:?}",
                c.claim,
                v.outcome
            );
        }
    }

    // 4. Asymmetric uncompute-only corruption on store #7: `store 0..16` all
    // prove, `unstore 7` fails, and `Refine::Steps` refutes `Lift`.
    let bwd7 = bwd_wrong_shift_at(&l, 7, 16, 16);
    let c_bwd = lift(&f, &bwd7, "bwd store 7 shift 15");
    assert_eq!(c_bwd.lemmas.len(), 33);
    let v_bwd = prove(&z3, &c_bwd).expect("bwd 7 prove");
    println!(
        "{KERNEL} bwd store 7 shift 15 Lift: refuted in {:.2}s, rlimit {}",
        v_bwd.secs, v_bwd.rlimit
    );
    assert!(
        matches!(v_bwd.outcome, Outcome::Refuted(_)),
        "{:?}",
        v_bwd.outcome
    );
}

/// Flip `t[1] ^= (t[0] - 1) >> 31` before `fill` and undo it after `unfill`:
/// corrupts `t[1]` iff initial `t[0] == 0` while restoring `in_t1` on exit.
fn corrupt_t1_when_t0_zero(l: &Lifted) -> Lifted {
    edited(l, |body| {
        let lits: Vec<usize> = (0..body.len())
            .filter(|i| matches!(&body[*i].kind, StmtKind::Mem { op: MemOp::Exch, e, .. } if matches!(e.kind, ExprKind::Lit(_))))
            .collect();
        let StmtKind::Mem { x: t0, .. } = &body[lits[0]].kind else {
            panic!("fill 0");
        };
        let StmtKind::Mem { x: t1, .. } = &body[lits[1]].kind else {
            panic!("fill 1");
        };
        let sub = recant_lift::ops::bin(
            BinOp::Sub,
            recant_lift::ops::var(&t0.text),
            recant_lift::ops::lit(1),
        );
        let cond = Expr {
            span: sub.span,
            kind: ExprKind::Shift(ShiftOp::Right, Box::new(sub), 31),
        };
        let flip = recant_lift::walk::update(UpdateOp::Xor, &t1.text, cond);
        body.insert(*lits.last().expect("unfill") + 1, flip.clone());
        body.insert(lits[0], flip);
    })
}

/// Needs Z3: `taint_slices` rejects written-array loads after the last store
/// (`slice >= k_len`, preventing false `@llvm.assume` hypotheses on `m0`) and
/// transitive chains across slices or into `ret`, and Z3 refutes all three.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn taint_slices_rejects_post_store_and_transitive_written_loads() {
    let z3 = z3();
    let base_void =
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define void @f(ptr noalias noundef align 2 dereferenceable(16) %t, i32 noundef %i) {
start:
  %m = and i32 %i, 0
  %k = zext nneg i32 %m to i64
  %p = getelementptr inbounds nuw [2 x i8], ptr %t, i64 %k
  %x1 = load i16, ptr %p, align 2
  %y1 = add i16 %x1, 1
  store i16 %y1, ptr %p, align 2
  %x2 = load i16, ptr %p, align 2
  %y2 = add i16 %x2, 1
  store i16 %y2, ptr %p, align 2
  ret void
}
";
    let (_, l_void) = both_in(base_void, "f");
    let l_exploit = corrupt_t1_when_t0_zero(&l_void);

    // (a) Post-store `wload` (`slice == k_len`) feeding `@llvm.assume`: on
    // `t[0] == 0`, `%after == 2 != 0` holds in LLVM, so `l_exploit` MUST be refuted.
    let f_post_ir = base_void.replace(
        "  ret void
",
        "  %after = load i16, ptr %p, align 2
  %ok = icmp ne i16 %after, 0
  tail call void @llvm.assume(i1 %ok)
  ret void
",
    );
    let f_post = llvm_ir::read(&f_post_ir, "f").expect("read f_post");

    // (b) Transitive taint (`%mid -> %mid32`) from `slice == 1` into `@llvm.assume` at `slice == 2`.
    let f_trans_assume_ir = base_void
        .replace(
            "  %x2 = load i16, ptr %p, align 2
",
            "  %mid = load i16, ptr %p, align 2
  %mid32 = zext i16 %mid to i32
  %x2 = load i16, ptr %p, align 2
",
        )
        .replace(
            "  ret void
",
            "  %ok = icmp ne i32 %mid32, 0
  tail call void @llvm.assume(i1 %ok)
  ret void
",
        );
    let f_trans_assume = llvm_ir::read(&f_trans_assume_ir, "f").expect("read f_trans_assume");

    // (c) Transitive taint (`%mid -> %retv`) at `slice == 1` escaping via `ret i32 %retv`;
    // the base returns `%m`, which is 0 (rustc's form: no taken function returns a constant, #509).
    let base_ret = base_void
        .replace("define void @f(", "define i32 @f(")
        .replace(
            "  ret void
",
            "  ret i32 %m
",
        );
    let (_, l_zero_ret) = both_in(&base_ret, "f");
    let f_trans_ret_ir = base_ret
        .replace(
            "  %x2 = load i16, ptr %p, align 2
",
            "  %mid = load i16, ptr %p, align 2
  %retv = zext i16 %mid to i32
  %x2 = load i16, ptr %p, align 2
",
        )
        .replace(
            "  ret i32 %m
",
            "  ret i32 %retv
",
        );
    let f_trans_ret = llvm_ir::read(&f_trans_ret_ir, "f").expect("read f_trans_ret");

    for (tag, f_bad, l_bad) in [
        ("post-store wload assume", &f_post, &l_exploit),
        ("transitive slice assume", &f_trans_assume, &l_exploit),
        ("transitive ret taint", &f_trans_ret, &l_zero_ret),
    ] {
        for c in [lift(f_bad, l_bad, tag), sim(f_bad, l_bad, tag)] {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{tag}: {e}"));
            println!("{tag} {:?}: {:?} rlimit {}", c.claim, v.outcome, v.rlimit);
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{tag} {:?}: {:?}",
                c.claim,
                v.outcome
            );
            assert!(c.lemmas.is_empty(), "{tag} {:?} must reject Plan", c.claim);
        }
    }
}
