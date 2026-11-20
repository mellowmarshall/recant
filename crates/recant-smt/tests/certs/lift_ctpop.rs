//! Fused single-use `llvm.ctpop` + `icmp eq 1` / `icmp ult 2` (#608,
//! `lift_struct_match::{ctpop_pair, ctpop_lemma}`): pair-matching boundary
//! cases, structural near misses, and Z3 proofs and wrong-builder
//! refutations across `i32`, `i16` and `i8`.

use recant_lift::Lifted;
use recant_lift::ops::{self, Arg};
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_struct::{certificate, check, ctpop_lemma, ctpop_pair};
use recant_smt::llvm_ir::{self, Arg as LArg, Func, Ins, Kind, Range};
use recant_smt::sim_lift;
use recant_syntax::ast::{BinOp, Expr, StmtKind, UpdateOp};

const CTPOPS: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @ctpops(i32 noundef %a, i16 noundef %h, i8 noundef %b) unnamed_addr {
start:
  %p32 = tail call i32 @llvm.ctpop.i32(i32 %a)
  %q32 = icmp eq i32 %p32, 1
  %u32 = tail call range(i32 0, 33) i32 @llvm.ctpop.i32(i32 %a)
  %v32 = icmp samesign ult i32 %u32, 2
  %p16 = tail call i16 @llvm.ctpop.i16(i16 %h)
  %q16 = icmp ult i16 %p16, 2
  %p8 = tail call i8 @llvm.ctpop.i8(i8 %b)
  %q8 = icmp eq i8 %p8, 1
  %pk = tail call i8 @llvm.ctpop.i8(i8 4)
  %qk = icmp eq i8 %pk, 1
  %z0 = zext i1 %q32 to i32
  %z1 = zext i1 %v32 to i32
  %z2 = zext i1 %q16 to i32
  %z3 = zext i1 %q8 to i32
  %z4 = zext i1 %qk to i32
  %s0 = shl i32 %z1, 1
  %s1 = shl i32 %z2, 2
  %s2 = shl i32 %z3, 3
  %s3 = shl i32 %z4, 4
  %r0 = or i32 %z0, %s0
  %r1 = or i32 %r0, %s1
  %r2 = or i32 %r1, %s2
  %r3 = or i32 %r2, %s3
  ret i32 %r3
}
"#;

fn ctpops() -> (Func, Lifted) {
    let l = recant_lift::lift(CTPOPS, "ctpops").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(CTPOPS, "ctpops").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

#[test]
fn ctpop_pair_accepts_exact_pairs_and_rejects_every_boundary() {
    let (f, l) = ctpops();
    let found = check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(found.instances, 18);
    assert_eq!(
        found
            .lemmas
            .iter()
            .filter(|c| c.name == "lift-rule ctpop.eq1" || c.name == "lift-rule ctpop.ult2")
            .count(),
        5
    );
    // Tier 1 check of `ctpop_lemma` fields and SMT-LIB2 obligations across widths and constants.
    for (k, rule, decl, zext_op, bound, has_input) in [
        (
            0usize,
            "ctpop.eq1",
            "(_ BitVec 32)",
            "(= x0 b0)",
            "(bvult (_ bv0 32) x0)",
            true,
        ),
        (
            2,
            "ctpop.ult2",
            "(_ BitVec 32)",
            "(= x0 b0)",
            "(= (bvand x0 (bvsub x0 (_ bv1 32))) (_ bv0 32))",
            true,
        ),
        (
            4,
            "ctpop.ult2",
            "(_ BitVec 16)",
            "((_ zero_extend 16) b0)",
            "(bvult x0 (_ bv65536 32))",
            true,
        ),
        (
            6,
            "ctpop.eq1",
            "(_ BitVec 8)",
            "((_ zero_extend 24) b0)",
            "(bvult x0 (_ bv256 32))",
            true,
        ),
        (8, "ctpop.eq1", "(_ BitVec 8)", "", "(_ bv1 32)", false),
    ] {
        let cc = ctpop_pair(&f, 0, k).expect("pair");
        let c = ctpop_lemma(&cc, ops::ctpop_cmp).expect("lemma");
        assert_eq!(c.claim, recant_smt::cert::Claim::LiftRule);
        assert_eq!(c.name, format!("lift-rule {rule}"));
        assert_eq!(
            c.inputs,
            if has_input {
                vec!["x0".to_string()]
            } else {
                Vec::new()
            }
        );
        assert!(c.lemmas.is_empty() && c.refine.is_none());
        assert_eq!(c.query.matches("(check-sat)").count(), 2);
        assert!(
            c.query
                .contains(&format!("recant-smt lift-rule lemma: {rule}"))
        );
        assert!(c.query.contains("(=> (not lp") && c.query.contains("((_ zero_extend 31) lb"));
        assert!(c.query.contains("(_ bv2 32))") && c.query.contains(":named rule_differs"));
        if has_input {
            assert!(
                c.query.contains(decl) && c.query.contains("(not p0)") && c.query.contains(zext_op)
            );
            assert!(c.query.contains(bound) && c.query.contains(":named operand_0"));
            assert_eq!(c.query.contains("(bvult x0 "), k >= 4);
        } else {
            assert!(!c.query.contains("operand_0"));
        }
    }
    // Fused `ctpop_cmp` value live across an in-place loop top (`p.held` check).
    let loop_ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @ctpop_loop(i32 noundef %0, i32 noundef %n) unnamed_addr {
start:
  %p = tail call i32 @llvm.ctpop.i32(i32 %0)
  %q = icmp eq i32 %p, 1
  br label %bb1
bb1:
  %i = phi i32 [ 0, %start ], [ %i1, %bb1 ]
  %a = phi i32 [ %0, %start ], [ %a1, %bb1 ]
  %z = zext i1 %q to i32
  %a1 = add i32 %a, %z
  %i1 = add nuw i32 %i, 1
  %c1 = icmp ult i32 %a1, %n
  %c2 = icmp ult i32 %i1, %n
  %c = and i1 %c2, %c1
  br i1 %c, label %bb1, label %bb9
bb9:
  ret i32 %a1
}
"#;
    let ll = recant_lift::lift(loop_ir, "ctpop_loop").expect("lifts");
    let fl = llvm_ir::read(loop_ir, "ctpop_loop").expect("reads");
    assert!(check(&fl, &ll).is_ok());
    let c0 = ctpop_pair(&f, 0, 0).expect("pair 0");
    assert_eq!(
        (c0.eq1, c0.rule, c0.pop_name, c0.cmp_name),
        (true, "ctpop.eq1", "p32", "q32")
    );
    let c2 = ctpop_pair(&f, 0, 2).expect("pair 2");
    assert_eq!(
        (c2.eq1, c2.rule, c2.pop_name, c2.cmp_name),
        (false, "ctpop.ult2", "u32", "v32")
    );
    assert!(ctpop_pair(&f, 0, 1).is_none());
    assert!(ctpop_pair(&f, 0, f.blocks[0].insts.len() - 1).is_none());

    let base = || {
        let mut g = f.clone();
        g.blocks[0].insts.truncate(2);
        g.blocks[0].term = llvm_ir::Term::Ret(vec![LArg::Int(0)]);
        g
    };
    assert!(ctpop_pair(&base(), 0, 0).is_some());
    let edits: &[&dyn Fn(&mut Func)] = &[
        &|g| g.blocks[0].insts[0].name = None,
        &|g| g.blocks[0].insts[1].name = None,
        &|g| g.blocks[0].insts[0].kind = Kind::Freeze(LArg::Local("a".into())),
        &|g| {
            g.blocks[0].insts[0].kind =
                Kind::Intrinsic("bitreverse".into(), vec![(LArg::Local("a".into()), None)]);
        },
        &|g| {
            g.blocks[0].insts[0].kind = Kind::Intrinsic(
                "ctpop".into(),
                vec![(LArg::Local("a".into()), None), (LArg::Int(0), None)],
            );
        },
        &|g| g.blocks[0].insts[1].kind = Kind::Freeze(LArg::Local("p32".into())),
        &|g| {
            if let Kind::Icmp { b, .. } = &mut g.blocks[0].insts[1].kind {
                *b = LArg::Local("a".into());
            }
        },
        &|g| {
            if let Kind::Icmp { b, .. } = &mut g.blocks[0].insts[1].kind {
                *b = LArg::Int(0);
            }
        },
        &|g| {
            if let Kind::Icmp { b, .. } = &mut g.blocks[0].insts[1].kind {
                *b = LArg::Int(2);
            }
        },
        &|g| {
            if let Kind::Icmp { pred, b, .. } = &mut g.blocks[0].insts[1].kind {
                *pred = "ult".into();
                *b = LArg::Int(1);
            }
        },
        &|g| {
            if let Kind::Icmp { pred, b, .. } = &mut g.blocks[0].insts[1].kind {
                *pred = "ult".into();
                *b = LArg::Int(3);
            }
        },
        &|g| {
            if let Kind::Icmp { pred, .. } = &mut g.blocks[0].insts[1].kind {
                *pred = "ule".into();
            }
        },
        &|g| {
            if let Kind::Icmp { a, .. } = &mut g.blocks[0].insts[1].kind {
                *a = LArg::Local("a".into());
            }
            g.blocks[0].insts.push(Ins {
                name: Some("u1".into()),
                width: 32,
                kind: Kind::Freeze(LArg::Local("p32".into())),
            });
        },
        &|g| {
            if let Kind::Icmp { w, .. } = &mut g.blocks[0].insts[1].kind {
                *w = 16;
            }
        },
        &|g| g.blocks[0].insts[1].width = 8,
        &|g| {
            g.blocks[0].insts[0].width = 64;
            if let Kind::Icmp { w, .. } = &mut g.blocks[0].insts[1].kind {
                *w = 64;
            }
        },
        &|g| {
            g.blocks[0].insts.push(Ins {
                name: Some("extra".into()),
                width: 32,
                kind: Kind::Freeze(LArg::Local("p32".into())),
            });
        },
    ];
    for edit in edits {
        let mut g = base();
        edit(&mut g);
        assert!(ctpop_pair(&g, 0, 0).is_none());
    }
}

#[test]
fn structural_near_misses_of_ctpop_cmp_are_refused() {
    let refuse = |what: &str, why: &str, edit: &dyn Fn(&mut Lifted)| {
        let (f, mut l) = ctpops();
        edit(&mut l);
        let e = check(&f, &l).expect_err(what);
        assert!(e.contains(why), "{what}: {e}");
    };
    refuse(
        "wrong pop rule",
        "the lifter cites Some(\"ctpop\"), the rule is ctpop.eq1",
        &|l| {
            l.rules.insert("p32".into(), "ctpop");
        },
    );
    refuse(
        "wrong cmp rule",
        "the lifter cites Some(\"icmp.eq\"), the rule is ctpop.eq1",
        &|l| {
            l.rules.insert("q32".into(), "icmp.eq");
        },
    );
    refuse(
        "missing pop rule",
        "the lifter cites None, the rule is ctpop.eq1",
        &|l| {
            l.rules.remove("p32");
        },
    );
    refuse(
        "pop given an ancilla",
        "`%p32`: absorbed ctpop must have no ancilla",
        &|l| {
            let v = l.values["q32"].clone();
            l.values.insert("p32".into(), v);
        },
    );
    refuse(
        "cmp shares an already-written ancilla",
        "not a fresh ancilla",
        &|l| {
            let v = l.values["q32"].clone();
            l.values.insert("v32".into(), v);
        },
    );
    refuse(
        "swapped eq1/ult2 expression",
        "`%q32`: not its rule ctpop.eq1's instance",
        &|l| {
            let body = &l.program.procs[0].body;
            let n = (body.len() - 1) / 2;
            let mut c = body[..n].to_vec();
            let copy = body[n].clone();
            if let StmtKind::Update { e, .. } = &mut c[0].kind
                && let recant_syntax::ast::ExprKind::Bin(_, _, le1) = &e.kind
            {
                *e = (**le1).clone();
            }
            let mut next = c.clone();
            next.push(copy);
            next.extend(inv(&c).expect("inv"));
            l.program.procs[0].body = next;
            l.module = recant_mir::lower::lower(&l.program).expect("lowers");
        },
    );
    refuse(
        "wrong update operator",
        "`%q32`: not its rule ctpop.eq1's instance",
        &|l| {
            let body = &l.program.procs[0].body;
            let n = (body.len() - 1) / 2;
            let mut c = body[..n].to_vec();
            let copy = body[n].clone();
            if let StmtKind::Update { op, .. } = &mut c[0].kind {
                *op = UpdateOp::Add;
            }
            let mut next = c.clone();
            next.push(copy);
            next.extend(inv(&c).expect("inv"));
            l.program.procs[0].body = next;
            l.module = recant_mir::lower::lower(&l.program).expect("lowers");
        },
    );
}

fn bad_swapped(eq1: bool, x: &Arg) -> Expr {
    ops::ctpop_cmp(!eq1, x)
}

fn bad_gt0(_: bool, x: &Arg) -> Expr {
    ops::bin(BinOp::Lt, ops::lit(0), x.e.clone())
}

fn bad_two(_: bool, _: &Arg) -> Expr {
    ops::lit(2)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_ctpop_lemma_and_sim_proves_and_wrong_builders_are_refuted() {
    let z3 = crate::support::z3();
    let (f, l) = ctpops();
    let sc = certificate(&f, &l, "ctpops").expect("struct cert");
    for sub in &sc.lemmas {
        let sv = cert::prove(&z3, sub).expect("ran z3");
        assert_eq!(
            sv.outcome,
            Outcome::Proved,
            "{}: {:?}",
            sub.name,
            sv.outcome
        );
    }
    let sim = sim_lift::lift(&f, &l, "ctpops").expect("sim_lift");
    for sub in &sim.lemmas {
        let sv = cert::prove(&z3, sub).expect("ran z3");
        assert_eq!(
            sv.outcome,
            Outcome::Proved,
            "{}: {:?}",
            sub.name,
            sv.outcome
        );
    }
    for k in [0usize, 2, 4, 6] {
        let cc = ctpop_pair(&f, 0, k).expect("pair");
        for bad in [bad_swapped as fn(bool, &Arg) -> Expr, bad_gt0, bad_two] {
            let c = ctpop_lemma(&cc, bad).expect("lemma");
            let v = cert::prove(&z3, &c).expect("ran z3");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "pair@{k} {}: {:?}",
                c.name,
                v.outcome
            );
        }
    }
    let mut g = f.clone();
    if let Kind::Intrinsic(_, args) = &mut g.blocks[0].insts[0].kind {
        args[0].1 = Some(Range { lo: 1, hi: 0 });
    }
    let cc_rng = ctpop_pair(&g, 0, 0).expect("pair rng");
    let v_ok = cert::prove(&z3, &ctpop_lemma(&cc_rng, bad_swapped).expect("lemma")).expect("z3");
    assert_eq!(v_ok.outcome, Outcome::Proved);
    let v_bad = cert::prove(&z3, &ctpop_lemma(&cc_rng, bad_gt0).expect("lemma")).expect("z3");
    assert!(matches!(v_bad.outcome, Outcome::Refuted(_)));
}

const COLLIDE_FUNNEL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @collide_funnel(i32 noundef %n) unnamed_addr {
start:
  %shift.r = icmp eq i32 %n, 0
  %r = tail call i32 @llvm.fshl.i32(i32 1, i32 0, i32 %n)
  %shift.s = icmp eq i32 %n, 0
  %s = shl i32 1, %n
  %c1 = zext i1 %shift.r to i32
  %c2 = select i1 %shift.r, i32 3, i32 5
  %c = xor i32 %c1, %c2
  %d1 = zext i1 %shift.s to i32
  %d2 = select i1 %shift.s, i32 7, i32 9
  %d = xor i32 %d1, %d2
  %t1 = add i32 %r, %s
  %t2 = xor i32 %t1, %c
  %out = xor i32 %t2, %d
  ret i32 %out
}
"#;

/// Regression for #616: `%shift.r` defined before `%r = fshl.i32(...)` must
/// lift cleanly and pass the independent structural & sim certificate builders.
#[test]
fn funnel_and_shift_with_shift_prefixed_llvm_names_build_clean_certificates() {
    let l = recant_lift::lift(COLLIDE_FUNNEL, "collide_funnel").expect("lift");
    let f = recant_smt::llvm_ir::read(COLLIDE_FUNNEL, "collide_funnel").expect("read");
    let sc = certificate(&f, &l, "collide_funnel").expect("struct cert");
    assert!(!sc.lemmas.is_empty());
    assert!(
        sc.lemmas.iter().any(|c| c.name.contains("fshl"))
            && sc.lemmas.iter().any(|c| c.name.contains("shl")),
        "funnel + shift lemmas"
    );
    let sim = sim_lift::lift(&f, &l, "collide_funnel").expect("sim_lift");
    assert!(!sim.query.is_empty());
    assert_ne!(
        l.values["shift.r"],
        l.program.vars[l.inputs.len()
            + 1
            + l.roles
                .iter()
                .position(|r| *r == recant_lift::walk::Role::Power)
                .unwrap()]
        .text
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn collide_funnel_lemmas_and_sim_prove() {
    let z3 = crate::support::z3();
    let l = recant_lift::lift(COLLIDE_FUNNEL, "collide_funnel").expect("lift");
    let f = recant_smt::llvm_ir::read(COLLIDE_FUNNEL, "collide_funnel").expect("read");
    let sc = certificate(&f, &l, "collide_funnel").expect("struct cert");
    for c in &sc.lemmas {
        let v = cert::prove(&z3, c).expect("z3");
        assert_eq!(v.outcome, Outcome::Proved, "lemma {}", c.name);
    }
    let sim = sim_lift::lift(&f, &l, "collide_funnel").expect("sim_lift");
    let v = cert::prove(&z3, &sim).expect("z3");
    assert_eq!(v.outcome, Outcome::Proved, "sim_lift collide_funnel");
}
