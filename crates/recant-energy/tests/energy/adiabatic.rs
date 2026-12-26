use recant_energy::adiabatic::{Calibration, Clock, Crossover, Family};
use recant_energy::{Estimate, Reference, WORD_BITS, default_set, estimate};
use recant_sim::presets::ASAP7;

const FAMILIES: [Family; 2] = [Family::Lal2, Family::S2lal];

#[doc = "Read compiler-inferred main counts for kernels without uncalled data operations."]
fn locked_counts(name: &str) -> [(&'static str, u64); 7] {
    let marker = format!("/{name}.rc main ");
    let mut rows = include_str!("../../../../energy.lock")
        .lines()
        .filter_map(|line| line.split_once(&marker).map(|(_, rest)| rest));
    let row = rows.next().unwrap();
    assert!(rows.next().is_none(), "ambiguous energy.lock key {marker}");
    let fields: Vec<u64> = row.split_whitespace().map(|n| n.parse().unwrap()).collect();
    let [data, erased_bits, _, parks, memory, control, io] = fields[..] else {
        panic!("expected bounded native program");
    };
    assert_eq!(erased_bits % WORD_BITS, 0);
    [
        ("forward", data),
        ("uncompute", 0),
        ("burn", erased_bits / WORD_BITS),
        ("park", parks),
        ("memory", memory),
        ("control", control),
        ("io", io),
    ]
}

fn locked_profile(name: &str) -> Estimate {
    estimate(&default_set(), &locked_counts(name), "forward", None).unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= expected.abs() * 1e-12,
        "{actual} vs {expected}"
    );
}

#[test]
fn slower_ramps_reduce_channel_loss_until_leakage_dominates() {
    let cal = Calibration::asap7();
    let (tau, _) = ASAP7.tau_stage_s().unwrap();
    let cmos = WORD_BITS as f64 * cal.capacitance_f * cal.vdd_v.powi(2);
    let ramps = [1e-10, 2e-10, 4e-10, 8e-10, 1.6e-9, 3.2e-9, 6.4e-9, 12.8e-9];
    for name in ["scoped/popcount", "scoped/signed"] {
        let profile = locked_profile(name);
        for family in FAMILIES {
            let sweep = cal
                .sweep(family, &profile, cmos, Clock::RampSeconds(&ramps))
                .unwrap();
            let min = sweep.minimum_hz.unwrap();
            let rails = if family == Family::Lal2 { 1.0 } else { 2.0 };
            assert_eq!(sweep.points.len(), ramps.len());
            assert_eq!(sweep.burn_j, 0.0);
            for (p, t) in sweep.points.iter().zip(ramps) {
                near(p.hz * t, 0.1);
                near(p.recovery_efficiency, 1.0 - 2.0 * tau / t);
                near(p.switching_j, rails * sweep.cmos_j * 2.0 * tau / t);
                near(p.recovered_j + p.switching_j, rails * sweep.cmos_j);
                near(
                    p.leakage_j,
                    2.0 * rails * profile.n_cmos as f64 * WORD_BITS as f64 * cal.leakage_w / p.hz,
                );
                near(p.ratio, (p.switching_j + p.leakage_j) / sweep.cmos_j);
            }
            let mut sides = (false, false);
            for pair in sweep.points.windows(2) {
                let (fast, slow) = (pair[0], pair[1]);
                assert!(slow.hz < fast.hz);
                assert!(slow.switching_j < fast.switching_j);
                assert!(slow.recovery_efficiency > fast.recovery_efficiency);
                assert!(slow.leakage_j > fast.leakage_j);
                if slow.hz >= min {
                    assert!(slow.total_j < fast.total_j);
                    sides.0 = true;
                }
                if fast.hz <= min {
                    assert!(slow.total_j > fast.total_j);
                    sides.1 = true;
                }
            }
            assert_eq!(sides, (true, true));
            let Crossover::Band { low_hz, high_hz } = sweep.crossover else {
                panic!("expected two crossings");
            };
            let grid = [low_hz / 2.0, low_hz, min, high_hz, high_hz * 2.0];
            let samples = cal
                .sweep(family, &profile, cmos, Clock::Hertz(&grid))
                .unwrap();
            let p = &samples.points;
            assert!(p[0].ratio > 1.0 && p[4].ratio > 1.0);
            near(p[1].ratio, 1.0);
            near(p[3].ratio, 1.0);
            near(p[2].switching_j, p[2].leakage_j);
            assert!(p[2].ratio < 1.0);
        }
    }
}

#[test]
fn the_burn_kernel_pays_one_cmos_word_even_at_zero_leakage() {
    let burned = locked_profile("memory/burn");
    let mut counts = locked_counts("memory/burn");
    let (_, burn) = counts.iter_mut().find(|(k, _)| *k == "burn").unwrap();
    *burn = 0;
    let clean = estimate(&default_set(), &counts, "forward", None).unwrap();
    let cal = Calibration {
        leakage_w: 0.0,
        ..Calibration::asap7()
    };
    let cmos = 20e-12;
    for family in FAMILIES {
        let clock = Clock::Hertz(&[1e8, 1e6, 1.0]);
        let before = cal.sweep(family, &clean, cmos, clock).unwrap();
        let after = cal.sweep(family, &burned, cmos, clock).unwrap();
        assert_eq!(after.minimum_hz, None);
        assert_eq!(after.burn_j, cmos);
        assert_eq!(after.crossover, Crossover::Never);
        let Crossover::Band { low_hz, high_hz } = before.crossover else {
            panic!("expected one positive crossing");
        };
        assert_eq!(low_hz, 0.0);
        let parity = cal
            .sweep(family, &clean, cmos, Clock::Hertz(&[high_hz]))
            .unwrap();
        near(parity.points[0].ratio, 1.0);
        for (p, q) in before.points.iter().zip(&after.points) {
            assert_eq!(p.leakage_j, 0.0);
            assert_eq!(p.switching_j, q.switching_j);
            assert_eq!(p.recovered_j, q.recovered_j);
            assert_eq!(q.total_j, p.total_j + cmos);
            assert!(q.ratio > 1.0);
        }
    }
}

#[test]
fn tangent_and_no_advantage_are_distinct() {
    let profile = estimate(
        &default_set(),
        &locked_counts("memory/burn"),
        "forward",
        Some((2, Reference::Given)),
    )
    .unwrap();
    let cal = Calibration {
        resistance_ohm: 0.1 / 64.0,
        capacitance_f: 1.0,
        vdd_v: 1.0,
        leakage_w: 1.0 / 64.0,
    };
    let sweep = |cmos| {
        cal.sweep(Family::Lal2, &profile, cmos, Clock::Hertz(&[1.0]))
            .unwrap()
    };
    assert_eq!(sweep(1.0).crossover, Crossover::Never);
    assert_eq!(sweep(2.0).crossover, Crossover::Tangent(1.0));
    assert_eq!(sweep(2.0).points[0].ratio, 1.0);
    let Crossover::Band { low_hz, high_hz } = sweep(2.5).crossover else {
        panic!("expected crossings at 0.5 and 2 Hz");
    };
    near(low_hz, 0.5);
    near(high_hz, 2.0);
}

#[test]
fn invalid_clocks_and_nonphysical_inputs_are_refused() {
    let profile = locked_profile("scoped/signed");
    let cal = Calibration::asap7();
    for clock in [
        Clock::Hertz(&[]),
        Clock::Hertz(&[1.0, 1.0]),
        Clock::Hertz(&[2.0, 1.0, 3.0]),
        Clock::RampSeconds(&[0.0]),
        Clock::RampSeconds(&[-1.0]),
        Clock::Hertz(&[f64::NAN]),
        Clock::Hertz(&[f64::INFINITY]),
    ] {
        assert!(cal.sweep(Family::Lal2, &profile, 1.0, clock).is_err());
    }
    let clock = Clock::Hertz(&[1e6]);
    for bad in [
        Calibration {
            resistance_ohm: 0.0,
            ..cal
        },
        Calibration {
            capacitance_f: f64::MAX,
            ..cal
        },
        Calibration { vdd_v: -1.0, ..cal },
        Calibration {
            leakage_w: -1.0,
            ..cal
        },
    ] {
        assert!(bad.sweep(Family::S2lal, &profile, 1.0, clock).is_err());
    }
    assert!(cal.sweep(Family::S2lal, &profile, 0.0, clock).is_err());
}

#[test]
fn default_popcount_ratios_stay_bit_exact_at_every_eta() {
    let actual = locked_profile("scoped/popcount");
    let ratios = |p: &Estimate| {
        p.at.iter()
            .map(|v| [v.ratio.lo, v.ratio.hi, v.data_only.lo, v.data_only.hi])
            .collect::<Vec<_>>()
    };
    let expected = [
        [
            0.6737921405670104,
            0.881337856185567,
            0.033585955,
            0.16999765,
        ],
        [
            0.6557177555670104,
            0.7898713061855671,
            0.015511570000000011,
            0.07853110000000008,
        ],
        [
            0.6519307415670104,
            0.7707068861855669,
            0.011724555999999981,
            0.059366679999999915,
        ],
    ];
    assert_eq!(ratios(&actual), expected);
    for family in FAMILIES {
        Calibration::asap7()
            .sweep(family, &actual, 20e-12, Clock::Hertz(&[1e6, 10e6]))
            .unwrap();
    }
    assert_eq!(actual, locked_profile("scoped/popcount"));
}
