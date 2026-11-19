//! The two-word 64-bit division by a constant (#498,
//! `recant_lift::two64`): the real program `q16::wrap_angle` (`a - 2 PI
//! floor((a + PI) / 2 PI)`, rustc's `sdiv`, `srem` and `ashr 63` of `i64`
//! by `2 PI = 411,774`) lifted and run on the R-MIR interpreter and the
//! backend's emulator, forward and backward, against the workload's own
//! function at the boundaries of the division and 200 other words; on
//! core.bend; and the near misses (rustc's IR with one line changed), each
//! refused by name. The checker's twins are in recant-smt's
//! `tests/certs/two64_div.rs`.

#[allow(dead_code)] // the fixture's other helpers serve kernels.rs
mod support;
#[allow(dead_code)] // the checker's refusals serve recant-smt
#[path = "support/two64_div_ir.rs"]
mod two64_div_ir;
#[allow(dead_code)] // the checker's refusals serve recant-smt
#[path = "support/two64_ir.rs"]
mod two64_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_workloads::q16;
use support::{check, ir, words};
use two64_div_ir::PATH;

/// The crate `workloads` of `q16.rs` alone, compiled once.
fn q16_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        two64_div_ir::compiled(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            ir::compile_crate_host,
        )
    })
}

/// The inputs: for each multiple `m` of `2 PI` that `a + PI` can reach
/// at the ends and around 0 (the dividend's boundaries), `m - PI` and its
/// neighbours (±1, ±2); the ends of `i32` with their neighbours; 0, ±1,
/// ±PI; and 200 other words.
fn inputs() -> Vec<i32> {
    let (pi, circle) = (i64::from(q16::PI), 2 * i64::from(q16::PI));
    let mut out: Vec<i64> = Vec::new();
    let (lo, hi) = (i64::from(i32::MIN) + pi, i64::from(i32::MAX) + pi);
    for k in [
        lo.div_euclid(circle),
        -2,
        -1,
        0,
        1,
        2,
        hi.div_euclid(circle),
    ] {
        let m = k * circle;
        out.extend((-2..=2).map(|d| m - pi + d));
    }
    for e in [i64::from(i32::MIN), i64::from(i32::MAX), 0, pi, -pi] {
        out.extend((-2..=2).map(|d| e + d));
    }
    out.extend(words(200, 498).iter().map(|w| i64::from(*w as i32)));
    let mut out: Vec<i32> = out
        .into_iter()
        .filter_map(|a| i32::try_from(a).ok())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The PISA-T static words of the lifted `wrap_angle`.
const WORDS: usize = 18_979;

/// `wrap_angle` lifts, and on the interpreter and the emulator it equals
/// the workload's function at every input of [`inputs`], forward, and
/// backward from each end.
#[test]
fn wrap_angle_runs_on_the_interpreter_and_the_emulator() {
    let l: Lifted = recant_lift::lift(q16_ir(), PATH).unwrap_or_else(|e| panic!("{PATH}: {e}"));
    assert_eq!(
        (l.inputs.as_slice(), l.out_widths.as_slice()),
        (&[32][..], &[32][..])
    );
    let st = &l.stats;
    assert_eq!(
        (st.compute, st.ancillas, st.rmir_instructions),
        (643, 533, 1287)
    );
    let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
    assert_eq!(c.program.machine.prog.len(), WORDS, "static words");
    let mut runs = 0;
    for a in inputs() {
        let want = q16::wrap_angle(a) as u32;
        check(&l, PATH, &[a as u32], want, 64);
        let start = l.store(&[a as u32]);
        let mut end = start.clone();
        end[l.outputs[0]] = want;
        let fwd = c.run(c.load(&start, EmuDir::Forward), 1_000_000);
        assert_eq!(fwd, Outcome::Done(end.clone()), "{PATH}({a})");
        let back = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
        assert_eq!(back, Outcome::Done(start), "{PATH}({a}) backward");
        runs += 1;
    }
    assert_eq!(runs, 233);
}

/// The crate `workloads` of `q16.rs` alone, compiled for RV32IM (#536).
fn q16_ir32() -> &'static str {
    fn rv32(source: &str, name: &str, debuginfo: u8) -> String {
        ir::compile_crate_for(source, name, debuginfo, "riscv32im-unknown-none-elf")
    }
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        two64_div_ir::compiled(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            rv32,
        )
    })
}

/// RV32IM's `wrap_angle` (#536): LLVM writes its `srem i64` as `sdiv`,
/// `mul` and `sub`, and the two-word form reads `sub i64` as its group
/// (the low words' difference, the borrow, the high words' difference
/// less the borrow). The lift equals the workload's function at every
/// input of [`inputs`] on the interpreter, forward and backward, and on
/// the emulator at 24 of them.
#[test]
fn rv32im_wrap_angle_runs_on_the_interpreter_and_the_emulator() {
    let ir32 = q16_ir32();
    assert!(
        ir32.contains("%_9.i.decomposed = sub i64 %_8, %0"),
        "the split"
    );
    let l: Lifted = recant_lift::lift(ir32, PATH).unwrap_or_else(|e| panic!("{PATH}: {e}"));
    let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
    for (k, a) in inputs().into_iter().enumerate() {
        let want = q16::wrap_angle(a) as u32;
        check(&l, PATH, &[a as u32], want, 64);
        if k % 10 == 0 {
            let start = l.store(&[a as u32]);
            let mut end = start.clone();
            end[l.outputs[0]] = want;
            let fwd = c.run(c.load(&start, EmuDir::Forward), 1_000_000);
            assert_eq!(fwd, Outcome::Done(end.clone()), "{PATH}({a})");
            let back = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
            assert_eq!(back, Outcome::Done(start), "{PATH}({a}) backward");
        }
    }
}

/// `wrap_angle` on core.bend's `exec` (Bend 2): from each start forward
/// (then backward from its outcome) and backward from the golden end, the
/// same stores as the interpreter. Run it with `cargo test -p recant-lift
/// --test two64_div -- --ignored core_bend`.
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn wrap_angle_runs_on_core_bend() {
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome as Core;
    let l = recant_lift::lift(q16_ir(), PATH).expect("lifts");
    let t = recant_syntax::lower::lower(&l.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    let circle = 2 * q16::PI;
    for a in [i32::MIN, i32::MAX, circle - q16::PI, -circle - q16::PI - 1] {
        let start = l.store(&[a as u32]);
        let mut end = start.clone();
        end[l.outputs[0]] = q16::wrap_angle(a) as u32;
        let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse,
            and_back,
            fuel: recant_lift::FUEL,
            budget: 64,
            start: s.to_vec(),
            vars: t.vars,
        };
        execs.push(mk(false, true, &start));
        execs.push(mk(true, false, &end));
        want.push(vec![Core::Ok(end), Core::Ok(start.clone())]);
        want.push(vec![Core::Ok(start)]);
    }
    let core = include_str!("../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-lift-two64-div").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// The near misses, rustc's IR with one line changed: each is refused by
/// the two-word reading by name, and `lift` refuses it with the 32-bit
/// reading's refusal (the two-word reading adds nothing to it).
#[test]
fn near_misses_of_the_division_are_refused() {
    let mut n = 0;
    for nm in two64_div_ir::near_misses(q16_ir()) {
        let e = match recant_lift::two64::read(&nm.ir, PATH) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("{}: read as two words", nm.what),
        };
        assert!(
            e.contains(nm.lifter),
            "{}: {:?} not in {e}",
            nm.what,
            nm.lifter
        );
        let first = recant_lift::lift(&nm.ir, PATH).expect_err(nm.what);
        assert!(
            !first.to_string().contains("two-word"),
            "{}: {first}",
            nm.what
        );
        n += 1;
    }
    assert_eq!(n, two64_div_ir::NEAR_MISSES);
}
