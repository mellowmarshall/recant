//! Tests for dead pure folding, zero-cost atoms, single-use return folding,
//! cross-block/same-block pure pinning against `straight`, additive fresh
//! updates, and loop-cut header preservation (#648, #672).

use recant_ast::ast::{Stmt, StmtKind, UpdateOp};

const PURE_PIN_IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @pure_pin(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %m = and i32 %a, 1
  %s = add i32 %a, %b
  %out = xor i32 %s, %m
  ret i32 %out
}
"#;

const ADDITIVE_ANCILLA_IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @additive_ancilla(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %p = mul i32 %a, %b
  %q = add i32 %p, %a
  %r = xor i32 %p, %b
  %out = xor i32 %q, %r
  ret i32 %out
}
"#;

#[test]
fn pure_pin_guards_live_operand_against_in_place_overwrite() {
    let l = recant_lift::lift(PURE_PIN_IR, "pure_pin").expect("lifts");
    // `%m` folds pure into `%out` without an ancilla, pinning `%a` so `%s`
    // cannot overwrite `%a`'s variable in place before `%out` reads `%m`.
    assert!(!l.values.contains_key("m"), "single-use `and` folds pure");
    let a_var = &l.program.vars[0].text;
    assert_ne!(
        l.values.get("s").map(String::as_str),
        Some(a_var.as_str()),
        "`%s` must not overwrite pinned `%a` in place"
    );
    let c = l.checked().expect("wf");
    for (a, b) in [(0u32, 0u32), (1, 5), (0xffff_ffff, 7), (42, 99)] {
        let want = a.wrapping_add(b) ^ (a & 1);
        let start = l.store(&[a, b]);
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("ok");
        assert_eq!(end[l.outputs[0]], want, "({a}, {b})");
        let back =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 4, 0, &end).expect("ok");
        assert_eq!(back, start, "backward ({a}, {b})");
    }
}

#[test]
fn fresh_32bit_mul_ancilla_uses_additive_update() {
    let l = recant_lift::lift(ADDITIVE_ANCILLA_IR, "additive_ancilla").expect("lifts");
    let body = &l.program.procs[0].body;
    let p_var = &l.values["p"];
    assert!(
        body.iter().any(|s| matches!(
            &s.kind,
            StmtKind::Update {
                op: UpdateOp::Add,
                x,
                ..
            } if &x.text == p_var
        )),
        "fresh 32-bit mul ancilla emits `+=`"
    );
}

#[test]
fn dead_pure_chain_folds_away_and_pins_intermediate_operands() {
    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @dead_chain(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %d1 = add i32 %a, 7
  %s = add i32 %a, %b
  %d2 = mul i32 %d1, %b
  %out = xor i32 %s, %b
  ret i32 %out
}
"#;
    let l = recant_lift::lift(ir, "dead_chain").expect("lifts");
    assert!(
        !l.values.contains_key("d1"),
        "dead `%d1` allocates no ancilla"
    );
    assert!(
        !l.values.contains_key("d2"),
        "dead `%d2` allocates no ancilla"
    );
    assert!(
        !l.values.contains_key("out"),
        "single-use return `%out` folds into output copy"
    );
    // `%s` must not overwrite `%a` in place because dead `%d1` reads `%a`
    // and `%d2` reads `%d1` after `%s` (checked by `lift_struct`).
    let a_var = &l.program.vars[0].text;
    assert_ne!(
        l.values.get("s").map(String::as_str),
        Some(a_var.as_str()),
        "`%s` must respect `%d1`'s pin on `%a` until `%d2`"
    );
    let c = l.checked().expect("wf");
    for (a, b) in [(0u32, 0u32), (12, 34), (u32::MAX, 9)] {
        let start = l.store(&[a, b]);
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("fwd");
        assert_eq!(end[l.outputs[0]], a.wrapping_add(b) ^ b);
        let back =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 4, 0, &end).expect("bwd");
        assert_eq!(back, start);
    }
}

#[test]
fn atom_cross_block_pin_and_folded_zero_phi_copy() {
    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @atom_phi(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %f = add i32 %a, 0
  %z = and i32 %b, 0
  %c = icmp eq i32 %b, 0
  br i1 %c, label %yes, label %no

yes:
  %y = add i32 %a, 5
  %y2 = xor i32 %y, %f
  br label %join

no:
  br label %join

join:
  %p = phi i32 [ %y2, %yes ], [ %z, %no ]
  ret i32 %p
}
"#;
    let l = recant_lift::lift(ir, "atom_phi").expect("lifts");
    assert!(!l.values.contains_key("f"), "`add %a, 0` folds as var atom");
    assert!(
        !l.values.contains_key("z"),
        "`and %b, 0` folds as zero atom"
    );
    // Cross-block `%f` pins `%a`'s variable so `%y` cannot overwrite `%a` in `yes`.
    let a_var = &l.program.vars[0].text;
    assert_ne!(
        l.values.get("y").map(String::as_str),
        Some(a_var.as_str()),
        "`%y` must not overwrite pinned `%a`"
    );
    // The `no` arm receives folded literal 0 into `%p` and emits no copy statement.
    let no_arm = l.program.procs[0]
        .body
        .iter()
        .find_map(|s| match &s.kind {
            StmtKind::If { f, .. } => Some(f),
            _ => None,
        })
        .expect("if stmt");
    assert!(
        no_arm.is_empty(),
        "folded zero phi arm emits no copy: {no_arm:?}"
    );
    let c = l.checked().expect("wf");
    for (a, b) in [(10u32, 0u32), (10, 1), (0xffff_ffff, 0), (42, 7)] {
        let want = if b == 0 { a.wrapping_add(5) ^ a } else { 0 };
        let start = l.store(&[a, b]);
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("fwd");
        assert_eq!(end[l.outputs[0]], want, "({a}, {b})");
        let back =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 4, 0, &end).expect("bwd");
        assert_eq!(back, start);
    }
}

#[test]
fn return_fold_uses_add_for_sum_and_xor_for_boolean_select() {
    let sum_ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @ret_mul(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %s = mul i32 %a, %b
  ret i32 %s
}
"#;
    let ls = recant_lift::lift(sum_ir, "ret_mul").expect("lifts");
    assert_eq!(ls.stats.ancillas, 0);
    assert!(matches!(
        ls.program.procs[0].body.as_slice(),
        [Stmt {
            kind: StmtKind::Update {
                op: UpdateOp::Add,
                ..
            },
            ..
        }]
    ));

    let sel_ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @ret_bool_sel(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %c = icmp eq i32 %a, %b
  %r = select i1 %c, i32 %a, i32 0
  ret i32 %r
}
"#;
    let lb = recant_lift::lift(sel_ir, "ret_bool_sel").expect("lifts");
    assert_eq!(lb.stats.ancillas, 0);
    assert!(
        matches!(
            lb.program.procs[0].body.as_slice(),
            [Stmt {
                kind: StmtKind::Update {
                    op: UpdateOp::Xor,
                    ..
                },
                ..
            }]
        ),
        "boolean-product select must keep `^=` so backend lowers via NEG+ANDX, not MAC"
    );
}

#[test]
fn looped_function_keeps_cross_cut_atom_in_header_and_folds_same_block_dead() {
    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @loop_atom(i32 noundef %a, i32 noundef %n) unnamed_addr {
start:
  %dead = add i32 %a, 99
  %kept = add i32 %a, 0
  br label %loop

loop:
  %i = phi i32 [ 0, %start ], [ %i1, %loop ]
  %acc = phi i32 [ 0, %start ], [ %acc1, %loop ]
  %acc1 = add i32 %acc, %kept
  %i1 = add i32 %i, 1
  %done = icmp eq i32 %i1, %n
  br i1 %done, label %exit, label %loop

exit:
  ret i32 %acc1
}
"#;
    let l = recant_lift::lift(ir, "loop_atom").expect("lifts");
    assert!(!l.values.contains_key("dead"), "same-block dead inst folds");
    assert!(
        l.values.contains_key("kept"),
        "cross-loop-cut atom stays in an ancilla for sim_lift's header"
    );
    assert!(
        l.headers[0]
            .holds
            .contains(&recant_lift::relation::Holds::Value("kept".into())),
        "loop header must name `%kept`"
    );
}

#[test]
fn narrow_xor_updates_in_place_after_pure_fold_and_keeps_narrow_add_bennett() {
    // Multi-use `xor i8`: cannot fold pure, so narrow `straight` updates `%a`
    // in place without allocating an ancilla for `%x`.
    let xor_ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @narrow_xor(i8 noundef %a, i8 noundef %b) unnamed_addr {
start:
  %x = xor i8 %a, %b
  %z = zext i8 %x to i32
  %y = xor i8 %x, -1
  %w = zext i8 %y to i32
  %r = add i32 %z, %w
  ret i32 %r
}
"#;
    let l = recant_lift::lift(xor_ir, "narrow_xor").expect("lifts");
    let a_var = l.program.vars[0].text.clone();
    assert_eq!(
        l.values.get("x").map(String::as_str),
        Some(a_var.as_str()),
        "multi-use `xor i8` updates dead `%a` in place"
    );
    assert!(
        !l.values.contains_key("y"),
        "single-use `xor i8 %x, -1` folds pure instead of emitting statements"
    );
    assert_eq!(l.stats.ancillas, 0);
    let c = l.checked().expect("wf");
    for (a, b) in [(0u32, 0u32), (0xff, 0x55), (0xab, 0xcd), (1, 254)] {
        let x = (a ^ b) & 0xff;
        let want = x + (x ^ 0xff);
        let start = l.store(&[a, b]);
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("fwd");
        assert_eq!(end[l.outputs[0]], want, "({a}, {b})");
        let back =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 4, 0, &end).expect("bwd");
        assert_eq!(back, start, "bwd ({a}, {b})");
    }

    // Multi-use `add i8`: cannot carry safely in 32-bit in-place update, so it
    // stays Bennett and allocates its own ancilla.
    let add_ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @narrow_add(i8 noundef %a, i8 noundef %b) unnamed_addr {
start:
  %x = add i8 %a, %b
  %z = zext i8 %x to i32
  %y = xor i8 %x, -1
  %w = zext i8 %y to i32
  %r = add i32 %z, %w
  ret i32 %r
}
"#;
    let la = recant_lift::lift(add_ir, "narrow_add").expect("lifts");
    let a_var = la.program.vars[0].text.clone();
    assert_ne!(
        la.values.get("x").map(String::as_str),
        Some(a_var.as_str()),
        "`add i8` must not update in place"
    );
    assert_eq!(la.stats.ancillas, 1);
}

#[test]
fn i1_var_and_multi_use_selects_lower_via_cswap_without_mac() {
    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @sel_i1_forms(i1 noundef %c, i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %g = select i1 %c, i32 %a, i32 %b
  %zt = select i1 %c, i32 0, i32 %b
  %zf = select i1 %c, i32 %a, i32 0
  %cmp = icmp ult i32 %a, %b
  %m1 = select i1 %cmp, i32 %g, i32 %zt
  %m2 = select i1 %cmp, i32 %zf, i32 %b
  %out = xor i32 %m1, %m2
  ret i32 %out
}

define noundef i32 @sel_aliased(i1 noundef %c, i1 noundef %a) unnamed_addr {
start:
  %r1 = select i1 %c, i1 %c, i1 %a
  %r2 = select i1 %c, i1 %a, i1 %c
  %r3 = select i1 %c, i1 %c, i1 false
  %r4 = select i1 %c, i1 false, i1 %c
  %x1 = xor i1 %r1, %r2
  %x2 = xor i1 %r3, %r4
  %x = xor i1 %x1, %x2
  %out = zext i1 %x to i32
  ret i32 %out
}
"#;
    let l = recant_lift::lift(ir, "sel_i1_forms").expect("lifts sel_i1_forms");
    let c = l.checked().expect("wf");
    let b = recant_backend::compile(&c).expect("compiles");
    assert!(b.asm.contains("CSWAP "), "expected CSWAP:\n{}", b.asm);
    assert!(!b.asm.contains("MAC "), "unexpected MAC:\n{}", b.asm);
    for (cv, av, bv) in [(0u32, 3u32, 9u32), (1, 3, 9), (0, 9, 3), (1, 9, 3)] {
        let g = if cv != 0 { av } else { bv };
        let zt = if cv != 0 { 0 } else { bv };
        let zf = if cv != 0 { av } else { 0 };
        let m1 = if av < bv { g } else { zt };
        let m2 = if av < bv { zf } else { bv };
        let want = m1 ^ m2;
        let start = l.store(&[cv, av, bv]);
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("fwd");
        assert_eq!(end[l.outputs[0]], want, "({cv}, {av}, {bv})");
        assert_eq!(
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 4, 0, &end),
            Ok(start.clone())
        );
        assert_eq!(
            b.run(b.load(&start, recant_emu::machine::Dir::Forward), 100_000),
            recant_backend::exec::Outcome::Done(end.clone())
        );
        assert_eq!(
            b.run(b.load(&end, recant_emu::machine::Dir::Backward), 100_000),
            recant_backend::exec::Outcome::Done(start)
        );
    }

    let la = recant_lift::lift(ir, "sel_aliased").expect("lifts sel_aliased");
    let ca = la.checked().expect("wf");
    let ba = recant_backend::compile(&ca).expect("compiles");
    assert!(!ba.asm.contains("MAC "), "unexpected MAC:\n{}", ba.asm);
    for (cv, av) in [(0u32, 0u32), (0, 1), (1, 0), (1, 1)] {
        let r1 = if cv != 0 { cv } else { av };
        let r2 = if cv != 0 { av } else { cv };
        let r3 = if cv != 0 { cv } else { 0 };
        let r4 = if cv != 0 { 0 } else { cv };
        let want = (r1 ^ r2 ^ r3 ^ r4) & 1;
        let start = la.store(&[cv, av]);
        let end =
            recant_mir::interp::run(&ca, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("fwd");
        assert_eq!(end[la.outputs[0]], want, "aliased ({cv}, {av})");
        assert_eq!(
            ba.run(ba.load(&start, recant_emu::machine::Dir::Forward), 100_000),
            recant_backend::exec::Outcome::Done(end.clone())
        );
        assert_eq!(
            ba.run(ba.load(&end, recant_emu::machine::Dir::Backward), 100_000),
            recant_backend::exec::Outcome::Done(start)
        );
    }
}

#[test]
fn const_arm_select_simplifications_cover_equal_complement_pow2_and_narrow_guards() {
    use recant_ast::ast::BinOp;
    use recant_ast::ast::Expr;
    use recant_ast::ast::ExprKind;
    use recant_ast::ast::ShiftOp;
    use recant_ast::span::Span;
    use recant_lift::ops::{Arg, bin, lit, not, select, select_args, var};

    let c = Arg {
        e: var("c"),
        k: None,
    };
    let k = |v: u32| Arg {
        e: lit(v),
        k: Some(v),
    };
    let nn = || not(not(var("c")));
    let shl = |a: Expr, n: u32| Expr {
        kind: ExprKind::Shift(ShiftOp::Left, Box::new(a), n),
        span: Span::default(),
    };

    assert_eq!(select_args(&c, &k(7), &k(7)), lit(7));
    assert_eq!(
        select_args(&c, &k(u32::MAX), &k(0)),
        bin(BinOp::Sub, lit(0), nn())
    );
    assert_eq!(
        select_args(&c, &k(0), &k(u32::MAX)),
        bin(BinOp::Sub, lit(0), not(var("c")))
    );
    assert_eq!(
        select_args(&c, &k(0x7fff_ffff), &k(0x8000_0000)),
        bin(BinOp::Xor, lit(0x8000_0000), bin(BinOp::Sub, lit(0), nn()))
    );
    assert_eq!(select_args(&c, &k(1), &k(0)), nn());
    assert_eq!(select_args(&c, &k(0), &k(1)), bin(BinOp::Xor, lit(1), nn()));
    assert_eq!(select_args(&c, &k(16), &k(0)), shl(nn(), 4));
    assert_eq!(
        select_args(&c, &k(0), &k(1 << 30)),
        bin(BinOp::Xor, lit(1 << 30), shl(nn(), 30))
    );
    assert_eq!(
        select_args(&c, &k(17), &k(1)),
        bin(BinOp::Xor, lit(1), shl(nn(), 4))
    );
    // Non-power-of-two, non-complement pair keeps `select` (CSWAP shape).
    assert_eq!(
        select_args(&c, &k(32), &k(16)),
        select(var("c"), lit(32), lit(16))
    );
    // Folded literals with `k: None` must not fire `k`-based rules.
    let no_k = |v: u32| Arg { e: lit(v), k: None };
    assert_eq!(
        select_args(&c, &no_k(17), &no_k(1)),
        select(var("c"), lit(17), lit(1))
    );

    let ir = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @const_selects(i1 noundef %c) unnamed_addr {
start:
  %sat = select i1 %c, i32 2147483647, i32 -2147483648
  %all = select i1 %c, i32 -1, i32 0
  %inv = select i1 %c, i32 0, i32 -1
  %bit = select i1 %c, i32 17, i32 1
  %hi = select i1 %c, i32 1073741824, i32 0
  %gen = select i1 %c, i32 32, i32 16
  %n8 = select i1 %c, i8 -1, i8 0
  %n8z = zext i8 %n8 to i32
  %x1 = xor i32 %sat, %all
  %x2 = xor i32 %inv, %bit
  %x3 = xor i32 %hi, %gen
  %x4 = xor i32 %x1, %x2
  %x5 = xor i32 %x3, %n8z
  %out = xor i32 %x4, %x5
  ret i32 %out
}
"#;
    let l = recant_lift::lift(ir, "const_selects").expect("lifts");
    let c = l.checked().expect("wf");
    let b = recant_backend::compile(&c).expect("compiles");
    assert!(!b.asm.contains("MAC "), "unexpected MAC:\n{}", b.asm);
    for cv in [0u32, 1] {
        let sat = if cv != 0 { 0x7fff_ffffu32 } else { 0x8000_0000 };
        let all = if cv != 0 { u32::MAX } else { 0 };
        let inv = if cv != 0 { 0 } else { u32::MAX };
        let bit = if cv != 0 { 17 } else { 1 };
        let hi = if cv != 0 { 1 << 30 } else { 0 };
        let general = if cv != 0 { 32 } else { 16 };
        let n8 = if cv != 0 { 0xff } else { 0 };
        let want = sat ^ all ^ inv ^ bit ^ hi ^ general ^ n8;
        let start = l.store(&[cv]);
        let end =
            recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start).expect("fwd");
        assert_eq!(end[l.outputs[0]], want, "cv={cv}");
        assert_eq!(
            b.run(b.load(&start, recant_emu::machine::Dir::Forward), 100_000),
            recant_backend::exec::Outcome::Done(end.clone())
        );
        assert_eq!(
            b.run(b.load(&end, recant_emu::machine::Dir::Backward), 100_000),
            recant_backend::exec::Outcome::Done(start)
        );
    }
}
