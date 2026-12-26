mod reports;

use recant_energy::dvfs::{DvfsArch, DvfsCorner, evaluate_point};
use recant_energy::pvt_yield::*;
use recant_energy::system_envelope::{
    SystemArchKind::{self, *},
    SystemConfig, SystemEnvelope, ThermalCorner,
};

const HZ: f64 = 1e7;

fn tt() -> PvtCorner {
    PvtCorner::new(ProcessCorner::Tt, ThermalCorner::Room)
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-12 * expected.abs(),
        "{actual} != {expected}"
    );
}

fn workload(system: SystemConfig) -> Workload {
    Workload {
        name: "test".into(),
        system,
    }
}

#[test]
fn nominal_ledgers_are_bit_exact_at_all_thermal_anchors() {
    let cfg = SystemConfig {
        batch_cycles: 311,
        batch_steps: 615.0,
        tank_q: 90.0,
        ..SystemConfig::default()
    };
    for thermal in ThermalCorner::ALL {
        let nominal = SystemEnvelope::new(cfg, thermal).unwrap();
        let corner = PvtCorner::new(ProcessCorner::Tt, thermal);
        assert_eq!(corner.provenance_tag(), "[A]");
        for hz in [1e5, HZ, 1e11] {
            let model = PvtModel::new(cfg, hz).unwrap();
            for arch in SystemArchKind::ALL {
                let actual = model.evaluate(arch, corner).unwrap();
                let expected = nominal.evaluate(arch, hz).unwrap();
                assert_eq!(
                    actual.energy_per_op_j.to_bits(),
                    expected.energy_per_op_j.to_bits()
                );
                assert_eq!(
                    actual.edp_per_op_js.to_bits(),
                    expected.edp_per_op_js.to_bits()
                );
                assert_eq!(actual, expected);
                assert_eq!(actual.provenance_tag(), "[I] UNCALIBRATED");
            }
        }
    }
}

#[test]
fn process_tracks_dvfs_endpoints_and_log_leakage_between_them() {
    let cfg = SystemConfig {
        park_duty_cycle: 1.0,
        ..SystemConfig::default()
    };
    let model = PvtModel::new(cfg, HZ).unwrap();
    let mut previous = 0.0;
    for (process, sigma, rc, leak) in [
        (ProcessCorner::Ss, -3.0, 1.3, 0.45_f64),
        (ProcessCorner::Tt, 0.0, 1.0, 1.0),
        (ProcessCorner::Ff, 3.0, 0.8, 2.6),
    ] {
        let corner = PvtCorner::new(process, ThermalCorner::Room);
        assert_eq!(corner.process_sigma, sigma);
        let p = model.evaluate(Monolithic2Lal4Phase, corner).unwrap();
        near(p.freq_hz, HZ / (0.5 + 0.5 * rc));
        let dvfs = DvfsCorner {
            process,
            ..DvfsCorner::stage2_anchor()
        };
        let d = evaluate_point(&dvfs, DvfsArch::Adiabatic2Lal, p.freq_hz).unwrap();
        near(
            p.compute_j,
            (d.ramp_energy_j + d.tank_loss_j) * (1.0 + 0.02 * sigma) + d.leakage_energy_j,
        );
        for fraction in [0.5, 1.0] {
            let point = PvtCorner {
                process_sigma: sigma * fraction,
                ..tt()
            };
            let parked = model.evaluate(BarrelS2Lal8PhaseParked, point).unwrap();
            near(
                parked.retention_j * parked.freq_hz,
                cfg.parked_w_per_bit * cfg.idle_bits as f64 * leak.powf(fraction),
            );
        }
        let hot = model
            .evaluate(
                Monolithic2Lal4Phase,
                PvtCorner {
                    temp_c: 125.0,
                    ..corner
                },
            )
            .unwrap();
        assert!(hot.energy_per_op_j > previous);
        previous = hot.energy_per_op_j;
    }
}

#[test]
fn voltage_scales_switching_leakage_and_elapsed_time() {
    let cfg = SystemConfig {
        park_duty_cycle: 1.0,
        ..SystemConfig::default()
    };
    let model = PvtModel::new(cfg, HZ).unwrap();
    let mut last = (0.0, 0.0);
    for v in [0.63, 0.665, 0.70, 0.735, 0.77] {
        let corner = PvtCorner { vdd_v: v, ..tt() };
        let cmos = model.evaluate(ReferenceRv32Cmos, corner).unwrap();
        let parked = model.evaluate(BarrelS2Lal8PhaseParked, corner).unwrap();
        near(
            cmos.energy_per_op_j,
            cfg.e_cmos_j_per_op * (v / 0.70).powi(2),
        );
        near(
            parked.retention_j * parked.freq_hz,
            cfg.parked_w_per_bit * cfg.idle_bits as f64 * (v / 0.70) * (3.5 * (v - 0.70)).exp(),
        );
        let delay = (v / 0.70) * (0.48 / (v - 0.22)).powf(1.3);
        near(
            cmos.edp_per_op_js / cmos.energy_per_op_j,
            delay / cfg.f_cmos_hz,
        );
        near(
            parked.edp_per_op_js / parked.energy_per_op_j,
            (0.5 + 0.5 * delay) / HZ,
        );
        assert!(parked.energy_per_op_j > last.0 && parked.freq_hz > last.1);
        last = (parked.energy_per_op_j, parked.freq_hz);
    }
}

#[test]
fn thermal_sweep_tank_and_optics_affect_the_expected_components() {
    let cfg = SystemConfig::default();
    let model = PvtModel::new(cfg, HZ).unwrap();
    let mut previous = 0.0;
    for i in 0..=200 {
        let temp_c = 25.0 + f64::from(i) / 2.0;
        let corner = PvtCorner { temp_c, ..tt() };
        let p = model.evaluate(Monolithic2Lal4Phase, corner).unwrap();
        assert!(p.compute_j > previous);
        previous = p.compute_j;
        let dvfs = DvfsCorner {
            temperature_k: 273.15 + temp_c,
            ..DvfsCorner::stage2_anchor()
        };
        if i % 37 == 1 {
            near(
                p.compute_j,
                evaluate_point(&dvfs, DvfsArch::Adiabatic2Lal, HZ)
                    .unwrap()
                    .total_energy_j,
            );
            assert_eq!(corner.provenance_tag(), "[I] UNCALIBRATED");
        }
    }
    let mut last = f64::INFINITY;
    for scale in [0.75, 1.0, 1.25] {
        let q = PvtCorner {
            tank_q_scale: scale,
            ..tt()
        };
        let optics = PvtCorner {
            optical_loss_scale: scale,
            ..tt()
        };
        let mono = model.evaluate(Monolithic2Lal4Phase, q).unwrap();
        assert!(mono.compute_j < last);
        last = mono.compute_j;
        for arch in SystemArchKind::ALL {
            let base = model.evaluate(arch, tt()).unwrap();
            let p = model.evaluate(arch, optics).unwrap();
            if arch == Hybrid2LalPhotonicWdm {
                near(p.optical_compute_j, base.optical_compute_j * scale);
                near(
                    p.link_j,
                    (cfg.eoe_pj_per_bit + scale * cfg.wdm_launch_pj_per_bit / cfg.eta_wpe) * 1e-12,
                );
                assert_eq!(p.compute_j, base.compute_j);
            } else {
                assert_eq!(p, base);
            }
            if arch == ReferenceRv32Cmos {
                assert_eq!(model.evaluate(arch, q).unwrap(), base);
            }
        }
    }
}

#[test]
fn rejects_invalid_bounds_inputs_and_scaled_systems() {
    let cfg = SystemConfig::default();
    let model = PvtModel::new(cfg, HZ).unwrap();
    let check = |p: PvtCorner| {
        assert!(p.validate().is_err());
        assert!(model.evaluate(ReferenceRv32Cmos, p).is_err());
    };
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -4.0, 126.0] {
        check(PvtCorner {
            process_sigma: x,
            ..tt()
        });
        check(PvtCorner { temp_c: x, ..tt() });
        check(PvtCorner { vdd_v: x, ..tt() });
        check(PvtCorner {
            tank_q_scale: x,
            ..tt()
        });
        check(PvtCorner {
            optical_loss_scale: x,
            ..tt()
        });
        assert!(PvtModel::new(SystemConfig { eta_wpe: x, ..cfg }, HZ).is_err());
        assert!(
            analyze_yield(
                workload(cfg),
                YieldConfig {
                    target_margin: x,
                    ..YieldConfig::default()
                }
            )
            .is_err()
        );
    }
    for value in [0.0, 0.74, 1.26] {
        check(PvtCorner {
            tank_q_scale: value,
            ..tt()
        });
        check(PvtCorner {
            optical_loss_scale: value,
            ..tt()
        });
    }
    for value in [0.62, 0.78] {
        check(PvtCorner {
            vdd_v: value,
            ..tt()
        });
    }
    check(PvtCorner {
        temp_c: 24.9,
        ..tt()
    });
    check(PvtCorner {
        process_sigma: 3.1,
        ..tt()
    });
    for hz in [0.0, -1.0, 1.1e13, f64::INFINITY, f64::NAN] {
        assert!(PvtModel::new(cfg, hz).is_err());
    }
    let plan = YieldConfig {
        samples: 1,
        ..YieldConfig::default()
    };
    for samples in [0, 65_537, usize::MAX] {
        assert!(analyze_yield(workload(cfg), YieldConfig { samples, ..plan }).is_err());
    }
    let reversed = PvtSpace {
        lo: PvtCorner {
            temp_c: 90.0,
            ..tt()
        },
        hi: tt(),
    };
    assert!(
        analyze_yield(
            workload(cfg),
            YieldConfig {
                space: reversed,
                ..plan
            }
        )
        .is_err()
    );
    for bad in [
        SystemConfig {
            batch_ops: 0,
            ..cfg
        },
        SystemConfig { tank_q: 1e6, ..cfg },
        SystemConfig {
            e_cmos_j_per_op: 1e300,
            ..cfg
        },
        SystemConfig {
            mzi_launch_j_per_op: f64::MAX,
            ..cfg
        },
    ] {
        assert!(analyze_yield(workload(bad), plan).is_err());
    }
}
