//! The workload kernels and the operator-coverage functions, lifted from
//! the IR rustc emits for the fixture crate and run on the R-MIR
//! interpreter: each result equals the native function's, every ancilla
//! ends zero, and the backward run restores the input state.
//!
//! The `ops_*` functions are real Rust written to reach every operator
//! family of the subset: `sub`, `mul`, `shl`/`lshr`/`ashr` by constants and
//! by run-time amounts at 8 and 32 bits, all ten compares, `select`, the
//! min/max and funnel-shift intrinsics (rotations and true funnel shifts),
//! `sext`/`zext`/`trunc` on `i1`/`i8`/`i16` values, `if` joins with phis,
//! loops inside branches, and both loop-exit polarities.
//! `the_fixture_reaches_every_operator_family` checks that the IR still
//! holds each of them.

use crate::support;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::llvm::{Function, Op, Operand, Term};
use recant_lift_kernels as k;
use recant_mir::interp::Stop;
use recant_mir::ir::Dir;
use std::collections::BTreeSet;
use support::{check, check_words, exec, lifted, lifted_gated, words};

/// Every function of the fixture that lifts.
const LIFTED: &[&str] = &[
    "kernels::qr",
    "kernels::qr_a",
    "kernels::qr_b",
    "kernels::qr_c",
    "kernels::qr_d",
    "kernels::crc32_step",
    "kernels::crc32_byte",
    "kernels::qr_rounds_a",
    "kernels::ops_signed",
    "kernels::ops_unsigned",
    "kernels::ops_narrow",
    "kernels::ops_compare",
    "kernels::ops_loop",
    "kernels::ops_shift8",
    "kernels::ops_funnel",
    "kernels::ops_sext",
    "kernels::ops_minmax",
    "kernels::ops_branches",
    "kernels::ops_loops",
    "kernels::ops_join_loop",
    "kernels::ops_inplace",
];

/// A quarter-round wrapper: four words in, one out.
type Word = fn(u32, u32, u32, u32) -> u32;

#[test]
fn quarter_round_words_match_native() {
    let fs: [(&str, Word); 4] = [
        ("kernels::qr_a", k::qr_a),
        ("kernels::qr_b", k::qr_b),
        ("kernels::qr_c", k::qr_c),
        ("kernels::qr_d", k::qr_d),
    ];
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    let w = words(400, 1);
    for (name, native) in fs {
        let l = lifted_gated(&gated, name);
        for i in 0..w.len() {
            let a = [
                w[i],
                w[(i * 7 + 1) % w.len()],
                w[(i * 13 + 2) % w.len()],
                w[(i * 31 + 3) % w.len()],
            ];
            check(&l, name, &a, native(a[0], a[1], a[2], a[3]), 1);
        }
        for e in support::EDGES {
            check(&l, name, &[e; 4], native(e, e, e, e), 1);
        }
    }
}

/// RFC 8439 §2.1.1: the quarter round's test vector.
#[test]
fn quarter_round_rfc_vector() {
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    let input = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let want = [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb];
    for (name, w) in [
        "kernels::qr_a",
        "kernels::qr_b",
        "kernels::qr_c",
        "kernels::qr_d",
    ]
    .iter()
    .zip(want)
    {
        check(&lifted_gated(&gated, name), name, &input, w, 1);
    }
}

#[test]
fn crc32_step_matches_native() {
    let l = lifted("kernels::crc32_step");
    for crc in words(600, 2) {
        for bit in [false, true] {
            check(
                &l,
                "crc32_step",
                &[crc, u32::from(bit)],
                k::crc32_step(crc, bit),
                1,
            );
        }
    }
}

/// The backward run from any output word `y` gives `y ^ f(x)`: the copy
/// is the only step that touches the output.
#[test]
fn crc32_step_backward_from_another_output() {
    let l = lifted("kernels::crc32_step");
    for (crc, y) in words(200, 3)
        .into_iter()
        .zip(words(200, 4).into_iter().rev())
    {
        let mut s = l.store(&[crc, 1]);
        s[l.out()] = y;
        let back = exec(&l, Dir::Backward, &s, 1).expect("the backward run finishes");
        let mut want = l.store(&[crc, 1]);
        want[l.out()] = y ^ k::crc32_step(crc, true);
        assert_eq!(back, want, "crc {crc:#x}, y {y:#x}");
    }
}

#[test]
fn crc32_byte_matches_native() {
    let l = lifted("kernels::crc32_byte");
    for crc in words(24, 5) {
        for byte in 0..=255u8 {
            check(
                &l,
                "crc32_byte",
                &[crc, u32::from(byte)],
                k::crc32_byte(crc, byte),
                1,
            );
        }
    }
}

/// The entry contract of `crc32_byte(crc: u32, byte: u8)`: no bit of
/// `crc` is known 0, `byte`'s bits from 8 up are, and every other
/// variable (the output and the ancillas) is 0.
#[test]
fn crc32_byte_entry_contract() {
    let l = lifted("kernels::crc32_byte");
    let want: Vec<u32> = [0, 0xffff_ff00]
        .into_iter()
        .chain(std::iter::repeat(u32::MAX))
        .take(l.module.vars.len())
        .collect();
    assert_eq!(l.contract(), want);
}

/// CRC-32 of "123456789" is 0xCBF43926 (the catalogue check value), with
/// every byte through the lifted program, forward.
#[test]
fn crc32_check_value_through_the_lifted_byte_step() {
    let l = lifted("kernels::crc32_byte");
    let mut crc = 0xffff_ffff;
    for b in *b"123456789" {
        let end = exec(&l, Dir::Forward, &l.store(&[crc, u32::from(b)]), 1).expect("finishes");
        crc = end[l.out()];
    }
    assert_eq!(!crc, 0xcbf4_3926);
}

#[test]
fn quarter_round_loop_matches_native() {
    let l = lifted("kernels::qr_rounds_a");
    let w = words(40, 6);
    let ns = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 31, 64, 101];
    for (i, n) in ns.iter().copied().enumerate() {
        for j in 0..w.len() / 4 {
            let s = [
                w[4 * j],
                w[4 * j + 1],
                w[4 * j + 2],
                w[(4 * j + 3 + i) % w.len()],
            ];
            let want = k::qr_rounds_a(s[0], s[1], s[2], s[3], n);
            check(&l, "qr_rounds_a", &[s[0], s[1], s[2], s[3], n], want, n + 1);
        }
    }
}

/// The loop's iteration budget is real: the least budget that lets the
/// run finish is below the trip count (rustc unrolls the loop), and one
/// unit less stops it with `SFuel`.
#[test]
fn quarter_round_loop_needs_its_budget() {
    let l = lifted("kernels::qr_rounds_a");
    let s = l.store(&[1, 2, 3, 4, 20]);
    let least = (0..=20)
        .find(|&b| exec(&l, Dir::Forward, &s, b).is_ok())
        .expect("a budget of the trip count is enough");
    assert!(least > 0, "the loop returns to its top");
    assert_eq!(exec(&l, Dir::Forward, &s, least - 1), Err(Stop::Fuel));
}

/// Every kernel's costs, printed for the record; the uncompute half
/// mirrors the compute half step for step (none under the consuming
/// contract).
#[test]
fn stats() {
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    for name in LIFTED {
        let l = lifted_gated(&gated, name);
        let s = &l.stats;
        let (unc, outs) = match l.contract {
            recant_lift::Contract::Copy => (s.compute, l.outputs.len()),
            recant_lift::Contract::Consume => (0, 0),
        };
        assert_eq!(s.uncompute, unc, "{name}");
        assert_eq!(s.ancillas, l.roles.len(), "{name}");
        assert_eq!(
            l.module.vars.len(),
            l.inputs.len() + outs + s.ancillas,
            "{name}"
        );
        println!("{name}: {s:?}");
    }
}

/// One kernel through the whole compiler: the lifted quarter round on
/// recant-backend and the recant-emu emulator, forward and backward.
#[test]
fn quarter_round_on_the_emulator() {
    let l = lifted("kernels::qr_a");
    let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
    for a in words(60, 7).chunks(4).filter(|a| a.len() == 4) {
        let start = l.store(a);
        let mut end = start.clone();
        end[l.out()] = k::qr_a(a[0], a[1], a[2], a[3]);
        assert_eq!(
            c.run(c.load(&start, EmuDir::Forward), 100_000),
            Outcome::Done(end.clone())
        );
        assert_eq!(
            c.run(c.load(&end, EmuDir::Backward), 100_000),
            Outcome::Done(start)
        );
    }
}

#[test]
fn signed_operators_match_native() {
    let l = lifted("kernels::ops_signed");
    let w = words(500, 11);
    for i in 0..w.len() {
        let (a, b, s) = (
            w[i],
            w[(i * 5 + 3) % w.len()],
            w[(i * 11 + 1) % w.len()] % 40,
        );
        let want = k::ops_signed(a as i32, b as i32, s) as u32;
        check(&l, "ops_signed", &[a, b, s], want, 1);
    }
}

#[test]
fn unsigned_operators_match_native() {
    let l = lifted("kernels::ops_unsigned");
    let w = words(500, 12);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 3 + 7) % w.len()]);
        for n in [w[(i * 17) % w.len()], i as u32 % 70] {
            check(&l, "ops_unsigned", &[a, b, n], k::ops_unsigned(a, b, n), 1);
        }
    }
    for e in support::EDGES {
        check(&l, "ops_unsigned", &[e, e, e], k::ops_unsigned(e, e, e), 1);
    }
}

#[test]
fn narrow_operators_match_native() {
    let l = lifted("kernels::ops_narrow");
    let w = words(300, 13);
    for (i, x) in w.iter().enumerate() {
        let b = (x >> 8) as u16;
        for a in [*x as u8, i as u8, 0x80, 0xff] {
            let n = w[(i * 7) % w.len()] % 48;
            let want = k::ops_narrow(a, b as i16, n) as u16;
            check(
                &l,
                "ops_narrow",
                &[u32::from(a), u32::from(b), n],
                u32::from(want),
                1,
            );
        }
    }
}

#[test]
fn a_loop_after_a_join_matches_native() {
    let l = lifted("kernels::ops_join_loop");
    let w = words(300, 15);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 5 + 2) % w.len()]);
        for n in [0, 1, 2, 3, 7, 40] {
            let want = k::ops_join_loop(a, b, n);
            check(&l, "ops_join_loop", &[a, b, n], want, n.max(1));
        }
    }
}

#[test]
fn loop_operators_match_native() {
    let l = lifted("kernels::ops_loop");
    let w = words(300, 14);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 3 + 1) % w.len()]);
        for n in [0, 1, 2, 3, 5, 9, 40] {
            check(&l, "ops_loop", &[a, b, n], k::ops_loop(a, b, n), n.max(1));
        }
    }
}

#[test]
fn compare_operators_match_native() {
    let l = lifted("kernels::ops_compare");
    let w = words(300, 15);
    for i in 0..w.len() {
        let (a, x) = (w[i], w[(i * 7 + 2) % w.len()]);
        // equal operands half the time: the non-strict compares differ there
        let (b, y) = match i % 2 {
            0 => (a, x),
            _ => (w[(i * 5 + 1) % w.len()], w[(i * 3 + 4) % w.len()]),
        };
        let want = k::ops_compare(a, b, x as i32, y as i32);
        check(&l, "ops_compare", &[a, b, x, y], want, 1);
    }
}

#[test]
fn shift8_operators_match_native() {
    let l = lifted("kernels::ops_shift8");
    for a in 0..=255u8 {
        for n in [0, 1, 3, 7, 8, 9, 200, a] {
            let want = k::ops_shift8(a, n);
            check(
                &l,
                "ops_shift8",
                &[u32::from(a), u32::from(n)],
                u32::from(want),
                1,
            );
        }
    }
}

#[test]
fn funnel_operators_match_native() {
    let l = lifted("kernels::ops_funnel");
    let w = words(300, 16);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 9 + 5) % w.len()]);
        for n in [0, 1, 31, 32, 33, w[(i * 4) % w.len()]] {
            check(&l, "ops_funnel", &[a, b, n], k::ops_funnel(a, b, n), 1);
        }
    }
}

/// The native quarter round (spec/lang/examples), parsed: its statements.
fn native_quarter_round() -> Vec<recant_syntax::ast::Stmt> {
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
    use recant_syntax::ast::StmtKind;
    let native = native_quarter_round();
    let shape = |s: &recant_syntax::ast::Stmt, names: &[String]| match &s.kind {
        StmtKind::Update { op, x, e } => {
            let at = |n: &str| names.iter().position(|v| v == n);
            let e = match &e.kind {
                recant_syntax::ast::ExprKind::Var(v) => at(&v.text).map(|i| i as u32),
                recant_syntax::ast::ExprKind::Lit(k) => Some(100 + *k),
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
    use recant_syntax::ast::StmtKind;
    let names = |p: &recant_syntax::ast::Program| -> Vec<String> {
        p.vars.iter().map(|v| v.text.clone()).collect()
    };
    let shape = |s: &recant_syntax::ast::Stmt, vars: &[String]| match &s.kind {
        StmtKind::Update { op, x, e } => {
            let at = |n: &str| vars.iter().position(|v| v == n);
            let e = match &e.kind {
                recant_syntax::ast::ExprKind::Var(v) => at(&v.text).map(|i| i as u32),
                recant_syntax::ast::ExprKind::Lit(k) => Some(100 + *k),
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

/// The near misses of straight-line updates in place: in
/// `ops_inplace`, the rotation whose amount reads the rotated word, the
/// `and`, the even multiplication and the `add` whose operands are read
/// again later each keep an ancilla of their own; the last updates are in
/// place. The result matches native.
#[test]
fn in_place_near_misses_keep_their_ancillas() {
    let l = lifted("kernels::ops_inplace");
    let f = recant_lift::parse::function(support::ir::ir_host(), "kernels::ops_inplace")
        .expect("reads");
    let inputs: Vec<&str> = l.program.vars[..2]
        .iter()
        .map(|v| v.text.as_str())
        .collect();
    // a value is in place when its variable is an input's or an earlier
    // value's
    let mut seen: Vec<&str> = inputs.clone();
    let mut in_place = Vec::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        let Some(x) = l.values.get(&i.name).map(String::as_str) else {
            in_place.push((l.rules[&i.name], false));
            continue;
        };
        in_place.push((l.rules[&i.name], seen.contains(&x)));
        seen.push(x);
    }
    println!("ops_inplace: {in_place:?}");
    for (rule, inp) in &in_place {
        if ["mul", "and", "fshl"].contains(rule) {
            assert!(!inp, "{rule} in place");
        }
    }
    let first_add = in_place.iter().find(|(r, _)| *r == "add");
    assert_eq!(
        first_add,
        Some(&("add", false)),
        "the add of two live words"
    );
    assert!(
        in_place.iter().filter(|(_, p)| *p).count() >= 2,
        "{in_place:?}"
    );
    let w = words(200, 21);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 7 + 3) % w.len()]);
        check(&l, "ops_inplace", &[a, b], k::ops_inplace(a, b), 1);
    }
}

#[test]
fn sext_operators_match_native() {
    let l = lifted("kernels::ops_sext");
    for (i, x) in words(200, 17).into_iter().enumerate() {
        for c in [0u8, 1, 0x7f, 0x80, 0xff, i as u8] {
            for b in [false, true] {
                let want = k::ops_sext(b, c as i8, x as i32) as u32;
                check(&l, "ops_sext", &[u32::from(b), u32::from(c), x], want, 1);
            }
        }
    }
}

#[test]
fn minmax_operators_match_native() {
    let l = lifted("kernels::ops_minmax");
    let w = words(400, 18);
    for i in 0..w.len() {
        let (x, y) = (w[i], w[(i * 11 + 3) % w.len()]);
        let (a, b, c, d) = (
            x as u8,
            (x >> 8) as u8,
            (y & 0xffff) as u16,
            (y >> 16) as u16,
        );
        let b = if i % 4 == 0 { a } else { b };
        let want = k::ops_minmax(a as i8, b as i8, c, d);
        let args = [u32::from(a), u32::from(b), u32::from(c), u32::from(d)];
        check(&l, "ops_minmax", &args, want, 1);
    }
}

#[test]
fn branch_operators_match_native() {
    let l = lifted("kernels::ops_branches");
    let w = words(400, 19);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 3 + 2) % w.len()]);
        for c in [0, 1, 100, 101, w[(i * 7 + 1) % w.len()]] {
            check(&l, "ops_branches", &[a, b, c], k::ops_branches(a, b, c), 1);
        }
    }
}

#[test]
fn nested_loops_match_native() {
    let l = lifted("kernels::ops_loops");
    let w = words(60, 20);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 5 + 1) % w.len()]);
        for n in [0, 1, 2, 3, 7, 8, 9, 15, 16, 17, 33] {
            check(&l, "ops_loops", &[a, b, n], k::ops_loops(a, b, n), n.max(1));
        }
    }
}

/// What the fixture's IR must reach: every operator family of the subset
/// (but `freeze`, which rustc does not emit for it), at the narrow widths
/// too, and every control shape.
const REQUIRED: &[&str] = &[
    "Add.i32",
    "Sub.i32",
    "Mul.i32",
    "Mul.i8",
    "Mul.i16",
    "Xor.i1",
    "And.i1",
    "Or.i1",
    "Shl.i32.var",
    "Lshr.i32.var",
    "Ashr.i32.var",
    "Shl.i8.var",
    "Lshr.i8.var",
    "Ashr.i8.var",
    "Ashr.i32",
    "Ashr.i16",
    "icmp.Eq",
    "icmp.Ne",
    "icmp.Ugt",
    "icmp.Uge",
    "icmp.Ult",
    "icmp.Ule",
    "icmp.Sgt",
    "icmp.Sge",
    "icmp.Slt",
    "icmp.Sle",
    "select",
    "sext.i1",
    "sext.i8",
    "zext.i1",
    "zext.i8",
    "trunc.i32",
    "Fshl.i32.rot",
    "Fshl.i32.rot.var",
    "Fshr.i32.rot.var",
    "Fshl.i32.funnel.var",
    "Fshl.i16.rot.var",
    "Smin.i8",
    "Smax.i8",
    "Umin.i16",
    "Umax.i16",
    "Smin.i32",
    "Smax.i32",
    "Umin.i32",
    "Umax.i32",
    "phi",
    "branch",
    "loop-exits-on-true",
    "loop-continues-on-true",
];

/// The operator families a function's IR reaches: each instruction as
/// `op.iW` (with `.var` for a run-time shift amount, `.rot` or `.funnel`
/// for a funnel shift), `icmp.pred`, casts by source width, and the
/// control shapes `phi`, `branch`, `loop-exits-on-true`,
/// `loop-continues-on-true`.
fn features(f: &Function) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for b in &f.blocks {
        if !b.phis.is_empty() {
            out.insert("phi".to_string());
        }
        if let Term::CondBr(_, t, e) = &b.term {
            out.insert(match (*t == b.label, *e == b.label) {
                (true, _) => "loop-continues-on-true".to_string(),
                (_, true) => "loop-exits-on-true".to_string(),
                _ => "branch".to_string(),
            });
        }
        for i in &b.insts {
            let local = |o: &Operand| matches!(o, Operand::Local(_));
            out.insert(match &i.op {
                Op::Bin(op, _, y) => {
                    let var = matches!(
                        op,
                        recant_lift::llvm::Bin::Shl
                            | recant_lift::llvm::Bin::Lshr
                            | recant_lift::llvm::Bin::Ashr
                    ) && local(y);
                    format!("{op:?}.i{}{}", i.width, if var { ".var" } else { "" })
                }
                Op::Icmp(p, ..) => format!("icmp.{p:?}"),
                Op::Select(..) => "select".to_string(),
                Op::Zext(_) => format!("zext.i{}", i.arg_width),
                Op::Sext(_) => format!("sext.i{}", i.arg_width),
                Op::Trunc(_) => format!("trunc.i{}", i.arg_width),
                Op::Freeze(_) => "freeze".to_string(),
                Op::Load(..) => "load".to_string(),
                Op::Store(..) => "store".to_string(),
                Op::Call(..) => "call".to_string(),
                Op::Div(d, _, y) => {
                    format!("{d:?}.i{}{}", i.width, if local(y) { ".var" } else { "" })
                }
                Op::Intrinsic(g, a) => {
                    let shape = match a.len() {
                        3 if a[0] == a[1] => ".rot",
                        3 => ".funnel",
                        _ => "",
                    };
                    let var = if a.len() == 3 && local(&a[2]) {
                        ".var"
                    } else {
                        ""
                    };
                    format!("{g:?}.i{}{shape}{var}", i.width)
                }
            });
        }
    }
    out
}

/// The IR of the functions above still reaches every operator family the
/// README lists, so the tests cover what they claim on this toolchain.
#[test]
fn the_fixture_reaches_every_operator_family() {
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    let mut got = BTreeSet::new();
    for name in LIFTED {
        let f = recant_lift::parse::function_gated(&gated, name).expect("parses");
        got.extend(features(&f));
    }
    let missing: Vec<&str> = REQUIRED
        .iter()
        .copied()
        .filter(|r| !got.contains(*r))
        .collect();
    assert!(
        missing.is_empty(),
        "the fixture's IR no longer reaches {missing:?}"
    );
}

/// Debug info (`-C debuginfo=2`: `#dbg_` records and `!dbg` attachments)
/// does not change what lifts or how: the same R-MIR (value names aside,
/// which rustc numbers differently) and the same costs.
#[test]
fn debug_info_does_not_change_the_lift() {
    let ir = support::ir::compile_host(2);
    assert!(ir.contains("#dbg_"), "rustc wrote debug records");
    let gated_with = recant_lift::gate(&ir).expect("debug IR passes the gate");
    let gated_without =
        recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    for name in LIFTED {
        let with = recant_lift::lift_gated(&gated_with, name).unwrap_or_else(|e| panic!("{e}"));
        let without = lifted_gated(&gated_without, name);
        assert_eq!(with.module.main, without.module.main, "{name}");
        assert_eq!(with.stats, without.stats, "{name}");
    }
}

// Functions of several result words (#263), from the third fixture
// (`crates/recant-lift-kernels/src/outputs.rs`, compiled alone as the
// crate `outputs`): the consuming contract for a bijection made of updates
// in place (`recant_lift::consume`), and the near misses that keep the
// copy contract. Each result matches native, and the backward run gives
// the start back.

#[path = "../../../recant-lift-kernels/src/outputs.rs"]
mod outputs_native;
use outputs_native as native;
use recant_lift::{Contract, Lifted};

/// The fixture's IR, compiled once per test binary.
fn outputs_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let src = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../recant-lift-kernels/src/outputs.rs"
        );
        support::ir::compile_crate_host(src, "outputs", 0)
    })
}

fn outputs_lifted(name: &str) -> Lifted {
    recant_lift::lift(outputs_ir(), name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// `swap_add` (`{ i32, i32 }` in registers) is a bijection of updates in
/// place: lifted consuming, with the output map `[1, 0]` (word 0 is `b`,
/// held by `b`'s variable).
#[test]
fn a_bijection_in_registers_is_consumed_with_its_output_map() {
    let l = outputs_lifted("outputs::swap_add");
    assert_eq!(
        (l.contract, l.outputs.clone()),
        (Contract::Consume, vec![1, 0])
    );
    assert_eq!((l.stats.ancillas, l.stats.uncompute), (0, 0));
    let w = words(300, 41);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 7 + 1) % w.len()]);
        let (x, y) = native::swap_add(a, b);
        check_words(&l, "swap_add", &[a, b], &[x, y], 1);
    }
}

/// The near misses keep the copy contract, and match native: a word that
/// is a truncation (`drop_bits`: an ancilla), three words to two
/// (`three_to_two`: every update in place, but no permutation), and an
/// input returned twice through a return slot (`twice`).
#[test]
fn near_misses_keep_the_copy_contract() {
    let w = words(200, 43);
    let pick = |i: usize, k: usize| w[(i * (2 * k + 1) + k) % w.len()];
    let l = outputs_lifted("outputs::drop_bits");
    assert_eq!(
        (l.contract, l.outputs.clone()),
        (Contract::Copy, vec![2, 3])
    );
    for i in 0..w.len() {
        let (a, b) = (pick(i, 0), pick(i, 1));
        let (x, y) = native::drop_bits(a, b);
        check_words(&l, "drop_bits", &[a, b], &[x, y], 1);
    }
    let l = outputs_lifted("outputs::three_to_two");
    assert_eq!((l.contract, l.stats.ancillas), (Contract::Copy, 0));
    for i in 0..w.len() {
        let (a, b, c) = (pick(i, 0), pick(i, 1), pick(i, 2));
        let (x, y) = native::three_to_two(a, b, c);
        check_words(&l, "three_to_two", &[a, b, c], &[x, y], 1);
    }
    let l = outputs_lifted("outputs::twice");
    assert_eq!((l.contract, l.stats.ancillas), (Contract::Copy, 0));
    assert_eq!(l.outputs, [3, 4, 5]);
    for i in 0..w.len() {
        let (a, b, c) = (pick(i, 0), pick(i, 1), pick(i, 2));
        let (x, y, z) = native::twice(a, b, c);
        check_words(&l, "twice", &[a, b, c], &[x, y, z], 1);
    }
}
