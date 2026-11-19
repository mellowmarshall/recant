//! Real-IR lift, execution, and near-miss tests for `xcorr::fft_len` on RV32IM (#640):
//!
//! - `llvm.usub.sat.i32(a, b)` lowered via `select(ult(a, b), 0, a - b)`.
//! - `llvm.ctlz.i32(x, i1 false)` lowered via branchless 5-stage binary search
//!   (16, 8, 4, 2, 1 + `x == 0 => 32`), zero multiplies.
//! - Real-IR near-misses: 6 single-line edits to real rustc IR refused by name.

#[path = "support/xcorr_ir.rs"]
mod xcorr_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::walk::Role;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::xcorr;
use xcorr_ir::{XCORR_FFT_LEN_PATH, compile_workloads, near_misses};

/// Edge cases covering zero/small lengths, exact powers of two, just above
/// powers of two, and 32-bit `usize` wrap/overflow boundaries.
const EDGE_CASES: &[(u32, u32)] = &[
    (0, 0),
    (1, 0),
    (0, 1),
    (1, 1),
    (1, 2),
    (2, 2),
    (3, 3),
    (16, 16),
    (17, 16),
    (1024, 1024),
    (1025, 1),
    (1 << 31, 1),
    ((1 << 31) + 1, 1),
    (u32::MAX, 1),
    (u32::MAX, 2),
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

/// Exact 32-bit RV32IM result of `xcorr::fft_len(nx, ny)` (`overflow-checks=off`),
/// cross-checked against native `recant_workloads::xcorr::fft_len` on every
/// non-overflowing input.
fn expected_rv32(nx: u32, ny: u32) -> u32 {
    let n = nx.wrapping_add(ny).wrapping_sub(1);
    let want = n.checked_next_power_of_two().unwrap_or(0);
    let sum = u64::from(nx) + u64::from(ny);
    if sum >= 1 && sum - 1 <= (1u64 << 31) {
        assert_eq!(
            want,
            xcorr::fft_len(nx as usize, ny as usize) as u32,
            "native xcorr::fft_len mismatch at ({nx}, {ny})"
        );
    }
    want
}

fn check_xcorr(dbg: u8, cases: &[(u32, u32)]) {
    let l: Lifted = recant_lift::lift(ir_rv32(dbg), XCORR_FFT_LEN_PATH)
        .unwrap_or_else(|e| panic!("xcorr::fft_len (dbg={dbg}): {e}"));
    assert_eq!(l.inputs, [32, 32], "dbg={dbg}");
    assert_eq!(l.out_widths, [32], "dbg={dbg}");
    assert_eq!(
        l.roles.iter().filter(|r| **r == Role::Ctlz).count(),
        4,
        "expected 4 Role::Ctlz binary-search stage ancillas (dbg={dbg})"
    );
    let c = l.checked().expect("checked");
    let b = recant_backend::compile(&c).expect("compiles");

    for &(nx, ny) in cases {
        let want = expected_rv32(nx, ny);
        let start = l.store(&[nx, ny]);
        let mut end = start.clone();
        end[l.outputs[0]] = want;
        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "forward interp dbg={dbg} nx={nx} ny={ny}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "backward interp dbg={dbg} nx={nx} ny={ny}"
        );
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => {
                    assert_eq!(&m, to, "emu {dir:?} dbg={dbg} nx={nx} ny={ny}");
                }
                o => panic!("emu {dir:?} dbg={dbg} nx={nx} ny={ny}: {o:?}"),
            }
        }
    }
}

/// Tier 1 representative: `xcorr::fft_len` lifts cleanly on RV32IM
/// (`debuginfo=0`) and matches `recant_workloads::xcorr::fft_len` forward
/// and backward on both R-MIR and PISA-T across all edge cases.
#[test]
fn xcorr_fft_len_lifts_and_matches_native_forward_and_backward() {
    check_xcorr(0, EDGE_CASES);
}

/// All 6 real-IR near-misses on `xcorr::fft_len` are refused by name.
#[test]
fn xcorr_fft_len_near_misses_are_refused_by_name() {
    let ir = ir_rv32(0);
    let list = near_misses(ir);
    assert!(list.len() >= 5, "expected at least 5 near-misses");
    for nm in list {
        let err = recant_lift::lift(&nm.ir, nm.path)
            .expect_err(&format!("near-miss `{}` must be refused", nm.what));
        let msg = err.to_string();
        assert!(
            msg.contains(nm.lifter),
            "near-miss `{}`: expected `{}` in:\n{msg}",
            nm.what,
            nm.lifter
        );
    }
}

/// Tier 2 full sweep: both `debuginfo=0` and `debuginfo=2` across edge cases
/// and every power-of-two boundary `2^k - 1`, `2^k`, `2^k + 1` (`k = 0..=30`).
#[test]
#[ignore = "tier2"]
fn tier2_xcorr_fft_len_full_sweep() {
    let _budget = recant_meter::budget!();
    let mut cases: Vec<(u32, u32)> = EDGE_CASES.to_vec();
    for k in 0..=30u32 {
        let p = 1u32 << k;
        cases.push((p, 1));
        if p > 0 {
            cases.push((p - 1, 1));
        }
        cases.push((p + 1, 1));
        if p >= 2 {
            cases.push((p / 2, p / 2));
            cases.push((p / 2 + 1, p / 2));
        }
    }
    for dbg in [0u8, 2u8] {
        check_xcorr(dbg, &cases);
    }
}
