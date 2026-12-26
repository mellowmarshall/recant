use recant_baseline::crossover::{BATCH, KERNELS, Kernel, Profile, compare, tsv};
use recant_workloads::fixed::{Q16, Q32};
use std::process::Command;

const PROFILE: Profile = Profile {
    rv32i_cycle: 32,
    hold_cycle: 1,
    rc_over_t_milli: 40,
};

#[test]
fn fixed_cost_tracks_the_actual_multiplier_bits() {
    for seed in [0, 1, 2434, u32::MAX] {
        let q16 = compare(Kernel::LiftQ16, seed, PROFILE).unwrap();
        let q32 = compare(Kernel::LiftQ32, seed, PROFILE).unwrap();
        let selected_32: u64 = Q16::vectors(seed)
            .take(BATCH)
            .map(|(_, _, gain)| u64::from(gain.0.count_ones()))
            .sum();
        let selected_64: u64 = Q32::vectors(seed)
            .take(BATCH)
            .map(|(_, _, gain)| u64::from(gain.0.count_ones()))
            .sum();
        assert_eq!(q16.cycles.rv32i, 229 * BATCH as u64 + 4 * selected_32);
        assert_eq!(q32.cycles.rv32i, 834 * BATCH as u64 + 14 * selected_64);
        assert_eq!(q16.cycles.lal2.get(), 11 * BATCH as u64);
        assert_eq!(q32.cycles.lal2.get(), 50 * BATCH as u64);
        assert_eq!(q16.stages, 14_872 * BATCH as u64);
        assert_eq!(q32.stages, 62_512 * BATCH as u64);
    }
}

#[test]
fn packed_costs_cover_all_lanes_and_scratch_cleanup() {
    for (kernel, scalar, packed, stages) in [
        (Kernel::Haar4x32, 12, 16, 4288),
        (Kernel::Haar8x16, 56, 16, 4288),
        (Kernel::Residual4x32, 32, 24, 5056),
        (Kernel::Residual8x16, 96, 24, 5056),
    ] {
        let row = compare(kernel, 0, PROFILE).unwrap();
        assert_eq!(row.cycles.rv32i, scalar * BATCH as u64);
        assert_eq!(row.cycles.lal2.get(), packed * BATCH as u64);
        assert_eq!(row.stages, stages * BATCH as u64);
        assert_eq!(
            row.cycles.ppm(),
            u128::from(scalar) * 1_000_000 / u128::from(packed)
        );
    }
}

#[test]
fn ramp_sweep_crosses_at_the_last_affordable_setting() {
    for (kernel, _) in KERNELS {
        let at = |rc_over_t_milli| {
            compare(
                kernel,
                2434,
                Profile {
                    rc_over_t_milli,
                    ..PROFILE
                },
            )
            .unwrap()
        };
        let low = at(1);
        let limit = u32::try_from(low.max_rc_over_t_milli.unwrap()).unwrap();
        let mut previous = low;
        for ramp in [10, 40, limit, limit + 1, 1000] {
            let row = at(ramp);
            assert_eq!(row.cycles, low.cycles);
            assert_eq!(row.max_rc_over_t_milli, low.max_rc_over_t_milli);
            let energy = row.energy_milli_cv2;
            assert_eq!(energy.rv32i, low.energy_milli_cv2.rv32i);
            assert!(energy.lal2.get() > previous.energy_milli_cv2.lal2.get());
            assert!(energy.ppm() < previous.energy_milli_cv2.ppm());
            assert_eq!(energy.rv32i >= energy.lal2.get(), ramp <= limit);
            previous = row;
        }
    }
}

#[test]
fn exact_tie_hold_floor_and_invalid_prices() {
    let price = |profile| compare(Kernel::Haar4x32, 7, profile);
    let tie = Profile {
        rv32i_cycle: 46,
        hold_cycle: 1,
        rc_over_t_milli: 125,
    };
    let row = price(tie).unwrap();
    assert_eq!(row.max_rc_over_t_milli, Some(125));
    assert_eq!(row.energy_milli_cv2.rv32i, 552_000 * BATCH as u64);
    assert_eq!(row.energy_milli_cv2.lal2.get(), row.energy_milli_cv2.rv32i);
    assert_eq!(row.energy_milli_cv2.ppm(), 1_000_000);
    let high_hold = price(Profile {
        hold_cycle: 35,
        ..tie
    })
    .unwrap();
    assert_eq!(high_hold.max_rc_over_t_milli, None);
    assert!(high_hold.energy_milli_cv2.ppm() < 1_000_000);
    assert!(
        price(Profile {
            rv32i_cycle: 0,
            ..tie
        })
        .is_err()
    );
    assert!(
        price(Profile {
            rc_over_t_milli: 0,
            ..tie
        })
        .is_err()
    );
    let max = Profile {
        rv32i_cycle: u32::MAX,
        hold_cycle: u32::MAX,
        rc_over_t_milli: u32::MAX,
    };
    let wide = compare(Kernel::LiftQ32, 7, max).unwrap();
    assert_eq!(
        wide.energy_milli_cv2.rv32i,
        wide.cycles.rv32i * u64::from(u32::MAX) * 1000
    );
    assert!(wide.energy_milli_cv2.ppm() > 0);
}

#[test]
fn crossover_command_is_reproducible_without_external_tools() {
    let output = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .arg("crossover")
        .env_clear()
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text, tsv().unwrap());
    assert!(text.starts_with("# Analytical estimates only. No measured cycles or energy."));
    assert!(text.contains("RV32I CMOS / adiabatic 2LAL"));
    let mut lines = text.lines().filter(|line| !line.starts_with('#'));
    assert_eq!(lines.next().unwrap().split('\t').count(), 12);
    for (_, label) in KERNELS {
        for ramp in [10, 40, 100, 200] {
            let row = lines.next().unwrap().split('\t').collect::<Vec<_>>();
            assert_eq!(row.len(), 12);
            assert_eq!(row[0], label);
            let value = |i: usize| row[i].parse::<u64>().unwrap();
            assert_eq!(value(3), ramp);
            assert_eq!(value(6), value(4) * 1_000_000 / value(5));
            assert_eq!(value(8), value(4) * value(1) * 1000);
            assert_eq!(value(9), value(5) * value(2) * 1000 + value(7) * ramp);
            assert_eq!(value(10), value(8) * 1_000_000 / value(9));
            assert_eq!(value(9) <= value(8), ramp <= value(11));
        }
    }
    assert!(lines.next().is_none());
}
