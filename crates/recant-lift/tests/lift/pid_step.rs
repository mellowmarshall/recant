//! Real-IR lift, execution, and near-miss tests for top-level
//! `recant_workloads::pid::PidQ15::step` on RV32IM (#637):
//!
//! - Mixed-width constant-offset `&mut PidQ15` struct fields (`i64`, `i32`, `i16`)
//!   with 16-bit data-memory stride (`msize = 16`, 9 touched / 4 stored words).
//! - Two-word `i64` memory (`load i64` / `store i64`), `zext i16 to i64`,
//!   `shl i64` by 1..=31, non-constant `select i1, i64, i64`, `trunc nuw`,
//!   constant-value `store`, and `!range` on `load`.
//! - Fast Tier 1 smoke check (`debuginfo=0`, multi-step sequence forward &
//!   backward on R-MIR and PISA-T) plus budgeted Tier 2 full multi-scenario
//!   sweep across `debuginfo=0` and `debuginfo=2`.
//! - Eight single-line real-IR near-misses refused by name.

use crate::pid_step_ir;

use pid_step_ir::{compile_workloads, near_misses, step_symbol};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::pid::{GainsQ16, PidQ15};

type Scenario = (GainsQ16, i16, i16, i16, &'static [(i16, i16)]);

const SCENARIOS: &[Scenario] = &[
    // 1. Standard symmetric range: first step (no derivative kick), ramp, overshoot, sign flip.
    (
        GainsQ16 {
            kp: 98_304, // 1.5
            ki: 32_768, // 0.5
            kd: 16_384, // 0.25
        },
        -16_000,
        16_000,
        12_345, // junk payload under None must not kick derivative
        &[
            (10_000, 2_000),
            (10_000, 6_000),
            (10_000, 12_000),
            (-10_000, 12_000),
            (-10_000, -15_000),
        ],
    ),
    // 2. Positive-only servo range [1000, 3000]: integrator clamps to [0, 3000 << 16].
    (
        GainsQ16 {
            kp: 131_072, // 2.0
            ki: 65_536,  // 1.0
            kd: 32_768,  // 0.5
        },
        1_000,
        3_000,
        -999,
        &[(5_000, 0), (5_000, 4_000), (0, 5_000), (0, 5_000)],
    ),
    // 3. Negative-only range [-4000, -500]: integrator clamps to [-4000 << 16, 0].
    (
        GainsQ16 {
            kp: 65_536,
            ki: 65_536,
            kd: 65_536,
        },
        -4_000,
        -500,
        777,
        &[(-6_000, 1_000), (-6_000, -2_000), (3_000, -5_000)],
    ),
    // 4. Extreme 64-bit products & full i16 range saturation.
    (
        GainsQ16 {
            kp: 1_000_000,
            ki: 500_000,
            kd: -250_000,
        },
        i16::MIN,
        i16::MAX,
        i16::MIN,
        &[(i16::MAX, i16::MIN), (i16::MIN, i16::MAX), (0, 0), (1, -1)],
    ),
];

fn ir_rv32(debuginfo: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &IR0,
        _ => &IR2,
    };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debuginfo,
        )
    })
}

/// Pack a fresh `PidQ15` (before first step, `integ = 0`, `prev_meas = None`)
/// into the 16-word RV32IM data-memory image (`stride = 2` bytes):
/// - slots 0, 2: `integ.lo`, `integ.hi` (`i64` at byte 0)
/// - slots 4, 6, 8: `gains.kp`, `gains.ki`, `gains.kd` (`i32` at bytes 8, 12, 16)
/// - slots 10, 11: `out_min`, `out_max` (`i16` at bytes 20, 22)
/// - slots 12, 13: `prev_meas` tag & payload (`Option<i16>` at bytes 24, 26)
fn pack_initial(gains: GainsQ16, out_min: i16, out_max: i16, initial_junk_prev: i16) -> Vec<u32> {
    let mut mem = vec![0u32; 16];
    mem[4] = gains.kp as u32;
    mem[6] = gains.ki as u32;
    mem[8] = gains.kd as u32;
    mem[10] = u32::from(out_min as u16);
    mem[11] = u32::from(out_max as u16);
    mem[12] = 0; // None discriminant
    mem[13] = u32::from(initial_junk_prev as u16); // ignored when tag == 0
    mem
}

fn read_integ(mem: &[u32]) -> i64 {
    ((u64::from(mem[2]) << 32) | u64::from(mem[0])) as i64
}

fn check_scenarios(dbgs: &[u8], scenarios: &[Scenario]) {
    for &dbg in dbgs {
        let ir = ir_rv32(dbg);
        let sym = step_symbol(ir);
        let l: Lifted =
            recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("PidQ15::step (dbg={dbg}): {e}"));
        assert_eq!(
            l.inputs,
            [16, 16, 32, 32, 32, 32, 32, 16, 16, 16, 16],
            "dbg={dbg}"
        );
        assert_eq!(l.out_widths, [16, 32, 32, 16, 16], "dbg={dbg}");
        let w = l.memory.as_ref().expect("PidQ15 struct in data memory");
        assert_eq!(w.msize(), 16, "dbg={dbg}");
        assert_eq!(w.memory.words.len(), 9, "dbg={dbg}");
        assert_eq!(
            w.memory.words.iter().filter(|x| x.stored).count(),
            4,
            "dbg={dbg}"
        );
        let c = recant_mir::wf::check(&w.module).expect("checked");
        let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");

        for (sc_idx, &(gains, out_min, out_max, junk_prev, steps)) in scenarios.iter().enumerate() {
            let mut native = PidQ15::new(gains, out_min, out_max);
            let mut mem = pack_initial(gains, out_min, out_max, junk_prev);

            for (step_idx, &(sp, meas)) in steps.iter().enumerate() {
                let want_u = native.step(sp, meas);
                let want_integ = native.integrator();

                let args = [u32::from(sp as u16), u32::from(meas as u16)];
                let mut start = w.store(&l, &args);
                start.extend_from_slice(&mem);

                let got = run(&c, Dir::Forward, FUEL, 64, &start).unwrap_or_else(|e| {
                    panic!("fwd interp dbg={dbg} sc={sc_idx} step={step_idx}: {e:?}")
                });
                let got_u = got[l.outputs[0]] as u16 as i16;
                let got_mem = &got[got.len() - 16..];
                assert_eq!(
                    got_u, want_u,
                    "output mismatch dbg={dbg} sc={sc_idx} step={step_idx}"
                );
                assert_eq!(
                    read_integ(got_mem),
                    want_integ,
                    "integrator mismatch dbg={dbg} sc={sc_idx} step={step_idx}"
                );
                assert_eq!(
                    got_mem[12], 1,
                    "prev_meas tag must become Some (1) dbg={dbg} sc={sc_idx} step={step_idx}"
                );
                assert_eq!(
                    got_mem[13],
                    u32::from(meas as u16),
                    "prev_meas payload must store measurement dbg={dbg} sc={sc_idx} step={step_idx}"
                );
                for slot in [4usize, 6, 8, 10, 11] {
                    assert_eq!(
                        got_mem[slot], mem[slot],
                        "read-only slot {slot} modified dbg={dbg} sc={sc_idx} step={step_idx}"
                    );
                }

                assert_eq!(
                    run(&c, Dir::Backward, FUEL, 64, &got),
                    Ok(start.clone()),
                    "bwd interp dbg={dbg} sc={sc_idx} step={step_idx}"
                );

                if dbg == 0 || step_idx == 0 {
                    for (from, to, dir) in [
                        (&start, &got, EmuDir::Forward),
                        (&got, &start, EmuDir::Backward),
                    ] {
                        match b.run(b.load(from, dir), 10_000_000) {
                            Outcome::Done(m) => assert_eq!(
                                &m, to,
                                "emu {dir:?} dbg={dbg} sc={sc_idx} step={step_idx}"
                            ),
                            o => panic!("emu {dir:?} dbg={dbg} sc={sc_idx} step={step_idx}: {o:?}"),
                        }
                    }
                }

                mem.copy_from_slice(got_mem);
            }
        }
    }
}

/// Fast Tier 1 smoke test: `pid::PidQ15::step` lifts on RV32IM (`debuginfo=0`)
/// and matches native `PidQ15::step` forward & backward on R-MIR and PISA-T
/// across a multi-step sequence (`None` -> `Some`, derivative action, sign flip).
#[test]
fn pid_step_lifts_and_matches_native_forward_and_backward() {
    check_scenarios(&[0], &SCENARIOS[..1]);
}

/// Tier 2 budgeted full sweep: all 4 multi-step closed-loop scenarios
/// (symmetric, positive servo, negative range, extreme 64-bit saturation) across
/// both `debuginfo=0` and `debuginfo=2`, forward and backward on R-MIR and PISA-T.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic lifter workload sweep"]
fn pid_step_full_sweep() {
    check_scenarios(&[0, 2], SCENARIOS);
}

/// All eight single-line real-IR near-misses of `PidQ15::step` are refused by
/// name by `recant-lift`.
#[test]
fn pid_step_near_misses_are_refused_by_name() {
    let ir = ir_rv32(0);
    let sym = step_symbol(ir);
    let nms = near_misses(ir);
    assert_eq!(nms.len(), 8);
    for nm in nms {
        let err = recant_lift::two64::read(&nm.ir, &sym)
            .expect_err(&format!("expected two64 refusal for `{}`", nm.what))
            .to_string();
        assert!(
            err.contains(nm.lifter),
            "{}: expected {:?} in refusal {:?}",
            nm.what,
            nm.lifter,
            err
        );
        recant_lift::lift(&nm.ir, &sym)
            .expect_err(&format!("expected lift refusal for `{}`", nm.what));
    }
}

/// The lifetime markers of `PidQ15::step`'s panic block are dropped before
/// the gate, and their `declare` and attribute group are still checked
/// (#991): the lifter refuses each line `llvm-as` rejects, by name.
#[test]
fn pid_step_dropped_lifetime_declarations_are_checked() {
    let ir = ir_rv32(0);
    let sym = step_symbol(ir);
    recant_lift::lift(ir, &sym).expect("PidQ15::step as rustc wrote it");
    let nms = pid_step_ir::lifetime_near_misses(ir);
    assert_eq!(nms.len(), 3);
    for (what, text, want) in nms {
        let err = recant_lift::lift(&text, &sym).expect_err(what).to_string();
        assert!(err.contains(want), "{what}: {err}");
    }
}
