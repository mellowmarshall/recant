//! Determinism, canonical memoization, and work-meter parity tests for
//! parallel e-graph update saturation and linear-region optimization (#2459).

use recant_meter::{Unit, measure};
use recant_mir::ir::{BinOp, Block, Expr, Instr, Link, Module, Proc, ShiftOp, UpdateOp, Value};
use recant_mir::print::print;
use recant_opt::extract::Choice;
use recant_opt::shape::Shape;
use recant_opt::{pass, pipeline, updates};
use std::path::Path;
use std::sync::Arc;

fn load_rc(rel: &str) -> Module {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let ast =
        recant_syntax::parse_file_checked(&path, &src).unwrap_or_else(|d| panic!("{rel}: {d:?}"));
    recant_mir::lower::lower(&ast).unwrap_or_else(|e| panic!("{rel}: {e:?}"))
}

fn lower_inline(src: &str) -> Module {
    let ast = recant_syntax::parse_checked(src).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&ast).unwrap_or_else(|e| panic!("{e:?}"))
}

#[test]
fn canonical_shape_preserves_repeated_values_constants_and_instantiation() {
    let e_rep_a = Expr::Bin(
        BinOp::Add,
        Box::new(Expr::Bin(
            BinOp::Xor,
            Box::new(Expr::Val(Value(7))),
            Box::new(Expr::Val(Value(3))),
        )),
        Box::new(Expr::Val(Value(7))),
    );
    let e_rep_b = Expr::Bin(
        BinOp::Add,
        Box::new(Expr::Bin(
            BinOp::Xor,
            Box::new(Expr::Val(Value(99))),
            Box::new(Expr::Val(Value(12))),
        )),
        Box::new(Expr::Val(Value(99))),
    );
    let e_distinct = Expr::Bin(
        BinOp::Add,
        Box::new(Expr::Bin(
            BinOp::Xor,
            Box::new(Expr::Val(Value(99))),
            Box::new(Expr::Val(Value(12))),
        )),
        Box::new(Expr::Val(Value(44))),
    );
    let s_a = Shape::of(&e_rep_a);
    let s_b = Shape::of(&e_rep_b);
    let s_d = Shape::of(&e_distinct);
    assert_eq!(s_a.expr, s_b.expr);
    assert_ne!(s_a.expr, s_d.expr);

    let canonical_choice = Choice::Operand(Expr::Bin(
        BinOp::Xor,
        Box::new(Expr::Val(Value(1))),
        Box::new(Expr::Shift(ShiftOp::Left, Box::new(Expr::Val(Value(0))), 1)),
    ));
    let inst_b = s_b.back(&canonical_choice);
    assert_eq!(
        inst_b,
        Choice::Operand(Expr::Bin(
            BinOp::Xor,
            Box::new(Expr::Val(Value(12))),
            Box::new(Expr::Shift(
                ShiftOp::Left,
                Box::new(Expr::Val(Value(99))),
                1
            )),
        ))
    );
    assert_eq!(s_b.back(&Choice::Drop), Choice::Drop);
}

#[test]
fn multi_op_canonical_dedup_matches_serial_and_preserves_exact_choices() {
    let src = "\
a b c d e f
procedure main
  a += (b * 4) + (c ^ c);
  b -= (a * 4) + (d ^ d);
  c ^= (a * 4) + (e ^ e);
  d += (a & f) ^ (b & f);
  e ^= (b & f) ^ (c & f);
  f += (a | 0) ^ (b ^ 0);
  a += (b << 2) << 3;
  b ^= (c << 2) << 3;
  c += (d * 8) ^ (d * 8);
  d ^= (e * 8) ^ (e * 8);
  e += (a + 16) + 16;
  f rotl= (b + 16) + 16;
  a += (c + 16) + 17;
  b += (d * 4) + (e ^ e)
";
    let m = lower_inline(src);
    let ((m1, log1), w1) = measure(|| updates::optimize_with_workers(&m, 1));
    let ((m4, log4), w4) = measure(|| updates::optimize_with_workers(&m, 4));
    let ((ma, loga), wa) = measure(|| updates::optimize(&m));
    assert_eq!(m1, m4);
    assert_eq!(m1, ma);
    assert_eq!(print(&m1), print(&m4));
    assert_eq!(log1, log4);
    assert_eq!(log1, loga);
    assert_eq!(w1, w4);
    assert_eq!(w1, wa);
    assert!(w1.get(Unit::Egraph) > 0);
    assert!(log1.iter().any(|s| s.accepted));
    assert_ne!(m1, m);
}

#[test]
fn updates_serial_vs_parallel_parity_on_real_benchmarks() {
    for rel in [
        "spec/lang/examples/expressions.rc",
        "spec/lang/ed2027/wide_ops.rc",
        "spec/lang/examples/scoped/sha2.rc",
        "spec/lang/examples/scoped/aes.rc",
    ] {
        let m = load_rc(rel);
        let ((m1, log1), w1) = measure(|| updates::optimize_with_workers(&m, 1));
        let ((m4, log4), w4) = measure(|| updates::optimize_with_workers(&m, 4));
        assert_eq!(m1, m4, "{rel}: module mismatch");
        assert_eq!(print(&m1), print(&m4), "{rel}: printed R-MIR mismatch");
        assert_eq!(log1, log4, "{rel}: saturated log mismatch");
        assert_eq!(w1, w4, "{rel}: meter work mismatch");
    }
}

#[test]
fn pass_serial_vs_parallel_parity_on_synthetic_and_real_modules() {
    let mut blocks = Vec::new();
    for k in 0..6u32 {
        let base = k * 20;
        let head = if k == 0 {
            Link::Ends(
                vec![
                    Value(base),
                    Value(base + 1),
                    Value(base + 2),
                    Value(base + 3),
                ]
                .into(),
            )
        } else {
            Link::Jump(
                recant_mir::ir::Label(k - 1),
                vec![
                    Value(base),
                    Value(base + 1),
                    Value(base + 2),
                    Value(base + 3),
                ]
                .into(),
            )
        };
        let tail_vals = vec![
            Value(base + 6),
            Value(base + 5),
            Value(base + 7),
            Value(base + 8),
        ];
        let tail = if k == 5 {
            Link::Ends(tail_vals.into())
        } else {
            Link::Jump(recant_mir::ir::Label(k), tail_vals.into())
        };
        let body = vec![
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(base + 4),
                src: Value(base),
                e: Expr::Val(Value(base + 1)),
            },
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(base + 5),
                src: Value(base + 1),
                e: Expr::Val(Value(base + 4)),
            },
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(base + 6),
                src: Value(base + 4),
                e: Expr::Val(Value(base + 5)),
            },
            Instr::Update {
                op: UpdateOp::Rotl,
                dst: Value(base + 7),
                src: Value(base + 2),
                e: Expr::Lit(5 + k),
            },
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(base + 8),
                src: Value(base + 3),
                e: Expr::Shift(
                    ShiftOp::Left,
                    Box::new(Expr::Val(Value(base + 7))),
                    1 + (k % 3),
                ),
            },
        ];
        blocks.push(Arc::new(Block { head, body, tail }));
    }
    let synthetic = Module {
        vars: vec!["a".into(), "b".into(), "c".into(), "d".into()],
        procs: Vec::new(),
        main: Proc {
            name: "main".into(),
            borrowed: Vec::new(),
            blocks,
        },
    };
    let ((s1, r1), ws1) = measure(|| pass::optimize_with_workers(&synthetic, 1));
    let ((s4, r4), ws4) = measure(|| pass::optimize_with_workers(&synthetic, 4));
    assert_eq!(s1, s4);
    assert_eq!(print(&s1), print(&s4));
    assert_eq!(r1, r4);
    assert_eq!(ws1, ws4);
    assert!(r1.iter().any(|r| r.accepted));

    for rel in [
        "spec/lang/examples/linear_layer.rc",
        "spec/lang/examples/scoped/chacha20_block.rc",
        "spec/lang/examples/scoped/fft8_q15.rc",
        "spec/lang/examples/scoped/sha2.rc",
    ] {
        let m = load_rc(rel);
        let ((m1, l1), w1) = measure(|| pass::optimize_with_workers(&m, 1));
        let ((m4, l4), w4) = measure(|| pass::optimize_with_workers(&m, 4));
        assert_eq!(m1, m4, "{rel}: module mismatch");
        assert_eq!(print(&m1), print(&m4), "{rel}: printed R-MIR mismatch");
        assert_eq!(l1, l4, "{rel}: region log mismatch");
        assert_eq!(w1, w4, "{rel}: meter work mismatch");
    }
}

#[test]
fn pipeline_serial_vs_parallel_parity_on_benchmarks_parked_and_contracts() {
    for rel in [
        "spec/bench/bitonic8.rc",
        "spec/bench/chacha20_uncall.rc",
        "spec/lang/examples/scoped/bitonic8.rc",
        "spec/lang/examples/scoped/chacha20_block.rc",
        "spec/lang/examples/scoped/fft8_q15.rc",
        "spec/lang/examples/scoped/sha2.rc",
        "spec/lang/ed2027/wide_ops.rc",
    ] {
        let m = load_rc(rel);
        let ((m1, rep1), w1) = measure(|| pipeline::optimize_with_workers(&m, 1));
        let ((m4, rep4), w4) = measure(|| pipeline::optimize_with_workers(&m, 4));
        let ((ma, repa), wa) = measure(|| pipeline::optimize(&m));
        assert_eq!(m1, m4, "{rel}: 1t vs 4t module mismatch");
        assert_eq!(m1, ma, "{rel}: 1t vs auto module mismatch");
        assert_eq!(
            print(&m1),
            print(&m4),
            "{rel}: 1t vs 4t printed R-MIR mismatch"
        );
        assert_eq!(rep1, rep4, "{rel}: 1t vs 4t report mismatch");
        assert_eq!(rep1, repa, "{rel}: 1t vs auto report mismatch");
        assert_eq!(w1, w4, "{rel}: 1t vs 4t meter mismatch");
        assert_eq!(w1, wa, "{rel}: 1t vs auto meter mismatch");
    }

    let contract_mod = lower_inline(
        "\
x y z
procedure main
  x ^= (y ^ 128) < 128;
  z ^= x << 3;
  z rotl= 5;
  x <=> z
",
    );
    let zero = [0, 0xffff_ff00, 0];
    let ((c1, cr1), cw1) =
        measure(|| pipeline::optimize_under_with_workers(&contract_mod, &zero, 1));
    let ((c4, cr4), cw4) =
        measure(|| pipeline::optimize_under_with_workers(&contract_mod, &zero, 4));
    assert_eq!(c1, c4);
    assert_eq!(cr1, cr4);
    assert_eq!(cw1, cw4);
}

#[test]
fn agrees_memo_preserves_exact_interp_work_and_verdict_across_repeated_regions() {
    let one = lower_inline(
        "\
a b
procedure main
  a ^= b;
  b ^= a;
  a ^= b
",
    );
    let two = lower_inline(
        "\
a b
procedure main
  a ^= b;
  b ^= a;
  a ^= b;
  a += 1;
  a ^= b;
  b ^= a;
  a ^= b
",
    );
    let ((_, r1), w1) = measure(|| pass::optimize_with_workers(&one, 1));
    let ((_, r2_1), w2_1) = measure(|| pass::optimize_with_workers(&two, 1));
    let ((_, r2_4), w2_4) = measure(|| pass::optimize_with_workers(&two, 4));
    assert_eq!(r1.len(), 1);
    assert!(r1[0].accepted);
    assert_eq!(r2_1.len(), 2);
    assert!(r2_1.iter().all(|r| r.accepted));
    assert_eq!(r2_1, r2_4);
    assert_eq!(w2_1, w2_4);
    assert_eq!(
        w2_1.get(Unit::Interp),
        w1.get(Unit::Interp) * 2,
        "memoized agrees_under must replay exact Interp work on cache hits"
    );
}
