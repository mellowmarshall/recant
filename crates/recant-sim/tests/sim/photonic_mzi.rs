#![doc = "Integration tests verifying photonic MZI unitarity, adjoint identity, SNR/margin monotonicity, and fail-closed validation."]

use std::f64::consts::PI;

use recant_sim::photonic::{
    Complex, MziGate, MziMatrix2x2, MziNoiseModel, PhotonicError, bar_state_extinction_ratio_db,
    cross_state_extinction_ratio_db, loss_db_to_amplitude_gain, quantize_phase_rad,
    splitting_imbalance_for_extinction_ratio_db, thermal_phase_drift_rad,
};
use recant_sim::photonic_mesh::{MAX_PHOTONIC_MODES, MeshStage, PhotonicMesh, dual_rail_input};

fn assert_abs_close(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "actual {actual} expected {expected} (abs err {} > {tol})",
        (actual - expected).abs()
    );
}

#[test]
fn ideal_lossless_mzi_unitarity_power_conservation_and_round_trip() {
    for &theta in &[0.0, 0.37, 0.5 * PI, 1.91, PI, 4.2] {
        for &phi in &[0.0, 0.61, PI, -1.3] {
            for &(eta1, eta2) in &[(0.5, 0.5), (0.43, 0.57), (0.55, 0.55), (0.38, 0.61)] {
                let noise = MziNoiseModel {
                    delta_theta_rad: 0.04,
                    delta_phi_rad: -0.03,
                    d_phi_d_t_rad_per_k: 0.075,
                    delta_temp_k: 2.5,
                    coupler_in_split: eta1,
                    coupler_out_split: eta2,
                    ..MziNoiseModel::ideal()
                };
                let mat = MziMatrix2x2::from_gate(&MziGate::new(0, 1, theta, phi), &noise)
                    .expect("lossless MZI matrix");
                assert!(
                    mat.unitarity_frobenius_error() < 1.0e-14,
                    "unitarity err {}",
                    mat.unitarity_frobenius_error()
                );
            }
        }
    }

    let mesh = PhotonicMesh::clements_dual_rail(4, 6, 0.73, 1.19, true)
        .expect("4-bit 6-stage Clements mesh with crossings");
    let ideal = MziNoiseModel::ideal();
    assert!(mesh.unitarity_error(&ideal).expect("unitarity") < 1.0e-13);

    let u = mesh.transfer_matrix(&ideal).expect("8x8 transfer matrix");
    let n = mesh.num_modes();
    let mut uu_dag_err = 0.0;
    for i in 0..n {
        for j in 0..n {
            let dot = (0..n).fold(Complex::zero(), |acc, k| acc + u[i][k] * u[j][k].conj());
            let target = if i == j {
                Complex::one()
            } else {
                Complex::zero()
            };
            uu_dag_err += (dot - target).norm_sq();
        }
    }
    assert!(uu_dag_err.sqrt() < 1.0e-13, "U*U^dagger err {uu_dag_err}");

    let superpos: Vec<Complex> = (0..n)
        .map(|k| Complex::from_polar(1.0 / (n as f64).sqrt(), 0.41 * k as f64))
        .collect();
    let fwd = mesh
        .propagate_forward(&superpos, &ideal)
        .expect("forward pass");
    assert_abs_close(fwd.input_power, 1.0, 1.0e-14);
    assert_abs_close(fwd.output_power, 1.0, 1.0e-14);
    assert_eq!(fwd.total_loss_db, 0.0);

    let bwd = mesh
        .propagate_backward(&fwd.output_amplitudes, &ideal)
        .expect("backward pass");
    assert_abs_close(bwd.output_power, 1.0, 1.0e-14);
    for (got, want) in bwd.output_amplitudes.iter().zip(&superpos) {
        assert!((*got - *want).norm() < 1.0e-13, "got {got:?} want {want:?}");
    }
    assert!(
        mesh.round_trip_identity_error(&superpos, &ideal)
            .expect("round trip")
            < 1.0e-13
    );

    let bwd_on_superpos = mesh
        .propagate_backward(&superpos, &ideal)
        .expect("direct U^dagger");
    for (i, &got) in bwd_on_superpos.output_amplitudes.iter().enumerate() {
        let want = (0..n).fold(Complex::zero(), |acc, r| acc + u[r][i].conj() * superpos[r]);
        assert!((got - want).norm() < 1.0e-13);
    }
}

#[test]
fn exact_analytical_mzi_states_coupler_extinction_and_dac_quantization() {
    let ideal = MziNoiseModel::ideal();
    let bar = MziMatrix2x2::from_gate(&MziGate::bar(0, 1), &ideal).expect("bar");
    assert!((bar.entries[0][0] - Complex::one()).norm() < 1.0e-15);
    assert!(bar.entries[0][1].norm() < 1.0e-15);
    assert!(bar.entries[1][0].norm() < 1.0e-15);
    assert!((bar.entries[1][1] - Complex::one()).norm() < 1.0e-15);

    let cross = MziMatrix2x2::from_gate(&MziGate::cross(0, 1), &ideal).expect("cross");
    let (u, l) = cross.apply_forward(Complex::one(), Complex::zero());
    assert_abs_close(u.norm_sq(), 0.0, 1.0e-15);
    assert_abs_close(l.norm_sq(), 1.0, 1.0e-15);

    let splitter_mesh = PhotonicMesh::new(
        2,
        vec![
            MeshStage::new(vec![MziGate::splitter(0, 1)], vec![]),
            MeshStage::new(vec![MziGate::splitter(0, 1)], vec![]),
        ],
    )
    .expect("two-stage interferometer");
    for &d_phi in &[0.0, 0.1, 0.35, 0.7, 1.2] {
        let noise = MziNoiseModel {
            delta_phi_rad: d_phi,
            ..ideal
        };
        let out = splitter_mesh
            .propagate_forward(&[Complex::one(), Complex::zero()], &noise)
            .expect("interferometer");
        assert_abs_close(out.output_powers[0], (0.5 * d_phi).cos().powi(2), 1.0e-14);
        assert_abs_close(out.output_powers[1], (0.5 * d_phi).sin().powi(2), 1.0e-14);
    }

    let single_cross = PhotonicMesh::cascaded_dual_rail_cross(1, 1, false).expect("1-stage cross");
    for &target_er_db in &[10.0, 20.0, 30.0, 40.0] {
        let noise = ideal
            .with_extinction_ratio_db(target_er_db)
            .expect("target ER");
        let rep = single_cross
            .evaluate_dual_rail(&[false], &[true], &noise)
            .expect("cross ER");
        assert_abs_close(rep.worst_extinction_ratio_db, target_er_db, 1.0e-11);
        let analytic_er =
            cross_state_extinction_ratio_db(noise.coupler_in_split, noise.coupler_out_split)
                .expect("analytic cross ER");
        assert_abs_close(analytic_er, target_er_db, 1.0e-11);
    }

    let single_bar = PhotonicMesh::cascaded_dual_rail_bar(1, 1).expect("1-stage bar");
    let delta = splitting_imbalance_for_extinction_ratio_db(25.0).expect("25 dB offset");
    let asym_noise = MziNoiseModel {
        coupler_in_split: 0.5 + delta,
        coupler_out_split: 0.5 - delta,
        ..ideal
    };
    let bar_rep = single_bar
        .evaluate_dual_rail(&[false], &[false], &asym_noise)
        .expect("asym bar ER");
    let analytic_bar_er = bar_state_extinction_ratio_db(0.5 + delta, 0.5 - delta).expect("bar ER");
    assert_abs_close(bar_rep.worst_extinction_ratio_db, 25.0, 1.0e-11);
    assert_abs_close(analytic_bar_er, 25.0, 1.0e-11);

    let non_dyadic = 1.234_567_89;
    let mut prev_bound = f64::INFINITY;
    for bits in [4_u8, 6, 8, 10, 12] {
        let q = quantize_phase_rad(non_dyadic, Some(bits)).expect("quantize");
        let half_lsb = PI / ((1_u64 << bits) as f64);
        assert!((q - non_dyadic).abs() <= half_lsb + 1.0e-15);
        assert!(half_lsb < prev_bound);
        prev_bound = half_lsb;
    }
}

#[test]
fn strict_monotonic_degradation_under_phase_noise_thermal_drift_loss_and_crossings() {
    let depth = 4;
    let mesh = PhotonicMesh::cascaded_dual_rail_bar(2, depth).expect("2-bit depth-4 bar chain");
    let bits = [false, true];
    let base = MziNoiseModel {
        d_phi_d_t_rad_per_k: 0.075,
        detector_noise_floor: 1.0e-5,
        ..MziNoiseModel::ideal()
    };

    let ideal_rep = mesh
        .evaluate_dual_rail(&bits, &bits, &MziNoiseModel::ideal())
        .expect("ideal bar chain");
    assert!(ideal_rep.all_bits_correct);
    assert!(ideal_rep.worst_extinction_ratio_db > 250.0);
    assert!(ideal_rep.worst_snr_db > 250.0);
    assert!(ideal_rep.per_bit.iter().all(|b| b.dark_power < 1.0e-28));
    assert_abs_close(ideal_rep.worst_bit_error_margin, 1.0, 1.0e-14);
    assert_abs_close(ideal_rep.state_fidelity, 1.0, 1.0e-14);

    let phase_deltas = [0.0, 0.02, 0.05, 0.10, 0.18, 0.28];
    let phase_sweep = mesh
        .sweep_phase_error(&bits, &bits, &base, &phase_deltas)
        .expect("phase sweep");
    for w in phase_sweep.windows(2) {
        assert!(w[1].worst_extinction_ratio_db < w[0].worst_extinction_ratio_db);
        assert!(w[1].worst_snr_db < w[0].worst_snr_db);
        assert!(w[1].worst_bit_error_margin < w[0].worst_bit_error_margin);
    }
    let check_delta = 0.10_f64;
    let check_rep = mesh
        .evaluate_dual_rail(
            &bits,
            &bits,
            &MziNoiseModel {
                delta_theta_rad: check_delta,
                ..MziNoiseModel::ideal()
            },
        )
        .expect("analytic rotation check");
    let angle = 0.5 * (depth as f64) * check_delta;
    assert_abs_close(
        check_rep.per_bit[0].signal_power,
        0.5 * angle.cos().powi(2),
        1.0e-13,
    );
    assert_abs_close(
        check_rep.per_bit[0].dark_power,
        0.5 * angle.sin().powi(2),
        1.0e-13,
    );

    let temps = [0.0, 0.5, 1.0, 2.0, 3.5, 5.0];
    let temp_sweep = mesh
        .sweep_thermal_drift(&bits, &bits, &base, &temps)
        .expect("thermal sweep");
    for w in temp_sweep.windows(2) {
        assert!(w[1].worst_extinction_ratio_db < w[0].worst_extinction_ratio_db);
        assert!(w[1].worst_snr_db < w[0].worst_snr_db);
        assert!(w[1].worst_bit_error_margin < w[0].worst_bit_error_margin);
    }
    assert_abs_close(
        thermal_phase_drift_rad(0.075, 2.0).expect("drift"),
        0.15,
        1.0e-15,
    );

    let losses = [0.0, 0.1, 0.3, 0.6, 1.0, 2.0];
    let loss_sweep = mesh
        .sweep_insertion_loss(&bits, &bits, &base, &losses)
        .expect("insertion loss sweep");
    for (pt, &loss_db) in loss_sweep.iter().zip(&losses) {
        assert_abs_close(pt.total_loss_db, (depth as f64) * loss_db, 1.0e-12);
    }
    for w in loss_sweep.windows(2) {
        assert!(w[1].total_loss_db > w[0].total_loss_db);
        assert!(w[1].worst_snr_db < w[0].worst_snr_db);
        assert!(w[1].worst_bit_error_margin < w[0].worst_bit_error_margin);
    }

    let cross_mesh =
        PhotonicMesh::cascaded_dual_rail_cross(2, depth, true).expect("cross with crossings");
    let crossing_losses = [0.0, 0.05, 0.15, 0.4, 0.8];
    let cross_sweep = cross_mesh
        .sweep_noise(&bits, &bits, &base, &crossing_losses, |mut n, cl| {
            n.mzi_insertion_loss_db = 0.2;
            n.crossing_loss_db = cl;
            n
        })
        .expect("crossing loss sweep");
    for (pt, &cl) in cross_sweep.iter().zip(&crossing_losses) {
        assert_abs_close(pt.total_loss_db, (depth as f64) * (0.2 + cl), 1.0e-12);
    }
    for w in cross_sweep.windows(2) {
        assert!(w[1].worst_snr_db < w[0].worst_snr_db);
        assert!(w[1].worst_bit_error_margin < w[0].worst_bit_error_margin);
    }

    let flip_rep = mesh
        .evaluate_dual_rail(
            &bits,
            &bits,
            &MziNoiseModel {
                delta_theta_rad: 0.25 * PI,
                ..base
            },
        )
        .expect("bit flip");
    assert!(!flip_rep.all_bits_correct);
    assert!(flip_rep.worst_bit_error_margin < 0.0);

    let input = dual_rail_input(&bits).expect("dual rail input");
    let lossy = MziNoiseModel {
        mzi_insertion_loss_db: 0.5,
        crossing_loss_db: 0.1,
        ..MziNoiseModel::ideal()
    };
    let fwd = cross_mesh
        .propagate_forward(&input, &lossy)
        .expect("lossy fwd");
    let bwd = cross_mesh
        .propagate_backward(&fwd.output_amplitudes, &lossy)
        .expect("lossy bwd");
    assert_abs_close(fwd.total_loss_db, 2.4, 1.0e-12);
    assert_abs_close(bwd.total_loss_db, 2.4, 1.0e-12);
    assert_abs_close(
        bwd.output_power,
        loss_db_to_amplitude_gain(4.8).expect("gain").powi(2),
        1.0e-12,
    );

    let siph_0 = cross_mesh
        .evaluate_dual_rail(&bits, &bits, &MziNoiseModel::silicon_photonics_1550nm())
        .expect("SiPh 0K");
    let siph_hot = cross_mesh
        .evaluate_dual_rail(
            &bits,
            &bits,
            &MziNoiseModel {
                delta_temp_k: 3.0,
                ..MziNoiseModel::silicon_photonics_1550nm()
            },
        )
        .expect("SiPh 3K");
    assert!(siph_0.all_bits_correct);
    assert!(siph_hot.worst_bit_error_margin < siph_0.worst_bit_error_margin);
}

#[test]
fn photonic_nan_and_invalid_inputs_fail_closed() {
    let mesh = PhotonicMesh::cascaded_dual_rail_bar(1, 2).expect("1-bit mesh");
    let ideal = MziNoiseModel::ideal();
    let unit = [Complex::one(), Complex::zero()];

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            mesh.propagate_forward(&[Complex::new(bad, 0.0), Complex::zero()], &ideal),
            Err(PhotonicError::NonFiniteInput)
        );
        assert_eq!(
            mesh.propagate_forward(
                &unit,
                &MziNoiseModel {
                    delta_theta_rad: bad,
                    ..ideal
                }
            ),
            Err(PhotonicError::NonFiniteInput)
        );
        assert_eq!(
            mesh.propagate_forward(
                &unit,
                &MziNoiseModel {
                    delta_temp_k: bad,
                    ..ideal
                }
            ),
            Err(PhotonicError::NonFiniteInput)
        );
        assert_eq!(
            mesh.propagate_forward(
                &unit,
                &MziNoiseModel {
                    coupler_in_split: bad,
                    ..ideal
                }
            ),
            Err(PhotonicError::InvalidSplitRatio)
        );
        assert_eq!(
            mesh.propagate_forward(
                &unit,
                &MziNoiseModel {
                    mzi_insertion_loss_db: bad,
                    ..ideal
                }
            ),
            Err(PhotonicError::InvalidLossDb)
        );
        assert_eq!(
            mesh.propagate_forward(
                &unit,
                &MziNoiseModel {
                    detector_noise_floor: bad,
                    ..ideal
                }
            ),
            Err(PhotonicError::InvalidNoiseFloor)
        );
        assert!(quantize_phase_rad(bad, Some(8)).is_err());
        assert!(splitting_imbalance_for_extinction_ratio_db(bad).is_err());
    }

    assert_eq!(
        MziNoiseModel {
            coupler_out_split: 1.05,
            ..ideal
        }
        .validate(),
        Err(PhotonicError::InvalidSplitRatio)
    );
    assert_eq!(
        MziNoiseModel {
            crossing_loss_db: -0.1,
            ..ideal
        }
        .validate(),
        Err(PhotonicError::InvalidLossDb)
    );
    assert_eq!(
        MziNoiseModel {
            phase_dac_bits: Some(0),
            ..ideal
        }
        .validate(),
        Err(PhotonicError::InvalidDacBits)
    );
    assert_eq!(
        MziNoiseModel {
            phase_dac_bits: Some(53),
            ..ideal
        }
        .validate(),
        Err(PhotonicError::InvalidDacBits)
    );
    assert_eq!(
        MziNoiseModel::ideal().with_extinction_ratio_db(-1.0),
        Err(PhotonicError::InvalidExtinctionRatioDb)
    );
    assert_eq!(
        mesh.propagate_forward(&[Complex::zero(), Complex::zero()], &ideal),
        Err(PhotonicError::ZeroInputPower)
    );
    assert_eq!(
        mesh.propagate_forward(&[Complex::one()], &ideal),
        Err(PhotonicError::LengthMismatch)
    );
    assert_eq!(
        PhotonicMesh::new(1, vec![]),
        Err(PhotonicError::InvalidModeCount)
    );
    assert_eq!(
        PhotonicMesh::new(MAX_PHOTONIC_MODES + 2, vec![]),
        Err(PhotonicError::InvalidModeCount)
    );
    assert_eq!(
        PhotonicMesh::new(4, vec![MeshStage::new(vec![MziGate::bar(1, 1)], vec![])]),
        Err(PhotonicError::InvalidModeIndex)
    );
    assert_eq!(
        PhotonicMesh::new(
            4,
            vec![MeshStage::new(
                vec![MziGate::bar(0, 1), MziGate::bar(1, 2)],
                vec![]
            )]
        ),
        Err(PhotonicError::OverlappingStageModes)
    );
    assert_eq!(
        PhotonicMesh::new(4, vec![MeshStage::new(vec![], vec![(0, 1), (1, 2)])]),
        Err(PhotonicError::OverlappingStageModes)
    );
    let odd_mesh = PhotonicMesh::new(3, vec![]).expect("3-mode mesh");
    assert_eq!(
        odd_mesh.evaluate_dual_rail(&[false], &[false], &ideal),
        Err(PhotonicError::InvalidModeCount)
    );
    assert_eq!(
        mesh.sweep_thermal_drift(&[false], &[false], &ideal, &[]),
        Err(PhotonicError::EmptySweep)
    );
}
