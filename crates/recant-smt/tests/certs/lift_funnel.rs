//! Stepped funnel shifts by a value (#608, `lift_shift::funnel_template` and
//! `recant_lift::rules::funnel_steps`): structural near misses, straight-line
//! sum acceptance, in-place loop sum + lost `2^k` ancilla, and Z3 proofs and
//! mutated-template refutations across `i32`, `i16` and `i8`.

use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::lift_cfg::inv;
use recant_smt::lift_rules::{self, Template};
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{self, Func};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};

const FUNNELS: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @funnels(i32 noundef %a, i32 noundef %b, i32 noundef %n, i16 noundef %h0, i16 noundef %h1, i16 noundef %k, i8 noundef %b0, i8 noundef %b1, i8 noundef %j) unnamed_addr {
start:
  %f0 = tail call i32 @llvm.fshl.i32(i32 %a, i32 %b, i32 %n)
  %f1 = tail call i32 @llvm.fshr.i32(i32 %a, i32 %b, i32 %n)
  %fc = tail call i32 @llvm.fshl.i32(i32 %a, i32 %b, i32 7)
  %t0 = tail call i16 @llvm.fshl.i16(i16 %h0, i16 %h1, i16 %k)
  %t1 = tail call i16 @llvm.fshr.i16(i16 %h0, i16 %h1, i16 %k)
  %u0 = tail call i8 @llvm.fshl.i8(i8 %b0, i8 %b1, i8 %j)
  %u1 = tail call i8 @llvm.fshr.i8(i8 %b0, i8 %b1, i8 %j)
  %x0 = xor i32 %f0, %f1
  %x1 = xor i32 %x0, %fc
  %y0 = xor i16 %t0, %t1
  %z0 = xor i8 %u0, %u1
  %ey = zext i16 %y0 to i32
  %ez = zext i8 %z0 to i32
  %r0 = xor i32 %x1, %ey
  %r1 = xor i32 %r0, %ez
  ret i32 %r1
}
"#;

const FUNNEL_LOOP: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @funnel_loop(i32 noundef %0, i32 noundef %1, i32 noundef %n) unnamed_addr {
start:
  %p = tail call i32 @llvm.fshr.i32(i32 %0, i32 %1, i32 %n)
  br label %bb1
bb1:
  %i = phi i32 [ 0, %start ], [ %i1, %bb1 ]
  %b = phi i32 [ %1, %start ], [ %b1, %bb1 ]
  %a = phi i32 [ %p, %start ], [ %a1, %bb1 ]
  %s = tail call i32 @llvm.fshl.i32(i32 %b, i32 %n, i32 %b)
  %a1 = add i32 %a, %s
  %b1 = xor i32 %b, -1640531527
  %i1 = add nuw i32 %i, 1
  %c1 = icmp ult i32 %a1, %b1
  %c2 = icmp ult i32 %i1, %n
  %c = and i1 %c2, %c1
  br i1 %c, label %bb1, label %bb9
bb9:
  %r = xor i32 %a1, %b1
  %r1 = xor i32 %r, %i1
  ret i32 %r1
}
"#;

fn funnels() -> (Func, Lifted) {
    let l = recant_lift::lift(FUNNELS, "funnels").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(FUNNELS, "funnels").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

fn looped() -> (Func, Lifted) {
    let l = recant_lift::lift(FUNNEL_LOOP, "funnel_loop").unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(FUNNEL_LOOP, "funnel_loop").unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// `%f0` (`fshl.i32`) is at 0..5, `%f1` (`fshr.i32`) at 5..9, `%fc` is folded
/// into its sole consumer (#648), `%t0` (`fshl.i16`) at 9..12, `%t1` (`fshr.i16`)
/// at 12..16.
const FSHR32: usize = 5;
const FSHL16: usize = 9;
const FSHR16: usize = 12;

fn changed(change: &dyn Fn(&mut Vec<Stmt>)) -> (Func, Lifted) {
    let (f, mut l) = funnels();
    assert!(check(&f, &l).is_ok(), "funnels passes");
    let body = &l.program.procs[0].body;
    let n = (body.len() - 1) / 2;
    let mut c = body[..n].to_vec();
    let copy = body[n].clone();
    change(&mut c);
    let mut body = c.clone();
    body.push(copy);
    body.extend(inv(&c).expect("no burn"));
    l.program.procs[0].body = body;
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    (f, l)
}

fn refuse_for(what: &str, why: &str, change: &dyn Fn(&mut Vec<Stmt>)) {
    let (f, l) = changed(change);
    let e = check(&f, &l).expect_err(what);
    assert!(e.contains(why), "{what}: {e}");
}

fn op_of(s: &mut Stmt) -> &mut UpdateOp {
    match &mut s.kind {
        StmtKind::Update { op, .. } => op,
        _ => panic!("not an update"),
    }
}

fn expr_of(s: &mut Stmt) -> &mut Expr {
    match &mut s.kind {
        StmtKind::Update { e, .. } => e,
        _ => panic!("not an update"),
    }
}

fn target(c: &[Stmt], k: usize) -> String {
    match &c[k].kind {
        StmtKind::Update { x, .. } => x.text.clone(),
        _ => panic!("not an update"),
    }
}

fn renamed(c: &mut [Stmt], from: &str, to: &str) {
    let by = |x: &str| (x == from).then(|| recant_lift::ops::var(to));
    for s in c {
        if let StmtKind::Update { x, e, .. } = &mut s.kind {
            if x.text == from {
                x.text = to.to_string();
            }
            *e = lift_rules::subst(e, &by);
        }
    }
}

#[test]
fn funnel_loop_and_straight_sum_pass_the_structural_check() {
    let (fl, ll) = looped();
    let found_loop = check(&fl, &ll).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        found_loop
            .lemmas
            .iter()
            .filter(|c| c.name == "lift-rule fshl" || c.name == "lift-rule fshr")
            .count(),
        2
    );
    // Splicing the one-expression sum in straight-line code passes `chosen`.
    let (f, l) = changed(&|c| {
        let t = target(c, 2);
        let a = match &c[4].kind {
            StmtKind::Update { e, .. } => match &e.kind {
                ExprKind::Bin(BinOp::Mul, diff, _) => match &diff.kind {
                    ExprKind::Bin(BinOp::Xor, a, _) => (**a).clone(),
                    _ => panic!("diff"),
                },
                _ => panic!("mul"),
            },
            _ => panic!("update"),
        };
        let b = expr_of(&mut c[2]).clone();
        let n = expr_of(&mut c[3]).clone();
        let arg = |e: Expr| recant_lift::ops::Arg { e, k: None };
        let sum = recant_lift::ops::funnel(
            recant_lift::llvm::Intrinsic::Fshl,
            32,
            &arg(a),
            &arg(b),
            &arg(n),
        );
        c.splice(0..5, [recant_lift::walk::update(UpdateOp::Xor, &t, sum)]);
    });
    let found = check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let fshl_n = found
        .lemmas
        .iter()
        .filter(|c| c.name == "lift-rule fshl")
        .count();
    assert_eq!(fshl_n, 4);
    let (f2, l2) = changed(&|c| {
        let t = target(c, FSHR32 + 2);
        let a = match &c[FSHR32 + 2].kind {
            StmtKind::Update { e, .. } => match &e.kind {
                ExprKind::Bin(BinOp::Xor, a, _) => (**a).clone(),
                _ => panic!("xor"),
            },
            _ => panic!("update"),
        };
        let b = match &c[FSHR32 + 2].kind {
            StmtKind::Update { e, .. } => match &e.kind {
                ExprKind::Bin(BinOp::Xor, _, and) => match &and.kind {
                    ExprKind::Bin(BinOp::And, diff, _) => match &diff.kind {
                        ExprKind::Bin(BinOp::Xor, _, b) => (**b).clone(),
                        _ => panic!("diff"),
                    },
                    _ => panic!("and"),
                },
                _ => panic!("xor"),
            },
            _ => panic!("update"),
        };
        let n = expr_of(&mut c[FSHR32 + 3]).clone();
        let arg = |e: Expr| recant_lift::ops::Arg { e, k: None };
        let sum = recant_lift::ops::funnel(
            recant_lift::llvm::Intrinsic::Fshr,
            32,
            &arg(a),
            &arg(b),
            &arg(n),
        );
        c.splice(
            FSHR32..FSHR32 + 4,
            [recant_lift::walk::update(UpdateOp::Xor, &t, sum)],
        );
    });
    assert!(check(&f2, &l2).is_ok());
}

#[test]
fn near_misses_of_a_stepped_funnel_shift_are_refused() {
    refuse_for("fshl.i32 2^k turned right", "`%f0`:", &|c| {
        *op_of(&mut c[1]) = UpdateOp::Rotr;
    });
    refuse_for("fshl.i32 word turned right", "`%f0`:", &|c| {
        *op_of(&mut c[3]) = UpdateOp::Rotr;
    });
    refuse_for("fshl.i32 step missing", "`%f0`:", &|c| {
        c.remove(4);
    });
    refuse_for("fshr.i32 word turned left", "`%f1`:", &|c| {
        *op_of(&mut c[FSHR32 + 3]) = UpdateOp::Rotl;
    });
    refuse_for("fshl.i16 amount mask altered", "`%t0`:", &|c| {
        if let ExprKind::Bin(BinOp::And, _, m) = &mut expr_of(&mut c[FSHL16 + 1]).kind {
            **m = recant_lift::ops::lit(7);
        }
    });
    refuse_for("fshr.i16 turn altered", "`%t1`:", &|c| {
        *op_of(&mut c[FSHR16 + 3]) = UpdateOp::Rotl;
    });
    refuse_for("reused 2^k ancilla", "`%f1`:", &|c| {
        let (m0, m1) = (target(c, 0), target(c, FSHR32));
        renamed(&mut c[FSHR32..FSHR32 + 4], &m1, &m0);
    });
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_funnel_lemma_proves_and_mutated_templates_are_refuted() {
    let z3 = crate::support::z3();
    for (f, l) in [funnels(), looped()] {
        let mut certs: Vec<Certificate> = check(&f, &l)
            .expect("checked")
            .lemmas
            .into_iter()
            .filter(|c| c.name == "lift-rule fshl" || c.name == "lift-rule fshr")
            .collect();
        certs.sort_by(|a, b| a.query.cmp(&b.query));
        certs.dedup_by(|a, b| a.query == b.query);
        for c in &certs {
            let v = cert::prove(&z3, c).expect("ran z3");
            assert_eq!(v.outcome, Outcome::Proved, "{}: {:?}", c.name, v.outcome);
        }
    }
    let (f, _) = funnels();
    let refute = |name: &str, edit: &dyn Fn(&mut Vec<Stmt>)| {
        let i = f.blocks[0]
            .insts
            .iter()
            .find(|i| i.name.as_deref() == Some(name))
            .expect("inst");
        let mut m = lift_rules::matched(i).expect("matched");
        let recant_lift::rules::Form::Funnel(op) = m.rule.form else {
            panic!("not funnel");
        };
        let x = |k: usize| recant_lift::ops::Arg {
            e: recant_lift::ops::var(&lift_rules::operand(k)),
            k: None,
        };
        let mut bad = recant_smt::lift_shift::funnel_template(op, i.width, &x(0), &x(1), &x(2));
        edit(&mut bad);
        m.template = Template::Shift(bad);
        let lemma = lift_rules::lemmas(i, &m).expect("lemma").remove(0);
        let v = cert::prove(&z3, &lemma).expect("ran z3");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name}: {:?}",
            v.outcome
        );
    };
    refute("f0", &|s| *op_of(&mut s[3]) = UpdateOp::Rotr);
    refute("f0", &|s| {
        s.pop();
    });
    refute("f1", &|s| *op_of(&mut s[3]) = UpdateOp::Rotl);
    refute("u0", &|s| {
        let e = expr_of(&mut s[2]);
        if let ExprKind::Bin(BinOp::And, word, _) = &e.kind {
            *e = (**word).clone();
        }
    });
    refute("t0", &|s| {
        if let ExprKind::Bin(BinOp::And, word, _) = &mut expr_of(&mut s[2]).kind
            && let ExprKind::Shift(_, _, k) = &mut word.kind
        {
            *k = 15;
        }
    });
    refute("u1", &|s| *op_of(&mut s[3]) = UpdateOp::Rotl);
}

const SELF_ROTATE: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @self_rotate(i32 noundef %x, i32 noundef %n) unnamed_addr {
start:
  %l = tail call i32 @llvm.fshl.i32(i32 %x, i32 %x, i32 %n)
  %r = tail call i32 @llvm.fshr.i32(i32 %x, i32 %x, i32 %n)
  %t = xor i32 %l, %r
  %out = add i32 %t, %x
  ret i32 %out
}
"#;

#[test]
fn self_rotate_32_bit_funnel_shifts_omit_power_scratch_and_pass_structural_check() {
    let l = recant_lift::lift(SELF_ROTATE, "self_rotate").expect("lifts");
    let f = llvm_ir::read(SELF_ROTATE, "self_rotate").expect("reads");
    assert!(
        !l.program.vars.iter().any(|v| v.text.contains("shift")),
        "expected no shift power scratch ancilla, got vars: {:?}",
        l.program.vars.iter().map(|v| &v.text).collect::<Vec<_>>()
    );
    let checked = check(&f, &l).expect("structural check passes");
    let c = recant_mir::wf::check(&l.module).expect("wf");
    for (x, n) in [
        (0x1234_5678u32, 7u32),
        (0xdead_beef, 0),
        (0x8000_0001, 31),
        (42, 37),
    ] {
        let want = (x.rotate_left(n & 31) ^ x.rotate_right(n & 31)).wrapping_add(x);
        let mut st = vec![0u32; l.module.vars.len()];
        st[0] = x;
        st[1] = n;
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 64, 64, &st).expect("fwd");
        assert_eq!(end[l.outputs[0]], want, "x={x:#x} n={n}");
        assert_eq!(
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 64, 64, &end),
            Ok(st),
            "backward x={x:#x} n={n}"
        );
    }
    assert!(
        checked
            .lemmas
            .iter()
            .any(|q| q.name == "lift-rule fshl" && q.query.contains("same_b1")),
        "expected fshl self-rotate lemma"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn self_rotate_32_bit_funnel_shift_lemmas_prove_with_z3() {
    let z3 = crate::support::z3();
    let l = recant_lift::lift(SELF_ROTATE, "self_rotate").expect("lifts");
    let f = llvm_ir::read(SELF_ROTATE, "self_rotate").expect("reads");
    let checked = check(&f, &l).expect("structural check");
    for c in &checked.lemmas {
        if c.name == "lift-rule fshl" || c.name == "lift-rule fshr" {
            let v = cert::prove(&z3, c).expect("z3");
            assert_eq!(v.outcome, Outcome::Proved, "{}: {:?}", c.name, v.outcome);
        }
    }
}
