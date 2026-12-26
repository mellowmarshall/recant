//! End-to-end checks of the paired [I] UNCALIBRATED fabrication sweep.

use std::f64::consts::{FRAC_PI_2, PI};

use recant_sim::optical_budget::{ModulatorTech, OpticalBudgetConfig, evaluate_optical_budget};
use recant_sim::optical_yield::{MAX_SAMPLES, YieldConfig, YieldPoint, sweep_optical_yield};
use recant_sim::photonic::MziGate;
use recant_sim::photonic_mesh::{MAX_PHOTONIC_STAGES, MeshStage, PhotonicMesh};

fn ideal() -> YieldConfig {
    YieldConfig {
        seed: 0,
        samples: 128,
        sigma_phase_rad: 0.0,
        sigma_kappa: 0.0,
        phase_dac_bits: 12,
        delta_temp_k: 0.0,
        trim_w_per_pi: 0.015,
        tech: ModulatorTech::ThermoOpticSi,
        f_sym_hz: 25.0e9,
    }
}

fn mesh() -> PhotonicMesh {
    PhotonicMesh::clements_dual_rail(4, 8, FRAC_PI_2, PI, false).unwrap()
}

fn point(cfg: YieldConfig) -> YieldPoint {
    sweep_optical_yield(&mesh(), &[cfg]).unwrap()[0]
}

#[test]
fn ideal_grid_has_unit_yield_and_budget_parity() {
    for samples in [1, MAX_SAMPLES] {
        let cfg = YieldConfig { samples, ..ideal() };
        let result = point(cfg);
        assert!(result.provenance.contains("[I] UNCALIBRATED"));
        assert_eq!(result.untrimmed, result.trimmed);
        let f = result.untrimmed.fidelity;
        assert_eq!(
            [
                f.min, f.p10, f.p50, f.p90, f.max, f.mean, f.yield_99, f.yield_95, f.yield_90
            ],
            [1.0; 9]
        );
        let budget = evaluate_optical_budget(&OpticalBudgetConfig::clements_unitary(
            cfg.tech,
            8,
            cfg.f_sym_hz,
        ))
        .unwrap();
        assert_eq!(result.mzi_count, 28);
        assert_eq!(result.loss_db, budget.total_loss_db);
        assert_eq!(result.latency_s, budget.latency_s);
        assert_eq!(result.untrimmed.total_power_w, budget.p_total_w);
        assert_eq!(result.untrimmed.energy_per_op_j, budget.e_op_j);
    }
}

#[test]
fn independent_coupler_draws_lower_yield_and_replay() {
    let low = YieldConfig {
        sigma_kappa: 0.005,
        ..ideal()
    };
    let high = YieldConfig {
        sigma_kappa: 0.08,
        ..low
    };
    let sweep = sweep_optical_yield(&mesh(), &[low, high, low]).unwrap();
    assert_eq!(sweep[0], sweep[2]);
    assert_eq!(sweep[1], point(high));
    assert_eq!(sweep[1].untrimmed, sweep[1].trimmed);
    let a = sweep[0].untrimmed.fidelity;
    let b = sweep[1].untrimmed.fidelity;
    assert!(a.p50 > b.p50 && a.yield_99 > b.yield_99 && a.yield_95 > b.yield_95);
    assert!(b.min < b.p10 && b.p10 < b.p50 && b.p50 < b.p90 && b.p90 < b.max);
    assert!(b.min < b.mean && b.mean < b.max);
    assert_ne!(
        b,
        point(YieldConfig {
            seed: u64::MAX,
            ..high
        })
        .untrimmed
        .fidelity
    );
}

/// For a bar, the diagonal overlap is the dot product of the two
/// couplers' real amplitude pairs. Use the third and fourth seed-zero
/// SplitMix64 draws after the two shifters, even for zero phase variance.
#[test]
fn one_bar_matches_closed_form_coupler_and_trim_costs() {
    let mesh = PhotonicMesh::clements_dual_rail(1, 1, PI, PI, false).unwrap();
    let split = YieldConfig {
        samples: 1,
        sigma_kappa: 0.08,
        ..ideal()
    };
    let phase = YieldConfig {
        samples: 1,
        sigma_phase_rad: 0.25,
        phase_dac_bits: 6,
        ..ideal()
    };
    let points = sweep_optical_yield(&mesh, &[split, phase]).unwrap();
    let (a, b) = (0.36876147706393786_f64, 0.6304946416849551_f64);
    let expected = ((a * b).sqrt() + ((1.0 - a) * (1.0 - b)).sqrt()).powi(2);
    assert!((points[0].untrimmed.fidelity.mean - expected).abs() < 1e-14);
    let steps = 3.0 + 1.0;
    let power = steps * 2.0 / 64.0 * phase.trim_w_per_pi;
    assert!((points[1].trimmed.trim_power_w - power).abs() < 1e-16);
}

#[test]
fn trim_recovers_phase_at_quantized_command_cost() {
    let cfg = YieldConfig {
        sigma_phase_rad: 0.15,
        ..ideal()
    };
    let result = point(cfg);
    let a = result.untrimmed;
    let b = result.trimmed;
    assert!(a.fidelity.p50 < b.fidelity.p50 && a.fidelity.yield_99 < b.fidelity.yield_99);
    assert_eq!(b.fidelity.yield_99, 1.0);
    assert_eq!(a.trim_power_w, 0.0);
    assert!(b.trim_power_w > 0.0 && b.total_power_w > a.total_power_w);
    assert_eq!(b.total_power_w, a.total_power_w + b.trim_power_w);
    assert_eq!(b.energy_per_op_j, b.total_power_w / (28.0 * cfg.f_sym_hz));
    assert_eq!(b.energy_per_vector_j, b.total_power_w / cfg.f_sym_hz);
    let twice = point(YieldConfig {
        trim_w_per_pi: 2.0 * cfg.trim_w_per_pi,
        ..cfg
    });
    assert_eq!(twice.trimmed.fidelity, b.fidelity);
    assert_eq!(twice.trimmed.trim_power_w, 2.0 * b.trim_power_w);
}

#[test]
fn dac_rounding_and_drift_survive_trimming() {
    let fine = YieldConfig {
        sigma_phase_rad: 0.1,
        ..ideal()
    };
    let coarse = YieldConfig {
        phase_dac_bits: 6,
        ..fine
    };
    let warm = YieldConfig {
        delta_temp_k: 3.0,
        ..fine
    };
    let mesh = PhotonicMesh::clements_dual_rail(4, 24, 1.13, 0.34, false).unwrap();
    let points = sweep_optical_yield(&mesh, &[fine, coarse, warm]).unwrap();
    let good = points[0].trimmed.fidelity;
    for bad in &points[1..] {
        assert!(bad.trimmed.fidelity.p50 < good.p50);
        assert!(bad.trimmed.fidelity.yield_99 < good.yield_99);
    }
    assert_eq!(
        points[0].trimmed.trim_power_w,
        points[2].trimmed.trim_power_w
    );
    let base = ideal();
    let grid = sweep_optical_yield(
        &mesh,
        &[
            base,
            YieldConfig {
                phase_dac_bits: 6,
                ..base
            },
        ],
    )
    .unwrap();
    assert!(grid[1].untrimmed.fidelity.p50 < grid[0].untrimmed.fidelity.p50);
    assert!(grid[1].untrimmed.fidelity.yield_99 < grid[0].untrimmed.fidelity.yield_99);
}

#[test]
fn rejects_extremes_before_sampling() {
    let base = ideal();
    let reject = |cfg| assert!(sweep_optical_yield(&mesh(), &[base, cfg]).is_err());
    for x in [
        f64::NAN,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::MAX,
        -f64::MAX,
    ] {
        reject(YieldConfig {
            sigma_phase_rad: x,
            ..base
        });
        reject(YieldConfig {
            sigma_kappa: x,
            ..base
        });
        reject(YieldConfig {
            delta_temp_k: x,
            ..base
        });
        reject(YieldConfig {
            trim_w_per_pi: x,
            ..base
        });
        reject(YieldConfig {
            f_sym_hz: x,
            ..base
        });
    }
    for x in [-0.001, 1.01] {
        reject(YieldConfig {
            sigma_phase_rad: x,
            ..base
        });
        reject(YieldConfig {
            sigma_kappa: x,
            ..base
        });
    }
    reject(YieldConfig {
        sigma_kappa: 0.26,
        ..base
    });
    reject(YieldConfig {
        delta_temp_k: -101.0,
        ..base
    });
    reject(YieldConfig {
        f_sym_hz: 0.0,
        ..base
    });
    reject(YieldConfig {
        trim_w_per_pi: 0.0,
        ..base
    });
    for phase_dac_bits in [0, 5, 13, 255] {
        reject(YieldConfig {
            phase_dac_bits,
            ..base
        });
    }
    for samples in [0, 4097, usize::MAX] {
        reject(YieldConfig { samples, ..base });
    }
    assert!(sweep_optical_yield(&mesh(), &[]).is_err());
    let large = PhotonicMesh::clements_dual_rail(32, 64, PI, PI, false).unwrap();
    assert!(sweep_optical_yield(&large, &[base; 5]).is_err());
}

#[test]
fn rejects_mismatched_geometry_and_biased_or_extreme_gates() {
    let reject = |m| assert!(sweep_optical_yield(&m, &[ideal()]).is_err());
    let build = |n, depth, theta, crossings| {
        PhotonicMesh::clements_dual_rail(n, depth, theta, 0.0, crossings).unwrap()
    };
    for n in [0, usize::MAX] {
        assert!(PhotonicMesh::clements_dual_rail(n, 1, PI, PI, false).is_err());
    }
    reject(build(1, 0, PI, false));
    reject(build(33, 1, PI, false));
    reject(build(2, 2, PI, true));
    reject(build(1, 1, f64::MAX, false));
    reject(PhotonicMesh::cascaded_dual_rail_bar(2, 3).unwrap());
    assert!(PhotonicMesh::clements_dual_rail(2, MAX_PHOTONIC_STAGES + 1, PI, PI, false).is_err());
    let gate = MziGate::bar(0, 1).with_local_offsets(0.1, 0.0, 0.0);
    reject(PhotonicMesh::new(2, vec![MeshStage::new(vec![gate], vec![])]).unwrap());
}
