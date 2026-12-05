use crate::lift_support as support;

use recant_lift_kernels as k;
use support::{check_words, lifted, lifted_gated, words};

/// The native quarter round (spec/lang/examples), parsed: its statements.
fn native_quarter_round() -> Vec<recant_ast::ast::Stmt> {
    let src = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
    let p = recant_syntax::parse_checked(src).expect("the native kernel parses");
    p.procs[0].body.clone()
}

/// Straight-line updates in place (#258): word `b` of the quarter round
/// (the whole round) lifts to the native kernel's twelve operators, in
/// its order, each an update of an input's variable, with no ancilla;
/// then the copy and the same statements undone. The other words lift to
/// a prefix of it.
#[test]
fn quarter_round_lifts_to_the_native_updates() {
    use recant_ast::ast::StmtKind;
    let native = native_quarter_round();
    let shape = |s: &recant_ast::ast::Stmt, names: &[String]| match &s.kind {
        StmtKind::Update { op, x, e } => {
            let at = |n: &str| names.iter().position(|v| v == n);
            let e = match &e.kind {
                recant_ast::ast::ExprKind::Var(v) => at(&v.text).map(|i| i as u32),
                recant_ast::ast::ExprKind::Lit(k) => Some(100 + *k),
                _ => None,
            };
            (format!("{op:?}"), at(&x.text), e)
        }
        k => panic!("not an update: {k:?}"),
    };
    let abcd: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
    let want: Vec<_> = native.iter().map(|s| shape(s, &abcd)).collect();
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    for (name, n) in [
        ("kernels::qr_a", 7),
        ("kernels::qr_b", 12),
        ("kernels::qr_c", 10),
        ("kernels::qr_d", 9),
    ] {
        let l = lifted_gated(&gated, name);
        let vars: Vec<String> = l.program.vars.iter().map(|v| v.text.clone()).collect();
        let body = &l.program.procs[0].body;
        let got: Vec<_> = body[..n].iter().map(|s| shape(s, &vars)).collect();
        // LLVM may update either word of a commutative `add` or `xor`
        // whose two operands both die there; the operators are the
        // native order's, and word `b` (all twelve) is the native kernel
        let ops = |v: &[(String, Option<usize>, Option<u32>)]| -> Vec<String> {
            v.iter().map(|(o, _, _)| o.clone()).collect()
        };
        assert_eq!(ops(&got), ops(&want[..n]), "{name}");
        assert!(
            got.iter().all(|(_, x, _)| x.is_some_and(|i| i < 4)),
            "{name}: {got:?}"
        );
        assert_eq!((l.stats.ancillas, body.len()), (0, 2 * n + 1), "{name}");
    }
}

/// The whole quarter round (#263) lifts once, consuming its inputs: the
/// native kernel's twelve statements exactly (the same operators on the
/// same words in the same order, `a b c d` as the four inputs), no
/// ancilla, no copy and no uncompute half (u = 0), each result word in
/// its own input's variable. Forward it gives native `qr`; the backward
/// run gives the input back (`check_words`). Under the copy contract
/// (`lift_copy`) it is the same twelve, four copies and the twelve
/// undone.
#[test]
fn whole_quarter_round_lifts_once_in_place() {
    use recant_ast::ast::StmtKind;
    let names = |p: &recant_ast::ast::Program| -> Vec<String> {
        p.vars.iter().map(|v| v.text.clone()).collect()
    };
    let shape = |s: &recant_ast::ast::Stmt, vars: &[String]| match &s.kind {
        StmtKind::Update { op, x, e } => {
            let at = |n: &str| vars.iter().position(|v| v == n);
            let e = match &e.kind {
                recant_ast::ast::ExprKind::Var(v) => at(&v.text).map(|i| i as u32),
                recant_ast::ast::ExprKind::Lit(k) => Some(100 + *k),
                _ => None,
            };
            (format!("{op:?}"), at(&x.text), e)
        }
        k => panic!("not an update: {k:?}"),
    };
    let src = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
    let native = recant_syntax::parse_checked(src).expect("the native kernel parses");
    let want: Vec<_> = native.procs[0]
        .body
        .iter()
        .map(|s| shape(s, &names(&native)))
        .collect();
    let l = lifted("kernels::qr");
    let body = &l.program.procs[0].body;
    let got: Vec<_> = body.iter().map(|s| shape(s, &names(&l.program))).collect();
    assert_eq!(got, want, "the lifted round is the native kernel");
    assert_eq!(l.contract, recant_lift::Contract::Consume);
    assert_eq!(l.outputs, [0, 1, 2, 3], "the output map");
    assert_eq!(
        (l.stats.ancillas, l.stats.compute, l.stats.uncompute),
        (0, 12, 0)
    );
    assert_eq!(l.module.vars.len(), 4, "the store is the four words");
    let copy = recant_lift::lift_copy(support::ir::ir_host(), "kernels::qr").expect("lifts");
    assert_eq!(copy.contract, recant_lift::Contract::Copy);
    assert_eq!(copy.outputs, [4, 5, 6, 7]);
    assert_eq!((copy.stats.compute, copy.stats.uncompute), (12, 12));
    let w = words(400, 31);
    let rfc = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let mut starts = vec![rfc];
    starts.extend((0..w.len()).map(|i| {
        [
            w[i],
            w[(i * 7 + 1) % w.len()],
            w[(i * 13 + 2) % w.len()],
            w[(i * 31 + 3) % w.len()],
        ]
    }));
    for a in starts {
        let (x, y, z, t) = k::qr(a[0], a[1], a[2], a[3]);
        check_words(&l, "qr", &a, &[x, y, z, t], 1);
        check_words(&copy, "qr (copy)", &a, &[x, y, z, t], 1);
    }
    let (x, y, z, t) = k::qr(rfc[0], rfc[1], rfc[2], rfc[3]);
    assert_eq!(
        [x, y, z, t],
        [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb]
    );
}
