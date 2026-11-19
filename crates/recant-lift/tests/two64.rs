//! Two-word `i64` values (#496, `recant_lift::two64`): the real programs
//! `fir::round_sat_q15` and `iir::round_sat_q14` (`(acc + 2^(s-1)) >> s`
//! clamped to `i16`, `acc` an `i64` parameter) lifted and run on the R-MIR
//! interpreter and the backend's emulator, forward and backward, against
//! the workload's own function at the saturation edges, the rounding
//! ties, the carries into the high word and 200 other words; on core.bend;
//! and the near misses (rustc's IR with one line changed), each refused by
//! name. The checker's twins are in recant-smt's `tests/certs/two64.rs`.

#[allow(dead_code)] // the fixture's other helpers serve kernels.rs
mod support;
#[allow(dead_code)] // the checker's refusals serve recant-smt
#[path = "support/two64_ir.rs"]
mod two64_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{Error, Lifted};
use recant_workloads::{fir, iir};
use std::path::Path;
use support::{check, ir, words};
use two64_ir::PATHS;

/// The crate `workloads` of `fir.rs` and `iir.rs` alone, compiled once.
fn dsp_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("workloads-dsp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = dir.join("lib.rs");
        std::fs::write(&src, two64_ir::root(env!("CARGO_MANIFEST_DIR"))).expect("the root");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

/// The workload's own function `k` of [`PATHS`], as its `i16` word.
fn reference(k: usize, acc: i64) -> u32 {
    let r = match k {
        0 => fir::round_sat_q15(acc),
        _ => iir::round_sat_q14(acc),
    };
    u32::from(r as u16)
}

/// The inputs of the function that shifts by `s`: each saturation edge
/// and rounding tie with its neighbours, the low words that carry into the
/// high word (for 5 high words), the ends of the range, 4 words whose
/// shifted high word is the clamp bound's, and 200 words
/// (each `acc` with `acc + 2^(s-1)` in range: the workload's sum does not
/// wrap).
fn accs(s: u32) -> Vec<i64> {
    let half = 1i64 << (s - 1);
    let mut out = Vec::new();
    for edge in [
        (32768i64 << s) - half,
        (32767i64 << s) - half,
        (-32767i64 << s) - half,
        (-32768i64 << s) - half,
        -half,
        0,
        half,
    ] {
        out.extend((-2..=2).map(|d| edge + d));
    }
    for h in [-1i64, 0, 1, 0x7fff_fffe, -0x8000_0000] {
        out.extend((-2..=2).map(|d| (h << 32) + (1i64 << 32) - half + d));
    }
    out.extend([i64::MIN, i64::MIN + 1, i64::MAX - half, -1, 1]);
    // `acc >> s` with the clamp bound's high word (0 or -1) and a low word
    // whose sign bit differs: `smax`/`smin` compare those low words unsigned
    for k in [1i64, 3] {
        out.extend([(k << (s + 30)) - half, -(k << (s + 30)) - half]);
    }
    let ws = words(400, 496 + u64::from(s));
    out.extend(
        ws.chunks(2)
            .map(|p| ((u64::from(p[1]) << 32) | u64::from(p[0])) as i64),
    );
    out.retain(|a| a.checked_add(half).is_some());
    out
}

/// Each real program lifts with an `i64` parameter as two words, and on
/// the interpreter and the emulator it equals the workload's function at
/// every input of [`accs`], forward, and backward from each end.
#[test]
fn round_sat_runs_on_the_interpreter_and_the_emulator() {
    for (k, path) in PATHS.iter().enumerate() {
        let l: Lifted = recant_lift::lift(dsp_ir(), path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(
            (l.inputs.as_slice(), l.out_widths.as_slice()),
            (&[32, 32][..], &[16][..])
        );
        let st = &l.stats;
        assert_eq!(
            (st.compute, st.ancillas, st.rmir_instructions),
            (24, 22, 49),
            "{path}"
        );
        let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
        let (mut runs, mut steps) = (0, 0);
        for acc in accs(15 - k as u32) {
            let (lo, hi) = (acc as u32, (acc >> 32) as u32);
            let want = reference(k, acc);
            check(&l, path, &[lo, hi], want, 64);
            let start = l.store(&[lo, hi]);
            let mut end = start.clone();
            end[l.outputs[0]] = want;
            steps = 0;
            let fwd = c.run_seen(c.load(&start, EmuDir::Forward), 1_000_000, |_| steps += 1);
            assert_eq!(fwd, Outcome::Done(end.clone()), "{path}({acc})");
            let back = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
            assert_eq!(back, Outcome::Done(start), "{path}({acc}) backward");
            runs += 1;
        }
        // straight-line code: every static word runs once
        let words = c.program.machine.prog.len();
        assert_eq!(runs, 269, "{path}: the inputs");
        assert_eq!((words, steps), (TWO64_WORDS, TWO64_WORDS), "{path}");
    }
}

/// The PISA-T static words of each real program (and its forward steps).
const TWO64_WORDS: usize = 284;

/// Each program on core.bend's `exec` (Bend 2): from each start forward
/// (then backward from its outcome) and backward from the golden end, the
/// same stores as the interpreter. Run it with `cargo test -p recant-lift
/// --test two64 -- --ignored core_bend`.
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn round_sat_runs_on_core_bend() {
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome as Core;
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (k, path) in PATHS.iter().enumerate() {
        let l = recant_lift::lift(dsp_ir(), path).expect("lifts");
        let t = recant_syntax::lower::lower(&l.program).expect("core terms");
        let s = 15 - k as i64;
        for acc in [
            (32768i64 << s) - (1 << (s - 1)),
            (-32768i64 << s) - (1 << (s - 1)) - 1,
            (1i64 << 32) - 1,
            -0x1234_5678_9abc,
        ] {
            let (lo, hi) = (acc as u32, (acc >> 32) as u32);
            let start = l.store(&[lo, hi]);
            let mut end = start.clone();
            end[l.outputs[0]] = reference(k, acc);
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
    }
    let core = include_str!("../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-lift-two64").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// The near misses, rustc's IR with one line changed: each is refused by
/// the two-word reading by name, and `lift` refuses it with the 32-bit
/// reading's refusal, as before the form (the two-word reading adds
/// nothing to a refusal).
#[test]
fn near_misses_of_the_two_word_form_are_refused() {
    let path = PATHS[0];
    let mut n = 0;
    for nm in two64_ir::near_misses(dsp_ir()) {
        let e = match recant_lift::two64::read(&nm.ir, path) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("{}: read as two words", nm.what),
        };
        assert!(
            e.contains(nm.lifter),
            "{}: {:?} not in {e}",
            nm.what,
            nm.lifter
        );
        match recant_lift::lift(&nm.ir, path) {
            Err(Error::Unsupported { construct, .. }) => {
                assert!(!construct.contains("two-word"), "{}: {construct}", nm.what);
            }
            Err(e) => assert!(!e.to_string().contains("two-word"), "{}: {e}", nm.what),
            Ok(_) => panic!("{}: lifted", nm.what),
        }
        n += 1;
    }
    assert_eq!(n, 13);
    assert!(recant_lift::two64::read(dsp_ir(), path).is_ok());
}
