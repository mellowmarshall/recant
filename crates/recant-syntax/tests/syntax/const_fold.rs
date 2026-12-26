use crate::check_harness::TempDir;
use crate::json::{Value, parse as parse_json};
use recant_ast::ast::{BinOp, Expr, ExprKind, Lane, Program, ShiftOp, Spelled, StmtKind};
use recant_ast::check::check;
use recant_ast::span::Span;
use recant_syntax::{
    FoldConfig, FoldReport, fold_program, parse, parse_checked, parse_file_folded, parse_folded,
};

const ALL: FoldConfig = FoldConfig {
    fold_noop_updates: true,
};

fn lit(n: u32) -> Expr {
    Expr {
        kind: ExprKind::Lit(n),
        span: Span::default(),
    }
}

fn binary(op: BinOp, a: u32, b: u32) -> ExprKind {
    ExprKind::Bin(op, Box::new(lit(a)), Box::new(lit(b)))
}

fn rhs(program: &mut Program) -> &mut Expr {
    let StmtKind::Update { e, .. } = &mut program.procs[0].body[0].kind else {
        panic!("missing update");
    };
    e
}

fn folded(program: &mut Program, kind: ExprKind, expected: Option<u32>) -> FoldReport {
    let span = rhs(program).span;
    rhs(program).kind = kind.clone();
    let report = fold_program(program, FoldConfig::default());
    check(program).unwrap();
    assert_eq!(rhs(program).span, span);
    assert_eq!(rhs(program).kind, expected.map_or(kind, ExprKind::Lit));
    assert_eq!(report.traps_preserved, usize::from(expected.is_none()));
    assert_eq!(report.exprs_folded, usize::from(expected.is_some()));
    report
}

#[test]
fn word_ops_and_shifts_match_core_on_boundary_values() {
    let mut program = parse_checked("x\nprocedure main x += 1").unwrap();
    let values = [0, 1, 2, 31, 32, 33, i32::MAX as u32, 1 << 31, u32::MAX];
    for a in values {
        for b in values {
            for &op in BinOp::ALL {
                folded(&mut program, binary(op, a, b), op.word(a, b));
            }
            for (op, word) in [(ShiftOp::Left, BinOp::Shl), (ShiftOp::Right, BinOp::Shr)] {
                let kind = ExprKind::Shift(op, Box::new(lit(a)), b);
                folded(&mut program, kind, word.word(a, b));
            }
        }
    }
}

#[test]
fn wide_operations_preserve_both_lanes_and_traps() {
    let mut program = parse_checked("x\nprocedure main x += 1").unwrap();
    for lane in Lane::all() {
        for args in [
            [10, 3, 2, 1],
            [0, 1 << 31, u32::MAX, u32::MAX],
            [u32::MAX, u32::MAX, 0, 0],
            [5, 0x8765_4321, 17, 0],
            [u32::MAX, 0, u32::MAX, 0],
        ] {
            let kind = ExprKind::Wide(lane, Box::new(args.map(lit)));
            let result = lane.word(args);
            let report = folded(&mut program, kind, result);
            assert_eq!(report.wide_ops_folded, usize::from(result.is_some()));
        }
    }
}

#[test]
fn division_by_zero_survives_even_under_an_identity() {
    let mut program = parse_checked("x\nprocedure main x += 1").unwrap();
    for op in [BinOp::Div, BinOp::Rem, BinOp::SDiv, BinOp::SRem] {
        let mut trap = lit(0);
        trap.kind = binary(op, 7, 0);
        rhs(&mut program).kind =
            ExprKind::Bin(BinOp::Add, Box::new(trap.clone()), Box::new(lit(0)));
        let report = fold_program(&mut program, ALL);
        assert_eq!(rhs(&mut program).kind, trap.kind);
        assert_eq!(report.traps_preserved, 1);
        assert_eq!(report.identities_simplified, 1);
        rhs(&mut program).kind = ExprKind::Bin(BinOp::Mul, Box::new(trap), Box::new(lit(0)));
        let before = program.clone();
        fold_program(&mut program, ALL);
        assert_eq!(program, before);
    }
}

#[test]
fn logical_not_normalizes_nonzero_words() {
    let src = "x y\nprocedure main x += !0; x += !2; x += !!2; x += !!y";
    let (program, report) = parse_folded(src, ALL).unwrap();
    let want = parse_checked("x y\nprocedure main x += 1; skip; x += 1; x += !!y").unwrap();
    assert_eq!(program.unspanned(), want.unspanned());
    assert_eq!(report.exprs_folded, 4);
}

#[test]
fn identities_retain_every_variable_read() {
    for input in [
        "y + 0", "0 + y", "y - 0", "y ^ 0", "0 ^ y", "y | 0", "0 | y", "y * 1", "1 * y", "y << 0",
        "y >> 0",
    ] {
        let src = format!("x y\nprocedure main x += {input}");
        let (mut program, report) = parse_folded(&src, ALL).unwrap();
        assert_eq!(report.identities_simplified, 1, "{input}");
        let expr = rhs(&mut program);
        let ExprKind::Var(name) = &expr.kind else {
            panic!("{expr:?}")
        };
        assert_eq!(&src[name.span.start..name.span.end], "y");
        assert_eq!(&src[expr.span.start..expr.span.end], input);
    }
    for input in ["y * 0", "0 * y", "y & 0", "y ^ y", "0 - y", "!!y"] {
        let src = format!("x y\nprocedure main x += {input}");
        let original = parse_checked(&src).unwrap();
        let (program, report) = parse_folded(&src, ALL).unwrap();
        assert_eq!(program, original);
        assert_eq!(report.identities_simplified, 0);
    }
}

#[test]
fn mismatched_assertions_are_never_collapsed() {
    for (entry, exit) in [("1", "0"), ("0", "1"), ("y", "1"), ("0", "y"), ("y", "y")] {
        let src = format!("x y\nprocedure main if {entry} then x += 3 else x += 4 fi {exit}");
        let (program, report) = parse_folded(&src, ALL).unwrap();
        assert_eq!(program, parse_checked(&src).unwrap());
        assert_eq!(report.constant_branches_collapsed, 0);
        assert_eq!(
            report.traps_preserved,
            usize::from(entry != "y" && exit != "y")
        );
    }
}

#[test]
fn constant_branches_splice_the_selected_arm_and_keep_loops() {
    let src = "x\nprocedure main
        if 1 + 1 then x += 2; x += 3 else x += 4 fi 5;
        if 3 - 3 then x ^= 1 else x ^= 2 fi 0;
        from !0 do x -= 1 + 2 loop x += 0 until !1";
    let (program, report) = parse_folded(src, ALL).unwrap();
    let expected = parse_checked(
        "x\nprocedure main x += 2; x += 3; x ^= 2; from 1 do x -= 3 loop skip until 0",
    )
    .unwrap();
    assert_eq!(program.unspanned(), expected.unspanned());
    assert_eq!(report.constant_branches_collapsed, 2);
    assert_eq!((report.stmts_before, report.stmts_after), (10, 6));
    check(&program).unwrap();
}

#[test]
fn zero_updates_are_optional_and_respect_park_and_effects() {
    let src = "x y\nprocedure hold x += 0\nprocedure main
        park x; call hold; uncall hold; wake x; x <=> y; y ^= m[0]; x <=> m[0];
        burn y; in_exch x; in_end x; out_commit x; y rotl= 0; y rotr= 0;
        y += 0; y -= 0; y ^= 0";
    let mut want = parse_checked(src).unwrap();
    assert_eq!(parse_folded(src, FoldConfig::default()).unwrap().0, want);
    let (program, report) = parse_folded(src, ALL).unwrap();
    assert_eq!(report.noop_updates_eliminated, 3);
    for stmt in want.procs[1].body.iter_mut().rev().take(3) {
        stmt.kind = StmtKind::Skip;
    }
    assert_eq!(program, want);
}

#[test]
fn folding_cannot_hide_static_errors() {
    for src in [
        "x\nprocedure main x += x * 0",
        "x\nprocedure main if 1 then skip else x += missing fi 1",
        "x\nprocedure main missing += 0",
    ] {
        let mut program = parse(src).unwrap();
        let errors = check(&program).err().unwrap();
        let before = program.clone();
        fold_program(&mut program, ALL);
        assert_eq!(program, before);
        assert_eq!(check(&program).err().unwrap(), errors);
    }
}

#[test]
fn reports_are_finite_and_deterministic() {
    let src = "x y\nprocedure main if 2 then x += 1 - 1 else skip fi 1; x ^= y + 0";
    let (_, report) = parse_folded(src, ALL).unwrap();
    let json = report.to_json();
    assert_eq!(
        json,
        r#"{"exprs_folded":1,"wide_ops_folded":0,"identities_simplified":1,"noop_updates_eliminated":1,"constant_branches_collapsed":1,"traps_preserved":0,"stmts_before":4,"stmts_after":2}"#
    );
    assert_eq!(json, report.to_json());
    let max = FoldReport {
        exprs_folded: usize::MAX,
        ..report
    };
    let Value::Obj(values) = parse_json(&max.to_json()).unwrap() else {
        panic!()
    };
    assert_eq!(values.len(), 8);
    assert!(
        values
            .values()
            .all(|n| matches!(n, Value::Num(x) if x.is_finite()))
    );
    let md = report.to_markdown();
    assert_eq!(md.lines().count(), 10);
    assert!(md.contains("| stmts_before | 4 |"));
    assert_eq!(md, report.to_markdown());
}

#[test]
fn folded_files_include_imports_and_keep_editions_checked() {
    let dir = TempDir::new("fold");
    dir.write("add.rc", "procedure add(v) v += 2 * 3");
    let src = "edition \"2026\"\nimport \"add.rc\"\nx\nprocedure main call add(x)";
    let path = dir.write("main.rc", src);
    let (program, report) = parse_file_folded(&path, src, ALL).unwrap();
    check(&program).unwrap();
    assert_eq!(report.exprs_folded, 1);
    let modern = r#"edition "2027"
const N: u32 = 2 + 3
a: simd<u32, 4>
b: q16
c: q32
x: u32
fn bump<const K: u32>(v: &mut u32) { v += K * 2 }
fn main() {
  a += splat(N + 1)
  b += q16::ONE
  c += q32::from_int(2)
  cant bump::<N>(&mut x)
}"#;
    let input = parse_checked(modern).unwrap();
    let (mut folded, report) = parse_folded(modern, ALL).unwrap();
    check(&folded).unwrap();
    assert_eq!(folded.vars, input.vars);
    assert!(report.exprs_folded > 0);
    let again = folded.clone();
    fold_program(&mut folded, ALL);
    assert_eq!(folded, again);
    assert_eq!(parse(modern).unwrap(), input);
}
