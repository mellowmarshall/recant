//! Real-IR lift, execution, and near-miss tests for `pid::round_sat` and
//! `fft::quarter_cos_q15` on RV32IM (#631):
//!
//! - Part A: panic-path `alloca` & panic-block setup elimination (tested on
//!   both `debuginfo=0` and `debuginfo=2` RV32IM IR).
//! - Part B: `range(iK ...)` on `smin`/`smax` operands, `sext i16 to i64`,
//!   and `icmp slt i64` (`pid::round_sat`).
//! - Part C: guarded-panic `icmp ult` constant-table index bound
//!   (`fft::quarter_cos_q15`).
//! - Real-IR near-misses: 7 single-line edits to real rustc IR refused by name.

use crate::pid_fft_ir;

use pid_fft_ir::{FFT_PATH, PID_PATH, compile_workloads, near_misses};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::{fft, pid};

/// Representative test vectors for `pid::round_sat` covering negative `acc`,
/// clamping bounds, and rounding boundaries.
const PID_CASES: &[(i64, i16, i16)] = &[
    (0, i16::MIN, i16::MAX),
    (32767, i16::MIN, i16::MAX),
    (32768, i16::MIN, i16::MAX),
    (32769, i16::MIN, i16::MAX),
    (-1, i16::MIN, i16::MAX),
    (-32767, i16::MIN, i16::MAX),
    (-32768, i16::MIN, i16::MAX),
    (-32769, i16::MIN, i16::MAX),
    (-100_000, -100, 100),
    (100_000, -100, 100),
    (-500 << 16, -200, -50),
    (-100 << 16, -200, -50),
    (500 << 16, -200, -50),
    (1000 << 16, 500, 1500),
    (2000 << 16, 500, 1500),
    (-2000 << 16, 500, 1500),
    (0, 42, 42),
    (123_456_789, 42, 42),
    (-123_456_789, -42, -42),
    (i64::MAX - 32768, i16::MIN, i16::MAX),
    (i64::MIN, i16::MIN, i16::MAX),
    (((i16::MAX as i64) << 16) + 32768, i16::MIN, i16::MAX),
    (((i16::MIN as i64) << 16) - 32768, i16::MIN, i16::MAX),
];

/// Last valid index of `fft::QUARTER_COS_Q15`, derived from `fft::MAX_LEN`.
const FFT_LAST_IDX: usize = fft::MAX_LEN / 4;

/// Boundary and representative indices for `fft::quarter_cos_q15`.
const FFT_SAMPLE_INDICES: &[usize] = &[
    0,
    1,
    2,
    FFT_LAST_IDX / 8,
    FFT_LAST_IDX / 4,
    FFT_LAST_IDX / 2 - 1,
    FFT_LAST_IDX / 2,
    FFT_LAST_IDX / 2 + 1,
    (FFT_LAST_IDX * 3) / 4,
    FFT_LAST_IDX - 1,
    FFT_LAST_IDX,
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

fn check_pid(dbg: u8) {
    let l: Lifted = recant_lift::lift(ir_rv32(dbg), PID_PATH)
        .unwrap_or_else(|e| panic!("pid::round_sat (dbg={dbg}): {e}"));
    assert_eq!(l.inputs, [32, 32, 16, 16], "dbg={dbg}");
    assert_eq!(l.out_widths, [16], "dbg={dbg}");
    let c = l.checked().expect("checked");
    let b = recant_backend::compile(&c).expect("compiles");

    for &(acc, lo, hi) in PID_CASES {
        let want = u32::from(pid::round_sat(acc, lo, hi) as u16);
        let bits = acc as u64;
        let args = [
            bits as u32,
            (bits >> 32) as u32,
            u32::from(lo as u16),
            u32::from(hi as u16),
        ];
        let start = l.store(&args);
        let mut end = start.clone();
        end[l.outputs[0]] = want;
        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "forward interp dbg={dbg} acc={acc} lo={lo} hi={hi}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "backward interp dbg={dbg} acc={acc} lo={lo} hi={hi}"
        );
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => {
                    assert_eq!(&m, to, "emu {dir:?} dbg={dbg} acc={acc} lo={lo} hi={hi}")
                }
                o => panic!("emu {dir:?} dbg={dbg}: {o:?}"),
            }
        }
    }
}

fn check_fft(dbg: u8, indices: impl IntoIterator<Item = usize>, emu_indices: &[usize]) {
    let l: Lifted = recant_lift::lift(ir_rv32(dbg), FFT_PATH)
        .unwrap_or_else(|e| panic!("fft::quarter_cos_q15 (dbg={dbg}): {e}"));
    assert_eq!(l.inputs, [32], "dbg={dbg}");
    assert_eq!(l.out_widths, [16], "dbg={dbg}");
    let w = l.memory.as_ref().expect("constant table in data memory");
    let tbl = &w.memory.arrays[0];
    assert_eq!(
        (tbl.bytes, tbl.len(), tbl.slot_len(), w.msize()),
        (2050, 1025, Some(2048), 2048),
        "dbg={dbg}: QUARTER_COS_Q15 exact len 1025 padded to 2048 slots"
    );
    assert_eq!(tbl.init.as_ref().map(Vec::len), Some(1025), "dbg={dbg}");
    let mut mem = vec![0u32; w.msize() as usize];
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    let c = recant_mir::wf::check(&w.module).expect("checked");
    for inst in w.module.main.blocks.iter().flat_map(|blk| &blk.body) {
        if let recant_mir::ir::Instr::Mem { addr, .. } = inst {
            assert!(
                recant_backend::flow::mem::proven(addr, w.msize()),
                "dbg={dbg}: address {addr:?} must be proven below msize {}",
                w.msize()
            );
        }
    }
    let b = (!emu_indices.is_empty()).then(|| {
        let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
        assert!(
            b.stubs().is_empty(),
            "dbg={dbg}: padded QUARTER_COS_Q15 must emit no bounds-guard stubs"
        );
        let guarded = b
            .steps
            .iter()
            .flat_map(|s| &s.insts)
            .filter(|i| i.rule.ends_with("-guarded"))
            .count();
        assert_eq!(guarded, 0, "dbg={dbg}: no guarded memory rules");
        b
    });

    for k in indices {
        let want = u32::from(fft::quarter_cos_q15(k) as u16);
        let mut start = w.store(&l, &[k as u32]);
        start.extend_from_slice(&mem);
        let mut end = start.clone();
        end[l.outputs[0]] = want;

        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "forward interp dbg={dbg} k={k}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "backward interp dbg={dbg} k={k}"
        );
        if let Some(b) = &b
            && emu_indices.contains(&k)
        {
            for (from, to, dir) in [
                (&start, &end, EmuDir::Forward),
                (&end, &start, EmuDir::Backward),
            ] {
                match b.run(b.load(from, dir), 10_000_000) {
                    Outcome::Done(m) => assert_eq!(&m, to, "emu {dir:?} dbg={dbg} k={k}"),
                    o => panic!("emu {dir:?} dbg={dbg} k={k}: {o:?}"),
                }
            }
        }
    }
}

/// `pid::round_sat` lifts cleanly on RV32IM (`debuginfo=0`) and matches
/// `recant_workloads::pid::round_sat` forward and backward on both the R-MIR
/// interpreter and the PISA-T emulator (`debuginfo=2` runs in Tier 2).
#[test]
fn pid_round_sat_lifts_and_matches_native_forward_and_backward() {
    check_pid(0);
}

/// Tier 1 boundary sample for `fft::quarter_cos_q15` on RV32IM (`debuginfo=0`):
/// lifts cleanly and matches `recant_workloads::fft::quarter_cos_q15` forward
/// and backward on both the R-MIR interpreter and the PISA-T emulator across
/// `FFT_SAMPLE_INDICES` (the full 1,025-index sweep and `debuginfo=2` run in
/// [`tier2_pid_round_sat_and_fft_quarter_cos_q15_full_sweep`]).
#[test]
fn fft_quarter_cos_q15_lifts_and_matches_native_forward_and_backward() {
    let _budget = recant_meter_budgets::budget!();
    check_fft(0, FFT_SAMPLE_INDICES.iter().copied(), FFT_SAMPLE_INDICES);
}

/// Tier 2 exhaustive sweep: `pid::round_sat` under `debuginfo=2` (all 23 cases
/// on interpreter + emulator) and `fft::quarter_cos_q15` across all
/// `0..=FFT_LAST_IDX` table entries under both `debuginfo=0` and `debuginfo=2`
/// (plus emulator verification on `FFT_SAMPLE_INDICES` under `debuginfo=2`).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic lifter workload sweep"]
fn pid_round_sat_and_fft_quarter_cos_q15_full_sweep() {
    check_pid(2);
    check_fft(0, 0..=FFT_LAST_IDX, &[]);
    check_fft(2, 0..=FFT_LAST_IDX, FFT_SAMPLE_INDICES);
}

/// All seven single-line real-IR near-misses are refused by name by `recant-lift`.
#[test]
fn real_ir_near_misses_are_refused_by_name() {
    let ir = ir_rv32(0);
    let nms = near_misses(ir);
    assert_eq!(nms.len(), 7);
    for nm in nms {
        if nm.path == PID_PATH {
            let err = match recant_lift::two64::read(&nm.ir, nm.path) {
                Err(e) => e.to_string(),
                Ok(_) => panic!("{}: unexpectedly read as two words", nm.what),
            };
            assert!(
                err.contains(nm.lifter),
                "{}: expected {:?} in two64 refusal {:?}",
                nm.what,
                nm.lifter,
                err
            );
            recant_lift::lift(&nm.ir, nm.path)
                .expect_err(&format!("expected lift refusal for `{}`", nm.what));
        } else {
            let err = recant_lift::lift(&nm.ir, nm.path)
                .expect_err(&format!("expected refusal for `{}`", nm.what))
                .to_string();
            assert!(
                err.contains(nm.lifter),
                "{}: expected {:?} in refusal {:?}",
                nm.what,
                nm.lifter,
                err
            );
        }
    }
}
