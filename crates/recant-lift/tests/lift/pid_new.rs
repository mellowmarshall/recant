//! Real-IR lift, execution, closed-loop `PidQ15::new -> PidQ15::step`,
//! near-miss, and semantic mutant tests for untouched production
//! `recant_workloads::pid::PidQ15::new` on RV32IM (#1336).

use crate::{key_gen_ir, pid_new_ir};

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::pid::{GainsQ16, PidQ15};

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    pid_new_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone(dbg: u8) -> &'static str {
    pid_new_ir::standalone(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), dbg)
}

/// Run lifted `PidQ15::new` on R-MIR and compiled PISA-T (forward & backward)
/// and return the 8 result words `[integ.lo, integ.hi, kp, ki, kd, out_min,
/// out_max, prev_meas.tag]`.
fn exec_new(l: &Lifted, gains: GainsQ16, out_min: i16, out_max: i16, label: &str) -> [u32; 8] {
    let w = l
        .memory
        .as_ref()
        .expect("PidQ15::new reads gains from memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let args = [u32::from(out_min as u16), u32::from(out_max as u16)];
    let mem = [gains.kp as u32, gains.ki as u32, gains.kd as u32];
    let mut start = w.store(l, &args);
    start.extend_from_slice(&mem);

    let got = run(&c, Dir::Forward, FUEL, 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd interp"
    );
    assert_eq!(
        &got[got.len() - 3..],
        &mem,
        "{label} read-only gains modified"
    );
    for (from, to, dir) in [
        (&start, &got, EmuDir::Forward),
        (&got, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{label} emu {dir:?}"),
            o => panic!("{label} emu {dir:?}: {o:?}"),
        }
    }
    let mut out = [0u32; 8];
    for (dst, &idx) in out.iter_mut().zip(&l.outputs) {
        *dst = got[idx];
    }
    out
}

/// Pack the 8 output words of lifted `PidQ15::new` into the 16-word RV32IM
/// `PidQ15` data-memory layout expected by lifted `PidQ15::step`, placing
/// arbitrary `junk_prev` in the uninitialized `Option<i16>::None` payload slot.
fn pack_from_new(words: [u32; 8], junk_prev: i16) -> Vec<u32> {
    let mut mem = vec![0u32; 16];
    mem[0] = words[0]; // integ.lo
    mem[2] = words[1]; // integ.hi
    mem[4] = words[2]; // kp
    mem[6] = words[3]; // ki
    mem[8] = words[4]; // kd
    mem[10] = words[5]; // out_min
    mem[11] = words[6]; // out_max
    mem[12] = words[7]; // prev_meas tag (0 = None)
    mem[13] = u32::from(junk_prev as u16);
    mem
}

fn check_build(label: &str, ir: &str) {
    let sym = pid_new_ir::pid_new(ir);
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{label}: {e}"));
    assert_eq!(l.inputs, [16, 16, 32, 32, 32], "{label}");
    assert_eq!(l.out_widths, [32, 32, 32, 32, 32, 16, 16, 16], "{label}");
    assert_eq!(l.panics.len(), 1, "{label}");
    assert_eq!(l.panics[0].block, "start", "{label}");
    assert!(l.panics[0].on, "{label}");
    assert!(
        l.panics[0].callee.contains("panic_fmt"),
        "{label}: {:?}",
        l.panics[0].callee
    );
    let w = l.memory.as_ref().expect("gains memory");
    assert_eq!(w.msize(), 3, "{label}");
    assert_eq!(w.memory.words.len(), 3, "{label}");
    assert_eq!(
        w.memory.words.iter().filter(|x| x.stored).count(),
        0,
        "{label}"
    );
    let c = recant_mir::wf::check(&w.module).expect("checked");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{label} park check");

    let cases = [
        (
            GainsQ16 {
                kp: 98_304,
                ki: 32_768,
                kd: 16_384,
            },
            -16_000i16,
            16_000i16,
        ),
        (
            GainsQ16 {
                kp: 0,
                ki: 0,
                kd: 0,
            },
            0,
            0,
        ),
        (
            GainsQ16 {
                kp: i32::MIN,
                ki: i32::MAX,
                kd: -1,
            },
            i16::MIN,
            i16::MAX,
        ),
        (
            GainsQ16 {
                kp: 131_072,
                ki: 65_536,
                kd: 32_768,
            },
            1_000,
            1_000,
        ),
        (
            GainsQ16 {
                kp: -65_536,
                ki: 1,
                kd: -32_768,
            },
            -4_000,
            -500,
        ),
    ];

    for (idx, &(gains, out_min, out_max)) in cases.iter().enumerate() {
        let got = exec_new(&l, gains, out_min, out_max, &format!("{label} case={idx}"));
        let want = [
            0u32,
            0u32,
            gains.kp as u32,
            gains.ki as u32,
            gains.kd as u32,
            u32::from(out_min as u16),
            u32::from(out_max as u16),
            0u32,
        ];
        assert_eq!(got, want, "{label} case={idx}");
    }

    // Closed-loop end-to-end composition: feed lifted `PidQ15::new` output words
    // directly into lifted `PidQ15::step` and verify bit-exact agreement with native.
    let step_sym = pid_new_ir::pid_step(ir);
    let l_step = recant_lift::lift(ir, &step_sym).expect("PidQ15::step lifts");
    let w_step = l_step.memory.as_ref().expect("PidQ15::step memory");
    let c_step = recant_mir::wf::check(&w_step.module).expect("checked");
    let b_step = recant_backend::compile_mem(&c_step, w_step.msize()).expect("compiles");

    let gains = GainsQ16 {
        kp: 98_304,
        ki: 32_768,
        kd: 16_384,
    };
    let mut native = PidQ15::new(gains, -16_000, 16_000);
    let init_words = exec_new(&l, gains, -16_000, 16_000, &format!("{label} closed-loop"));
    let mut mem = pack_from_new(init_words, 12_345);
    for (step_idx, &(sp, meas)) in [(10_000i16, 2_000i16), (10_000, 6_000), (-10_000, 12_000)]
        .iter()
        .enumerate()
    {
        let want_u = native.step(sp, meas);
        let want_integ = native.integrator();
        let mut start = w_step.store(&l_step, &[u32::from(sp as u16), u32::from(meas as u16)]);
        start.extend_from_slice(&mem);
        let got = run(&c_step, Dir::Forward, FUEL, 64, &start).expect("step fwd");
        assert_eq!(
            run(&c_step, Dir::Backward, FUEL, 64, &got),
            Ok(start.clone()),
            "{label} closed-loop step={step_idx} bwd"
        );
        match b_step.run(b_step.load(&start, EmuDir::Forward), 10_000_000) {
            Outcome::Done(m) => assert_eq!(m, got, "{label} closed-loop step={step_idx} emu"),
            o => panic!("{label} closed-loop step={step_idx} emu: {o:?}"),
        }
        let got_u = got[l_step.outputs[0]] as u16 as i16;
        let got_mem = &got[got.len() - 16..];
        let got_integ = ((u64::from(got_mem[2]) << 32) | u64::from(got_mem[0])) as i64;
        assert_eq!(got_u, want_u, "{label} closed-loop step={step_idx} u");
        assert_eq!(
            got_integ, want_integ,
            "{label} closed-loop step={step_idx} integ"
        );
        mem.copy_from_slice(got_mem);
    }
}

#[test]
fn pid_new_lifts_and_matches_native_across_all_builds() {
    check_build("whole dbg0", whole_dbg0());
    check_build("whole dbg2", whole_dbg2());
    check_build("standalone dbg0", standalone(0));
    check_build("standalone dbg2", standalone(2));
}

#[test]
fn pid_new_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let sym = pid_new_ir::pid_new(ir);
    let nms = pid_new_ir::near_misses(ir);
    assert_eq!(nms.len(), 16);
    for nm in &nms {
        let top = recant_lift::lift(&nm.ir, &sym)
            .expect_err(&format!("expected top-level refusal for `{}`", nm.what))
            .to_string();
        if nm.two64_only {
            let two = recant_lift::two64::read(&nm.ir, &sym)
                .expect_err(&format!("expected two64 refusal for `{}`", nm.what))
                .to_string();
            assert!(
                two.contains(nm.lifter),
                "{}: expected {:?} in two64 refusal {:?}",
                nm.what,
                nm.lifter,
                two
            );
        } else {
            assert!(
                top.contains(nm.lifter),
                "{}: expected {:?} in refusal {:?}",
                nm.what,
                nm.lifter,
                top
            );
        }
    }

    let muts = pid_new_ir::mutants(ir);
    assert_eq!(muts.len(), 4);
    for m in &muts {
        let l = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        let gains = GainsQ16 {
            kp: m.witness.0[0],
            ki: m.witness.0[1],
            kd: m.witness.0[2],
        };
        let (out_min, out_max) = (m.witness.1, m.witness.2);
        let got = exec_new(&l, gains, out_min, out_max, m.what);
        let want = [
            0u32,
            0u32,
            gains.kp as u32,
            gains.ki as u32,
            gains.kd as u32,
            u32::from(out_min as u16),
            u32::from(out_max as u16),
            0u32,
        ];
        assert_ne!(got, want, "mutant `{}` must disagree with native", m.what);
    }
}
