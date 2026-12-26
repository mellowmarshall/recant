use recant_energy::dvfs::{DvfsArch, DvfsCorner, evaluate_point};
use recant_energy::system_envelope::{
    SystemArchKind::{self, *},
    SystemConfig, SystemEnvelope, ThermalCorner, TrafficLimit,
};

const PICK: f64 = 1e7;

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-11 * expected.abs(),
        "{actual} != {expected}"
    );
}

fn model(cfg: SystemConfig) -> SystemEnvelope {
    SystemEnvelope::new(cfg, ThermalCorner::Room).unwrap()
}

fn energy(cfg: SystemConfig, arch: SystemArchKind) -> f64 {
    model(cfg).evaluate(arch, PICK).unwrap().energy_per_op_j
}

#[test]
fn reproduces_dvfs_over_thermal_q_and_clamped_points() {
    for temp in ThermalCorner::ALL {
        for q in [2.0, 120.0, 300.0] {
            let dvfs = DvfsCorner {
                temperature_k: 273.15 + f64::from(temp.celsius()),
                tank_q: q,
                ..DvfsCorner::stage2_anchor()
            };
            let cfg = SystemConfig {
                tank_q: q,
                ..SystemConfig::default()
            };
            let system = SystemEnvelope::new(cfg, temp).unwrap();
            for f in [1e5, PICK, 1e11] {
                for (arch, family) in [
                    (Monolithic2Lal4Phase, DvfsArch::Adiabatic2Lal),
                    (BarrelS2Lal8PhaseParked, DvfsArch::AdiabaticS2lal),
                ] {
                    let pt = system.evaluate(arch, f).unwrap();
                    near(
                        pt.compute_j,
                        evaluate_point(&dvfs, family, f).unwrap().total_energy_j,
                    );
                    assert_eq!(pt.provenance_tag(), "[I] UNCALIBRATED");
                }
            }
        }
    }
}

#[test]
fn cycles_and_fixed_cmos_clock_drive_edp() {
    let cfg = SystemConfig {
        batch_ops: 7,
        batch_cycles: 31,
        batch_steps: 29.0,
        cmos_cycles_per_op: 9.25,
        flight_stall_fraction: 0.375,
        ..SystemConfig::default()
    };
    let m = model(cfg);
    for arch in SystemArchKind::ALL {
        let pt = m.evaluate(arch, PICK).unwrap();
        let (cycles, hz) = match arch {
            MultiIslandRtwoSerDes => (31.0 / 7.0 * 1.375, PICK),
            ReferenceRv32Cmos => (9.25, cfg.f_cmos_hz),
            _ => (31.0 / 7.0, PICK),
        };
        near(pt.cycles_per_op, cycles);
        near(pt.freq_hz, hz);
        near(pt.edp_per_op_js, pt.energy_per_op_j * (cycles / hz));
        let sol = m.solve(arch, 1e4, 1e12).unwrap();
        let f = if arch == ReferenceRv32Cmos { hz } else { 1e12 };
        assert_eq!(sol.min_edp, m.evaluate(arch, f).unwrap());
    }
}

#[test]
fn both_windows_survive_clamp_and_a_wide_sweep() {
    let arch = Monolithic2Lal4Phase;
    let mut cfg = SystemConfig::default();
    cfg.e_cmos_j_per_op = model(cfg).evaluate(arch, 8e10).unwrap().energy_per_op_j;
    let m = model(cfg);
    let result = m.solve(arch, 1.0, 1e13).unwrap();
    assert_eq!(result.windows.len(), 2);
    let (first, second) = (result.windows[0], result.windows[1]);
    let optimum = result.min_energy.freq_hz;
    assert!(first.f_min_hz < optimum && optimum < first.f_max_hz);
    assert!(first.f_max_hz < second.f_min_hz);
    assert!((second.f_min_hz / 8e10 - 1.0).abs() < 1e-6);
    assert_eq!(second.f_max_hz, 1e13);
    for f in [first.f_min_hz, first.f_max_hz, second.f_min_hz] {
        near(
            m.evaluate(arch, f).unwrap().energy_per_op_j,
            cfg.e_cmos_j_per_op,
        );
    }
    for f in [
        first.f_min_hz * 0.99,
        first.f_max_hz * 1.01,
        second.f_min_hz * 0.99,
    ] {
        assert!(m.evaluate(arch, f).unwrap().energy_per_op_j > cfg.e_cmos_j_per_op);
    }
    for f in [optimum * 0.999, optimum * 1.001, 1e13] {
        assert!(m.evaluate(arch, f).unwrap().energy_per_op_j > result.min_energy.energy_per_op_j);
    }
    let tail = m.solve(arch, 5e10, 1e13).unwrap();
    assert_eq!(tail.min_energy.freq_hz, 1e13);
    assert_eq!(tail.windows, [second]);
}

#[test]
fn narrow_valley_and_empty_full_or_flat_intervals() {
    let arch = Monolithic2Lal4Phase;
    let mut c = SystemConfig::default();
    let optimum = model(c).solve(arch, 1.0, 1e13).unwrap().min_energy;
    c.e_cmos_j_per_op = optimum.energy_per_op_j * (1.0 + 1e-9);
    let solution = model(c).solve(arch, 1.0, 1e13).unwrap();
    assert_eq!(solution.windows.len(), 1);
    let w = solution.windows[0];
    assert!(w.f_min_hz < optimum.freq_hz && optimum.freq_hz < w.f_max_hz);
    assert!(w.f_max_hz / w.f_min_hz < 1.01);
    c.e_cmos_j_per_op = optimum.energy_per_op_j * 0.99;
    assert!(model(c).solve(arch, 1.0, 1e13).unwrap().windows.is_empty());
    c.alpha = 1.0;
    let flat = model(c).solve(Hybrid2LalPhotonicWdm, 1.0, 1e13).unwrap();
    assert_eq!(flat.min_energy.freq_hz, 1.0);
    assert_eq!(flat.windows.len(), 1);
    assert_eq!(flat.windows[0].f_min_hz, 1.0);
    assert_eq!(flat.windows[0].f_max_hz, 1e13);
    c.tank_q = 2.0;
    assert_eq!(
        model(c).solve(arch, 1.0, 1e13).unwrap().min_energy.freq_hz,
        1e13
    );
}

#[test]
fn traffic_thresholds_include_taps_stalls_and_links() {
    let mut c = SystemConfig {
        islands: 3,
        link_bits_per_op: 4.0,
        ..SystemConfig::default()
    };
    let m = model(c);
    let p = m.evaluate(MultiIslandRtwoSerDes, PICK).unwrap();
    near(p.rtwo_j, 24.0 * p.cycles_per_op * c.rtwo_tap_j_per_cycle);
    near(p.link_j, 4.0 * 0.5e-12);
    near(p.energy_per_op_j, p.compute_j + p.rtwo_j + p.link_j);
    let t = m.thresholds(PICK).unwrap();
    for (arch, budget) in [
        (MultiIslandRtwoSerDes, t.serdes_max_link_bits_per_op),
        (Hybrid2LalPhotonicWdm, t.wdm_max_link_bits_per_op),
    ] {
        let TrafficLimit::At(bits) = budget else {
            panic!("expected finite budget")
        };
        c.link_bits_per_op = bits;
        near(energy(c, arch), c.e_cmos_j_per_op);
        c.link_bits_per_op = bits * 1.001;
        assert!(energy(c, arch) > c.e_cmos_j_per_op);
        c.link_bits_per_op = bits * 0.999;
        assert!(energy(c, arch) < c.e_cmos_j_per_op);
    }
    c.serdes_pj_per_bit = 0.0;
    assert_eq!(
        model(c)
            .thresholds(PICK)
            .unwrap()
            .serdes_max_link_bits_per_op,
        TrafficLimit::Unbounded
    );
    c.e_cmos_j_per_op = 1e-18;
    assert_eq!(
        model(c)
            .thresholds(PICK)
            .unwrap()
            .serdes_max_link_bits_per_op,
        TrafficLimit::Never
    );
}

#[test]
fn laser_efficiency_crosses_both_comparators() {
    let mut c = SystemConfig::default();
    let arch = Hybrid2LalPhotonicWdm;
    let mono = energy(c, Monolithic2Lal4Phase);
    let pt = model(c).evaluate(arch, PICK).unwrap();
    near(pt.optical_compute_j, 0.5 * 50e-15 / 0.25);
    near(pt.link_j, (0.08 + 0.01 / 0.25) * 1e-12);
    for target in [mono * 0.9, mono * 1.5] {
        c.e_cmos_j_per_op = target;
        let t = model(c).thresholds(PICK).unwrap();
        for (eta, reference) in [
            (t.min_wpe_vs_monolithic.unwrap(), mono),
            (t.min_wpe_vs_cmos.unwrap(), target),
            (t.min_wpe.unwrap(), mono.min(target)),
        ] {
            c.eta_wpe = eta;
            near(energy(c, arch), reference);
            c.eta_wpe = eta * 1.001;
            assert!(energy(c, arch) < reference);
            c.eta_wpe = eta * 0.999;
            assert!(energy(c, arch) > reference);
        }
    }
    c.alpha = 0.0;
    c.link_bits_per_op = 0.0;
    near(energy(c, arch), mono);
    assert_eq!(model(c).thresholds(PICK).unwrap().min_wpe, None);
}

#[test]
fn duty_threshold_amortizes_one_stop_and_wake_in_each_corner() {
    let mut prev = 0.0;
    for corner in ThermalCorner::ALL {
        let mut c = SystemConfig {
            park_duty_cycle: 0.0,
            ..SystemConfig::default()
        };
        let point = |cfg| {
            SystemEnvelope::new(cfg, corner)
                .unwrap()
                .evaluate(BarrelS2Lal8PhaseParked, PICK)
                .unwrap()
        };
        let unparked = point(c);
        assert_eq!(unparked.wake_park_j, 0.0);
        let m = SystemEnvelope::new(c, corner).unwrap();
        let duty = m.thresholds(PICK).unwrap().min_park_duty.unwrap();
        assert!(duty > prev && duty < 1.0);
        prev = duty;
        c.park_duty_cycle = duty;
        near(point(c).energy_per_op_j, unparked.energy_per_op_j);
        c.park_duty_cycle = duty * 0.99;
        assert!(point(c).energy_per_op_j > unparked.energy_per_op_j);
        c.park_duty_cycle = 1.0;
        let stopped = point(c);
        assert!(stopped.energy_per_op_j < unparked.energy_per_op_j);
        near(stopped.wake_park_j, 992.0 * c.wake_park_j_per_bit / 1024.0);
        near(
            stopped.retention_j,
            992.0 * c.parked_w_per_bit * 30_f64.powf((corner.celsius() - 25) as f64 / 100.0) / PICK,
        );
        assert_eq!(m.thresholds(1e5).unwrap().min_park_duty, None);
    }
}

#[test]
fn invalid_domains_and_derived_overflow_fail_closed() {
    let base = SystemConfig::default();
    for bad in [-0.1, 1.01, f64::NAN, f64::INFINITY] {
        for cfg in [
            SystemConfig {
                park_duty_cycle: bad,
                ..base
            },
            SystemConfig { alpha: bad, ..base },
            SystemConfig {
                eta_wpe: bad,
                ..base
            },
        ] {
            assert!(SystemEnvelope::new(cfg, ThermalCorner::Room).is_err());
        }
    }
    for cfg in [
        SystemConfig {
            batch_ops: 0,
            ..base
        },
        SystemConfig {
            batch_cycles: 0,
            ..base
        },
        SystemConfig {
            batch_steps: 0.0,
            ..base
        },
        SystemConfig {
            eta_wpe: 0.0,
            ..base
        },
        SystemConfig { islands: 1, ..base },
        SystemConfig {
            tank_q: 0.0,
            ..base
        },
        SystemConfig {
            e_cmos_j_per_op: -1.0,
            ..base
        },
        SystemConfig {
            f_cmos_hz: 0.0,
            ..base
        },
        SystemConfig {
            cmos_cycles_per_op: f64::NAN,
            ..base
        },
        SystemConfig {
            link_bits_per_op: -1.0,
            ..base
        },
        SystemConfig {
            flight_stall_fraction: -1.0,
            ..base
        },
        SystemConfig {
            eoe_pj_per_bit: f64::INFINITY,
            ..base
        },
        SystemConfig {
            wake_park_j_per_bit: f64::NAN,
            ..base
        },
    ] {
        assert!(cfg.validate().is_err());
    }
    let m = model(base);
    for f in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e14] {
        assert!(m.evaluate(ReferenceRv32Cmos, f).is_err());
        assert!(m.thresholds(f).is_err());
    }
    assert!(m.solve(Monolithic2Lal4Phase, PICK, PICK).is_err());
    let huge = model(SystemConfig {
        rtwo_tap_j_per_cycle: f64::MAX,
        ..base
    });
    assert!(huge.evaluate(MultiIslandRtwoSerDes, PICK).is_err());
}
