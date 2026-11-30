//! The lifter's second fixture (issue #156,
//! `crates/recant-lift-kernels/src/gaps.rs`): `llvm.abs` with both flags,
//! `llvm.bitreverse`, `udiv` and `urem` by constants and run-time
//! divisors, and the loops the lifter unrolls (of one block and of more,
//! by both bound rules), compiled by rustc as the crate `gaps` and lifted;
//! each against the native function on the interpreter, forward and
//! backward, and some on the backend and the emulator. The two loops it
//! still refuses give their exact reasons.

#[allow(dead_code)]
use crate::support;

#[path = "../../../recant-lift-kernels/src/gaps.rs"]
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
    IR.get_or_init(|| support::ir::compile_crate_host(SOURCE, "gaps", 0))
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
    let _budget = recant_meter_budgets::budget!();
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
            steps: None,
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
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(w.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (next, w) = (&next, &w);
                let (pow, branch, steps, halve) = (&pow, &branch, &steps, &halve);
                s.spawn(recant_meter::carry(move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= w.len() {
                            break;
                        }
                        let (a, b) = (w[i], w[(i * 5 + 1) % w.len()]);
                        for e in [0, 3, b >> (i % 32), u32::MAX] {
                            check(pow, "ops_pow", &[a, e], gaps::ops_pow(a, e), 1);
                        }
                        check(
                            branch,
                            "ops_branch_loop",
                            &[a, b],
                            gaps::ops_branch_loop(a, b),
                            1,
                        );
                        check(steps, "ops_const_loop", &[a], gaps::ops_const_loop(a), 1);
                        for d in [0, 1, 3, b, b >> 20] {
                            check(halve, "ops_halve", &[a, d], gaps::ops_halve(a, d), 1);
                        }
                    }
                }))
            })
            .collect();
        for h in handles {
            h.join().expect("unrolled loop thread");
        }
    });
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

/// A loop inside a loop (issue #198): the outer loop is unrolled first
/// (rule 2, 5 times), then each of its 5 copies of the inner loop (rule 2,
/// 5 times), in that order; one marked top per iteration, outer and
/// inner, each once; the result against native code on the interpreter
/// (forward and backward) and the emulator (forward and backward), on the
/// edge words. `tier2_nested_loops_match_native` sweeps more words.
#[test]
fn nested_loops_match_native() {
    let l = lifted("gaps::nested");
    let mut want = vec![Unrolled {
        block: "bb3.preheader".to_string(),
        times: 5,
        steps: None,
    }];
    want.extend((0..5).map(|j| Unrolled {
        block: recant_lift::unroll::copy_label("bb4", j),
        times: 5,
        steps: None,
    }));
    assert_eq!(l.unrolled, want);
    let mut tops: Vec<(&str, Option<usize>)> = l
        .headers
        .iter()
        .map(|h| (h.block.as_str(), h.iteration))
        .collect();
    let mut stated: Vec<(&str, Option<usize>)> = Vec::new();
    for u in &want {
        stated.extend((0..u.times).map(|j| (u.block.as_str(), Some(j))));
    }
    tops.sort();
    stated.sort();
    assert_eq!(tops, stated, "one header per iteration, each once");
    for (x, y) in [
        (0, 0),
        (1, 0),
        (0xffff_ffff, 0xffff_ffff),
        (0x8000_0000, 0x1234_5678),
    ] {
        check(&l, "nested", &[x, y], gaps::nested(x, y), 1);
    }
    let edges = [0xffff_ffff, 0xffff_ffff, 0x0100_0000, 0xdead_beef];
    on_the_emulator(&l, "nested", gaps::nested, &edges);
}

/// [`nested_loops_match_native`] on more words: a sweep of shifted words
/// on the interpreter, and more pairs on the emulator.
#[test]
#[ignore = "tier2"]
fn tier2_nested_loops_match_native() {
    let _budget = recant_meter_budgets::budget!();
    let l = lifted("gaps::nested");
    let w = words(24, 26);
    let emu_args = words(16, 27);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(w.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        let emu = s.spawn(recant_meter::carry(|| {
            on_the_emulator(&l, "nested", gaps::nested, &emu_args);
        }));
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (next, w, l) = (&next, &w, &l);
                s.spawn(recant_meter::carry(move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= w.len() {
                            break;
                        }
                        let (a, b) = (w[i], w[(i * 7 + 3) % w.len()]);
                        for x in [a, a >> (i % 32), 0, 1] {
                            for y in [b, b >> 20, 0] {
                                check(l, "nested", &[x, y], gaps::nested(x, y), 1);
                            }
                        }
                    }
                }))
            })
            .collect();
        for h in handles {
            h.join().expect("nested loop thread");
        }
        emu.join().expect("nested emulator thread");
    });
}

/// `l`, the lift of `name` (native `native`), on the backend and the
/// emulator, forward and backward, on the pairs of `args`.
fn on_the_emulator(l: &Lifted, name: &str, native: fn(u32, u32) -> u32, args: &[u32]) {
    let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
    for a in args.chunks(2) {
        let start = l.store(a);
        let mut end = start.clone();
        end[l.out()] = native(a[0], a[1]);
        let fwd = c.run(c.load(&start, EmuDir::Forward), 10_000_000);
        assert_eq!(fwd, Outcome::Done(end.clone()), "{name}{a:x?}");
        let back = c.run(c.load(&end, EmuDir::Backward), 10_000_000);
        assert_eq!(back, Outcome::Done(start), "{name}{a:x?}");
    }
}

/// An in-place shift loop inside an unrolled loop (#204, as `gcd`'s): the
/// outer loop unrolled 5 times (rule 2), and in each copy the shift loop
/// in place (one header per copy, no iteration); the result against
/// native code on the interpreter and the emulator, forward and backward,
/// on edge pairs (`y`'s 0 to 31 shifts: `x ^ k` with its low bits 0).
#[test]
fn a_shift_loop_inside_an_unrolled_loop_matches_native() {
    let _budget = recant_meter_budgets::budget!();
    let l = lifted("gaps::shift_in_loop");
    let want = [Unrolled {
        block: "bb2".to_string(),
        times: 5,
        steps: None,
    }];
    assert_eq!(l.unrolled, want);
    let mut inner: Vec<&str> = l
        .headers
        .iter()
        .filter(|h| h.iteration.is_none())
        .map(|h| h.block.as_str())
        .collect();
    inner.sort_unstable();
    let copies: Vec<String> = (0..5)
        .map(|j| recant_lift::unroll::copy_label("bb3", j))
        .collect();
    assert_eq!(inner, copies, "the shift loop in place in each copy");
    let mut pairs = Vec::new();
    for x in [0, 1, 0xff, 0x100, 0xffff_ffff, 0x8000_0000, 0xdead_beef] {
        for k in [0, 1, x, x ^ 0x8000_0000, 0x40, 0xffff_ffff, 0x1234_5678] {
            check(&l, "shift_in_loop", &[x, k], gaps::shift_in_loop(x, k), 32);
            pairs.extend([x, k]);
        }
    }
    on_the_emulator(&l, "shift_in_loop", gaps::shift_in_loop, &pairs);
}

/// A loop inside a loop whose nested unrolling (33 by 33 iterations) is
/// past the lifter's size limit is refused, by its size.
#[test]
fn nested_loops_past_the_size_limit_are_refused() {
    let e = recant_lift::lift(ir(), "gaps::refused_nested").expect_err("refused");
    let Error::Unstructured { msg, .. } = &e else {
        panic!("not unstructured: {e}");
    };
    assert!(
        msg.starts_with(
            "the unrolled function has 7991 instructions, more than the lifter's limit of 7000"
        ),
        "{e}"
    );
}

/// Guarded panics (#212), each a stated precondition, never hidden:
/// `panic_divide` (rustc's guard of `a / b`) and `panic_guard` (an
/// explicit `panic!`) lift, and the lifter states each guard (its block,
/// condition, the value that panics and the `noreturn` callee). Off the
/// panic path, the interpreter and the emulator agree with native code,
/// forward and backward. On it native code panics, and recant-smt's
/// `a_run_that_would_panic_breaks_its_precondition` shows the stated
/// precondition false there.
#[test]
fn guarded_panics_are_stated_and_agree_off_the_panic_path() {
    type Native = fn(u8, u8) -> u8;
    type Panics = fn(u8, u8) -> bool;
    let cases: [(&str, Native, &str, Panics); 2] = [
        (
            "gaps::panic_divide",
            gaps::panic_divide,
            "panic_const_div_by_zero",
            |_, b| b == 0,
        ),
        (
            "gaps::panic_guard",
            gaps::panic_guard,
            "panic_fmt",
            |a, b| b > a,
        ),
    ];
    for (name, native, callee, panics) in cases {
        let l = lifted(name);
        let [p] = l.panics.as_slice() else {
            panic!("{name}: one stated panic, not {:?}", l.panics);
        };
        let cond = Operand::Local("_3".to_string());
        assert_eq!(
            (p.block.as_str(), &p.cond, p.on),
            ("start", &cond, true),
            "{name}"
        );
        assert!(p.callee.ends_with(callee), "{name}: {}", p.callee);
        let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
        let (mut ran, mut panicked) = (0, 0);
        for a in (0..=255u8).step_by(17).chain([254, 255]) {
            for b in 0..=255u8 {
                if panics(a, b) {
                    assert!(std::panic::catch_unwind(|| native(a, b)).is_err(), "{name}");
                    panicked += 1;
                    continue;
                }
                let want = native(a, b);
                check(&l, name, &[a.into(), b.into()], want.into(), 1);
                if b % 16 == 1 {
                    let start = l.store(&[a.into(), b.into()]);
                    let mut end = start.clone();
                    end[l.out()] = want.into();
                    let fwd = c.run(c.load(&start, EmuDir::Forward), 10_000_000);
                    assert_eq!(fwd, Outcome::Done(end.clone()), "{name}({a}, {b})");
                    let back = c.run(c.load(&end, EmuDir::Backward), 10_000_000);
                    assert_eq!(back, Outcome::Done(start), "{name}({a}, {b})");
                }
                ran += 1;
            }
        }
        assert!(
            ran > 0 && panicked > 0,
            "{name}: {ran} runs, {panicked} panics"
        );
    }
}

/// A panic block reached with no guard, or from both arms of a branch, is
/// refused with its reason: the lifter states only guarded panics.
#[test]
fn unguarded_panics_are_refused() {
    let ir = ir();
    let sym = symbol_of(ir, "panic_guard");
    let def = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains(&sym))
        .expect("define");
    let branch = ir
        .lines()
        .skip(def)
        .position(|l| l.contains("br i1 %_3"))
        .expect("branch")
        + def;
    let swap = |to: &str| -> String {
        let mut lines: Vec<String> = ir.lines().map(str::to_string).collect();
        lines[branch] = to.to_string();
        lines.join("\n")
    };
    for (to, why) in [
        ("  br label %bb1", "an unguarded call to `@"),
        (
            "  br i1 %_3, label %bb1, label %bb1",
            "a branch whose both targets panic",
        ),
    ] {
        let e = recant_lift::lift(&swap(to), "gaps::panic_guard").expect_err("refused");
        assert!(e.to_string().contains(why), "{to}: {e}");
    }
}

/// Hand-made IR of `@f` with a panic block nothing guards: in the entry
/// block, or named by no branch (`body` is the function's blocks). The
/// panic is no stated precondition, so both are refused (#212). The call,
/// its `declare` and the attribute group that makes it `noreturn` are in
/// rustc's printed form (#509: the gate takes only that form).
pub fn unguarded_panic_ir(body: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f(i32 noundef %x) {{\n{body}}}\n\ndeclare void @p() unnamed_addr #0\n\n{PANIC_GROUP}\n"
    )
}

/// rustc's attribute group of a panic function.
pub const PANIC_GROUP: &str = "attributes #0 = { cold noinline noreturn nonlazybind uwtable \"probe-stack\"=\"inline-asm\" \"target-cpu\"=\"x86-64\" }";

/// The entry block that panics, and a panic block that no branch reaches.
pub const UNGUARDED_PANICS: [&str; 2] = [
    "start:\n  tail call void @p() #1\n  unreachable\nbb1:\n  ret i32 %x\n",
    "start:\n  br label %bb1\ndead:\n  tail call void @p() #1\n  unreachable\nbb1:\n  ret i32 %x\n",
];

/// A panic in the entry block, or in a block no branch reaches, is
/// refused: no condition guards it (a function that always panics is no
/// identity).
#[test]
fn a_panic_no_branch_guards_is_refused() {
    for (body, why) in UNGUARDED_PANICS
        .iter()
        .zip(["an unguarded call to `@p`", "no branch reaches"])
    {
        let e = recant_lift::lift(&unguarded_panic_ir(body), "f").expect_err("refused");
        assert!(e.to_string().contains(why), "{body}: {e}");
    }
}

/// A guarded panic inside a loop the lifter unrolls (#212,
/// `panic_in_loop`): stated once, for the loop's block, and off the panic
/// path the same words as native code on the interpreter and the
/// emulator, forward and backward; on it native code panics.
#[test]
fn a_guarded_panic_in_an_unrolled_loop_agrees_off_the_panic_path() {
    let l = lifted("gaps::panic_in_loop");
    assert_eq!(l.unrolled.len(), 1, "{:?}", l.unrolled);
    let [p] = l.panics.as_slice() else {
        panic!("one stated panic, not {:?}", l.panics);
    };
    assert_eq!(
        (p.block.as_str(), &p.cond, p.on),
        ("bb2", &Operand::Local("3".into()), true)
    );
    let m = u32::MAX;
    let pairs = [
        (0, 0xff),
        (0, 0),
        (1, 0),
        (1, 0xff),
        (0x100, 0x1f),
        (m, 0),
        (m, 0x100),
        (0x1234_5678, 0x9abc_de00),
        (1 << 31, 7),
    ];
    let mut args = Vec::new();
    let mut panicked = 0;
    for (x, k) in pairs {
        let Ok(want) = std::panic::catch_unwind(|| gaps::panic_in_loop(x, k)) else {
            panicked += 1;
            continue;
        };
        check(&l, "panic_in_loop", &[x, k], want, 1);
        args.extend([x, k]);
    }
    on_the_emulator(&l, "panic_in_loop", gaps::panic_in_loop, &args);
    assert!(
        panicked > 0 && args.len() >= 8,
        "{panicked} panics, {args:x?}"
    );
}

/// The symbol of the fixture's function `name`.
fn symbol_of(ir: &str, name: &str) -> String {
    let l = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(&format!("{}{name}(", name.len())))
        .expect("the function");
    let at = l.find('@').expect("symbol") + 1;
    l[at..at + l[at..].find('(').expect("(")].to_string()
}
