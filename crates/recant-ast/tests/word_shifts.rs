#![doc = "Word-shift core lowering and Bend execution checks."]

use recant_ast::ast::{
    BinOp, Expr, ExprKind, Name, Procedure, Program, ShiftOp, Stmt, StmtKind, UpdateOp,
};
#[cfg(feature = "opt-in")]
use recant_ast::corebend::exec_all;
use recant_ast::corebend::{self, Exec};
use recant_ast::diag::Code;
use recant_ast::lower::lower;
#[cfg(feature = "opt-in")]
use recant_ast::runs::Outcome;
use recant_ast::span::Span;

fn name(text: &str) -> Name {
    Name {
        text: text.to_string(),
        span: Span::default(),
    }
}

fn var(text: &str) -> Expr {
    Expr {
        kind: ExprKind::Var(name(text)),
        span: Span::default(),
    }
}

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr {
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
        span: Span::default(),
    }
}

fn shift(op: ShiftOp, a: Expr, k: u32) -> Expr {
    Expr {
        kind: ExprKind::Shift(op, Box::new(a), k),
        span: Span::default(),
    }
}

fn upd(op: UpdateOp, x: &str, e: Expr) -> Stmt {
    Stmt {
        kind: StmtKind::Update { op, x: name(x), e },
        span: Span::default(),
    }
}

fn program(vars: &[&str], body: Vec<Stmt>) -> Program {
    Program {
        vars: vars.iter().map(|v| name(v)).collect(),
        procs: vec![Procedure {
            name: name("main"),
            body,
            span: Span::default(),
        }],
        span: Span::default(),
    }
}

#[test]
fn lowers_word_shifts_and_preserves_literal_shifts() {
    let p = program(
        &["a", "k", "out"],
        vec![
            upd(UpdateOp::Xor, "out", bin(BinOp::Shl, var("a"), var("k"))),
            upd(UpdateOp::Xor, "out", bin(BinOp::Shr, var("a"), var("k"))),
            upd(UpdateOp::Xor, "out", bin(BinOp::Sar, var("a"), var("k"))),
            upd(UpdateOp::Xor, "out", shift(ShiftOp::Left, var("a"), 7)),
            upd(UpdateOp::Xor, "out", shift(ShiftOp::Right, var("a"), 25)),
        ],
    );
    let lowered = lower(&p).expect("word and literal shifts lower");
    assert_eq!(lowered.procs, "PNil{}");
    assert_eq!(lowered.vars, 3);
    assert_eq!(
        lowered.prog,
        "SSeq{SUpd{OXor{}, 2n, EShlw{EVar{0n}, EVar{1n}}}, \
         SSeq{SUpd{OXor{}, 2n, EShrw{EVar{0n}, EVar{1n}}}, \
         SSeq{SUpd{OXor{}, 2n, ESarw{EVar{0n}, EVar{1n}}}, \
         SSeq{SUpd{OXor{}, 2n, EShl{EVar{0n}, 7n}}, \
         SUpd{OXor{}, 2n, EShr{EVar{0n}, 25n}}}}}}"
    );

    let mut deep = var("a");
    for _ in 0..1505 {
        deep = bin(BinOp::Sar, deep, var("k"));
    }
    let deep_prog = lower(&program(
        &["a", "k", "out"],
        vec![upd(UpdateOp::Xor, "out", deep)],
    ))
    .expect("deep shift lowers");
    let src = corebend::source(
        "\ndef main() -> Nat:\n  0n\n",
        &[Exec {
            procs: deep_prog.procs,
            prog: deep_prog.prog,
            inverse: false,
            and_back: false,
            fuel: 4,
            budget: 0,
            start: vec![0, 0, 0],
            vars: 3,
        }],
    );
    assert!(src.contains("def c0_0() -> Exp:"));
}

#[test]
fn checks_occurrence_and_bounds_on_both_shift_operands() {
    for op in [BinOp::Shl, BinOp::Shr, BinOp::Sar] {
        let self_lhs = program(
            &["a", "k"],
            vec![upd(UpdateOp::Xor, "a", bin(op, var("a"), var("k")))],
        );
        let errs = lower(&self_lhs).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::SelfUpdate),
            "{op:?}: {errs:?}"
        );

        let self_rhs = program(
            &["a", "k"],
            vec![upd(UpdateOp::Xor, "k", bin(op, var("a"), var("k")))],
        );
        let errs = lower(&self_rhs).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::SelfUpdate),
            "{op:?}: {errs:?}"
        );

        let missing_lhs = program(
            &["k", "out"],
            vec![upd(UpdateOp::Xor, "out", bin(op, var("missing"), var("k")))],
        );
        let errs = lower(&missing_lhs).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::Undeclared),
            "{op:?}: {errs:?}"
        );

        let missing_rhs = program(
            &["a", "out"],
            vec![upd(UpdateOp::Xor, "out", bin(op, var("a"), var("missing")))],
        );
        let errs = lower(&missing_rhs).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::Undeclared),
            "{op:?}: {errs:?}"
        );
    }
}

#[test]
fn preserves_refusals_for_unsupported_operators_and_io() {
    for op in [BinOp::Div, BinOp::Rem, BinOp::SDiv, BinOp::SRem] {
        let p = program(
            &["a", "b", "out"],
            vec![upd(UpdateOp::Xor, "out", bin(op, var("a"), var("b")))],
        );
        let errs = lower(&p).unwrap_err();
        assert_eq!(errs.len(), 1, "{op:?}: {errs:?}");
        assert_eq!(errs[0].code, Code::Syntax);
        assert_eq!(
            errs[0].message,
            "the core.bend target does not support this word operator"
        );
    }
    for kind in [StmtKind::InExch(name("a")), StmtKind::OutCommit(name("a"))] {
        let p = program(
            &["a"],
            vec![Stmt {
                kind,
                span: Span::default(),
            }],
        );
        let errs = lower(&p).unwrap_err();
        assert_eq!(errs[0].code, Code::Syntax);
        assert_eq!(
            errs[0].message,
            "the core.bend target does not support I/O horizons"
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2"]
fn bend_executes_word_shifts_and_checks_parked_and_edge_counts() {
    let core = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/core/core.bend"
    ))
    .expect("core.bend");
    let unpack = lower(&program(
        &["sample", "k", "hi", "lo", "sgn"],
        vec![
            upd(
                UpdateOp::Xor,
                "hi",
                bin(BinOp::Shl, var("sample"), var("k")),
            ),
            upd(
                UpdateOp::Xor,
                "lo",
                bin(BinOp::Shr, var("sample"), var("k")),
            ),
            upd(
                UpdateOp::Xor,
                "sgn",
                bin(BinOp::Sar, var("sample"), var("k")),
            ),
        ],
    ))
    .expect("unpack lowers");

    let cases: [(u32, u32, u32, u32, u32); 10] = [
        (0x8000_0001, 0, 10, 20, 30),
        (0x8000_0001, 1, 10, 20, 30),
        (0x8000_0001, 15, 10, 20, 30),
        (0x8000_0001, 31, 10, 20, 30),
        (0x8000_0001, 32, 10, 20, 30),
        (0x8000_0001, 33, 10, 20, 30),
        (0x8000_0001, u32::MAX, 10, 20, 30),
        (0x7fff_ffff, 32, 10, 20, 30),
        (0x7fff_ffff, u32::MAX, 10, 20, 30),
        (4_239_033_680, 15, 0, 0, 0),
    ];
    let mut execs = Vec::new();
    let mut wants = Vec::new();
    for (sample, k, hi, lo, sgn) in cases {
        let start = vec![sample, k, hi, lo, sgn];
        let want = vec![
            sample,
            k,
            hi ^ BinOp::Shl.word(sample, k).unwrap(),
            lo ^ BinOp::Shr.word(sample, k).unwrap(),
            sgn ^ BinOp::Sar.word(sample, k).unwrap(),
        ];
        execs.push(Exec {
            procs: unpack.procs.clone(),
            prog: unpack.prog.clone(),
            inverse: false,
            and_back: true,
            fuel: 4,
            budget: 0,
            start: start.clone(),
            vars: unpack.vars,
        });
        wants.push((start, want));
    }

    let parked_count = lower(&program(
        &["sample", "k", "out"],
        vec![
            Stmt {
                kind: StmtKind::Park {
                    z: false,
                    x: name("k"),
                },
                span: Span::default(),
            },
            upd(
                UpdateOp::Xor,
                "out",
                bin(BinOp::Sar, var("sample"), var("k")),
            ),
        ],
    ))
    .expect("parked lowers");
    execs.push(Exec {
        procs: parked_count.procs,
        prog: parked_count.prog,
        inverse: false,
        and_back: false,
        fuel: 4,
        budget: 0,
        start: vec![0x8000_0001, 5, 0],
        vars: parked_count.vars,
    });

    let got = exec_all(&core, &execs, "recant-ast-word-shifts").expect("Bend 2 executes");
    for ((start, want), out) in wants.iter().zip(&got[..wants.len()]) {
        assert_eq!(out[0], Outcome::Ok(want.clone()), "forward {start:?}");
        assert_eq!(out[1], Outcome::Ok(start.clone()), "backward {start:?}");
    }
    assert_eq!(got[wants.len()][0], Outcome::Stop("SParked".to_string()));
}
