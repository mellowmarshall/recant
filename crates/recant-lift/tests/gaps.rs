//! The lifter's second fixture (issue #156,
//! `crates/recant-lift-kernels/src/gaps.rs`): `llvm.abs` with both flags,
//! `llvm.bitreverse`, `udiv` and `urem` by constants and run-time
//! divisors, and the loops the lifter unrolls (of one block and of more,
//! by both bound rules), compiled by rustc as the crate `gaps` and lifted;
//! each against the native function on the interpreter, forward and
//! backward, and some on the backend and the emulator. The two loops it
//! still refuses give their exact reasons.

#[allow(dead_code)] // the first fixture's helpers (`lifted`, `ir::ir`) serve kernels.rs
mod support;

#[path = "../../recant-lift-kernels/src/gaps.rs"]
#[allow(dead_code)] // the refused functions are read from the IR only
mod gaps;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::llvm::{Intrinsic, Op, Operand};
use recant_lift::{Error, Lifted, Unrolled};
use support::{check, words};

/// The fixture's source.
const SOURCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/gaps.rs"
);

/// Its IR, compiled once per test binary as the crate `gaps`.
fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| support::ir::compile_crate(SOURCE, "gaps", 0))
}

fn lifted(name: &str) -> Lifted {
    recant_lift::lift(ir(), name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"))
}

/// The IR holds what the tests claim: `llvm.abs` with both flags at 32
/// and 8 bits, `llvm.bitreverse` at 32, 16 and 8 bits, `udiv` and `urem`
/// by constants and by run-time divisors.
#[test]
fn the_fixture_reaches_what_it_covers() {
    for flag in ["i1 true)", "i1 false)"] {
        assert!(
            ir().lines()
                .any(|l| l.contains("@llvm.abs.") && l.contains(flag)),
            "no llvm.abs with {flag}"
        );
    }
    let mut got = Vec::new();
    for name in [
        "gaps::ops_abs",
        "gaps::ops_rev",
        "gaps::ops_divide",
        "gaps::ops_divide8",
    ] {
        let f = recant_lift::parse::function(ir(), name).expect("parses");
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            match &i.op {
                Op::Intrinsic(g @ (Intrinsic::Abs | Intrinsic::Bitreverse), _) => {
                    got.push(format!("{g:?}.i{}", i.width))
                }
                Op::Div(d, _, y) => got.push(format!(
                    "{d:?}.i{}{}",
                    i.width,
                    if matches!(y, Operand::Local(_)) {
                        ".var"
                    } else {
                        ""
                    }
                )),
                _ => {}
            }
        }
    }
    let want = [
        "Abs.i32",
        "Abs.i8",
        "Bitreverse.i32",
        "Bitreverse.i16",
        "Bitreverse.i8",
        "Udiv.i32",
        "Urem.i32.var",
        "Udiv.i16.var",
        "Urem.i8",
        "Udiv.i8.var",
        "Urem.i8.var",
    ];
    for w in want {
        assert!(got.iter().any(|g| g == w), "the IR has no {w}: {got:?}");
    }
}

#[test]
fn abs_matches_native() {
    let l = lifted("gaps::ops_abs");
    for (i, x) in words(300, 21).into_iter().enumerate() {
        for y in [0u8, 1, 0x7f, 0x80, 0x81, 0xff, i as u8] {
            let want = gaps::ops_abs(x as i32, y as i8) as u32;
            check(&l, "ops_abs", &[x, u32::from(y)], want, 1);
        }
    }
}

#[test]
fn bitreverse_matches_native() {
    let l = lifted("gaps::ops_rev");
    for (i, x) in words(400, 22).into_iter().enumerate() {
        let (y, z) = ((x >> 7) as u16 ^ i as u16, (x >> 3) as u8);
        let want = gaps::ops_rev(x, y, z);
        check(&l, "ops_rev", &[x, u32::from(y), u32::from(z)], want, 1);
    }
}

/// Divisions against native code: the 32-bit run-time divisor from 1 to
/// above `2^31`, and the narrow ones with small and large operands.
#[test]
fn divisions_match_native() {
    let l = lifted("gaps::ops_divide");
    let w = words(100, 23);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 7 + 3) % w.len()] >> (i % 32));
        for (c, d) in [(w[i] as u16, b as u8), (3, 200), (0xffff, 1), (0, 0)] {
            let want = gaps::ops_divide(a, b, c, d);
            check(&l, "ops_divide", &[a, b, c.into(), d.into()], want, 1);
        }
    }
    // divisors above 2^31 and dividends above them
    for a in [u32::MAX, 0xfedc_ba98, 0x9000_0000, 0x8000_0000, 7] {
        for b in [0x8000_0001, 0x8765_4321, 0xc000_0001, 0xffff_fff1, u32::MAX] {
            let want = gaps::ops_divide(a, b, 0x1234, 0x56);
            check(&l, "ops_divide", &[a, b, 0x1234, 0x56], want, 1);
        }
    }
    let l = lifted("gaps::ops_divide8");
    for a in (0..=255u8).step_by(17) {
        for b in 0..=255u8 {
            let want = gaps::ops_divide8(a, b);
            check(&l, "ops_divide8", &[a.into(), b.into()], want.into(), 1);
        }
    }
}

/// Each unrolled loop: the bound the lifter states (the constant trip
/// count 8, or the shift to zero, `ceil(32 / k) + 1`), a marked top for
/// every iteration, and the result against native code.
#[test]
#[ignore = "tier2"]
fn tier2_unrolled_loops_match_native() {
    let _budget = recant_meter::budget!();
    let bounds = [
        ("gaps::ops_pow", "bb2", 33),
        ("gaps::ops_branch_loop", "bb2", 33),
        ("gaps::ops_const_loop", "bb5", 8),
        ("gaps::ops_halve", "bb2", 17),
    ];
    for (name, block, times) in bounds {
        let l = lifted(name);
        let want = [Unrolled {
            block: block.to_string(),
            times,
        }];
        assert_eq!(l.unrolled, want, "{name}");
        // one mark per iteration, each a loop top with its relation
        let marks: Vec<Option<usize>> = l.headers.iter().map(|h| h.iteration).collect();
        assert_eq!(marks, (0..times).map(Some).collect::<Vec<_>>(), "{name}");
        assert!(l.headers.iter().all(|h| h.block == block), "{name}");
    }
    let (pow, branch) = (lifted("gaps::ops_pow"), lifted("gaps::ops_branch_loop"));
    let (steps, halve) = (lifted("gaps::ops_const_loop"), lifted("gaps::ops_halve"));
    let w = words(30, 24);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 5 + 1) % w.len()]);
        for e in [0, 3, b >> (i % 32), u32::MAX] {
            check(&pow, "ops_pow", &[a, e], gaps::ops_pow(a, e), 1);
        }
        check(
            &branch,
            "ops_branch_loop",
            &[a, b],
            gaps::ops_branch_loop(a, b),
            1,
        );
        check(&steps, "ops_const_loop", &[a], gaps::ops_const_loop(a), 1);
        for d in [0, 1, 3, b, b >> 20] {
            check(&halve, "ops_halve", &[a, d], gaps::ops_halve(a, d), 1);
        }
    }
}

/// The bound rules are a guess: `wrong_bound` runs `n` times, but rule 2
/// states a bound by its mask, which is shifted to zero. Up to 32 iterations the lift
/// agrees with native code; past the bound the run stops with `SAssert`,
/// never a wrong word. The certificate refutes it (recant-smt).
#[test]
fn a_wrong_bound_guess_stops_the_run() {
    let l = lifted("gaps::wrong_bound");
    // rustc unrolls the loop four times and adds an epilogue loop: both
    // are unrolled by rule 2's guess (the mask shifts by 4, and by 1)
    let times: Vec<usize> = l.unrolled.iter().map(|u| u.times).collect();
    assert_eq!(times, [33, 9], "{:?}", l.unrolled);
    for n in [0, 1, 5, 31, 32] {
        check(
            &l,
            "wrong_bound",
            &[0xdead_beef, n],
            gaps::wrong_bound(0xdead_beef, n),
            1,
        );
    }
    let c = l.checked().expect("checked");
    for n in [40, 100, u32::MAX] {
        let got = recant_mir::interp::run(
            &c,
            recant_mir::ir::Dir::Forward,
            recant_lift::FUEL,
            1,
            &l.store(&[7, n]),
        );
        assert_eq!(got, Err(recant_mir::interp::Stop::Assert), "n = {n}");
    }
}

/// An unrolled loop of blocks, one with a read after the loop, and the
/// divisions on the backend and the emulator, forward and backward.
#[test]
fn unrolled_loops_and_divisions_on_the_emulator() {
    type Native = fn(&[u32]) -> u32;
    let cases: [(&str, Native, usize); 3] = [
        (
            "gaps::ops_branch_loop",
            |a| gaps::ops_branch_loop(a[0], a[1]),
            2,
        ),
        ("gaps::ops_halve", |a| gaps::ops_halve(a[0], a[1]), 2),
        (
            "gaps::ops_divide",
            |a| gaps::ops_divide(a[0], a[1], a[2] as u16, a[3] as u8),
            4,
        ),
    ];
    for (name, native, arity) in cases {
        let l = lifted(name);
        let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
        for a in words(16, 25).chunks(arity).filter(|a| a.len() == arity) {
            let args: Vec<u32> = a
                .iter()
                .zip(&l.inputs)
                .map(|(x, w)| x & recant_lift::ops::mask(*w))
                .collect();
            let start = l.store(&args);
            let mut end = start.clone();
            end[l.out()] = native(&args);
            let fwd = c.run(c.load(&start, EmuDir::Forward), 10_000_000);
            assert_eq!(fwd, Outcome::Done(end.clone()), "{name}{args:x?}");
            let back = c.run(c.load(&end, EmuDir::Backward), 10_000_000);
            assert_eq!(back, Outcome::Done(start), "{name}{args:x?}");
        }
    }
}

/// A loop of more than one block with a run-time trip count: no bound to
/// unroll it by.
#[test]
fn unbounded_loops_of_blocks_are_refused() {
    let e = recant_lift::lift(ir(), "gaps::refused_branch_loop").expect_err("refused");
    let Error::Unstructured { msg, .. } = &e else {
        panic!("not unstructured: {e}");
    };
    assert!(msg.starts_with("a loop of more than one block"), "{e}");
    assert!(msg.contains("no trip-count bound"), "{e}");
}

/// A loop inside a loop is refused, though each alone has a bound.
#[test]
fn nested_loops_are_refused() {
    let e = recant_lift::lift(ir(), "gaps::refused_nested").expect_err("refused");
    let Error::Unstructured { msg, .. } = &e else {
        panic!("not unstructured: {e}");
    };
    assert!(msg.starts_with("a loop inside a loop"), "{e}");
}
