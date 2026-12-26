//! Optical power, receiver noise, sensitivity and crossover invariants.

use recant_sim::wdm_link::*;

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= expected.abs() * 1e-12,
        "{actual} vs {expected}"
    );
}

#[test]
fn comb_path_ook_and_receiver_noise_conserve_power() {
    let cfg = WdmConfig::default();
    let m = evaluate_wdm_link(&cfg).unwrap();
    let r = m.receiver;
    close(m.agg_bw_gbps, 256.0);
    close(m.p_pump_elec_w, 80e-3);
    close(m.p_tx_ch_w, 20e-3 * 0.15 / 16.0 * 10.0_f64.powf(-0.1));
    close(m.loss_db, 8.3);
    close(m.p_rx_avg_w, m.p_tx_ch_w * 10.0_f64.powf(-0.83));
    close((r.p_1_w + r.p_0_w) / 2.0, m.p_rx_avg_w);
    close(r.p_1_w / r.p_0_w, 10.0);
    close(r.i_1_a, 0.8 * r.p_1_w);
    close(r.i_0_a, 0.8 * r.p_0_w);
    let thermal = (15e-12_f64).powi(2) * 11.2e9;
    let xtalk = (m.p_rx_avg_w * 0.8 * m.mrr.xtalk_frac).powi(2);
    close(r.thermal_a2, thermal);
    close(r.xtalk_a2, xtalk);
    for (i, shot, sigma) in [
        (r.i_0_a, r.shot_0_a2, r.sigma_0_a),
        (r.i_1_a, r.shot_1_a2, r.sigma_1_a),
    ] {
        close(shot, 2.0 * 1.602176634e-19 * (i + 1e-8) * 11.2e9);
        close(sigma.powi(2), thermal + xtalk + shot);
    }
    close(
        r.q_factor,
        (r.i_1_a - r.i_0_a) / (r.sigma_1_a + r.sigma_0_a),
    );
    close(r.snr_db, 20.0 * r.q_factor.log10());
    close(
        r.link_margin_db,
        10.0 * (m.p_rx_avg_w / r.p_rx_req_w).log10(),
    );
    let longer = evaluate_wdm_link(&WdmConfig {
        length_mm: 30.0,
        ..cfg
    })
    .unwrap();
    close(longer.receiver.link_margin_db, r.link_margin_db - 4.0);
    assert!(longer.receiver.ber > r.ber);
    assert!(longer.receiver.link_margin_db < 0.0);
}

#[test]
fn lorentzian_counts_only_existing_neighbours() {
    let mut cfg = WdmConfig::default();
    let mut previous = 0.0;
    for n in 1..=64 {
        cfg.num_channels = n;
        let m = evaluate_wdm_link(&cfg).unwrap().mrr;
        close(m.channel_spacing_nm * n as f64, cfg.fsr_nm);
        close(m.fwhm_nm, 1550.0 / 14000.0);
        let leakage = |k: f64| 1.0 / (1.0 + (2.0 * k * m.channel_spacing_nm / m.fwhm_nm).powi(2));
        let expected = match n {
            1 => 0.0,
            2 => leakage(1.0),
            3 => 2.0 * leakage(1.0),
            4 => 2.0 * leakage(1.0) + leakage(2.0),
            _ => 2.0 * (leakage(1.0) + leakage(2.0)),
        };
        close(m.xtalk_frac, expected);
        if n > 1 {
            assert!(m.xtalk_frac > previous);
            let wider = evaluate_wdm_link(&WdmConfig {
                fsr_nm: 40.0,
                ..cfg
            })
            .unwrap();
            assert!(wider.mrr.xtalk_frac < m.xtalk_frac);
        }
        previous = m.xtalk_frac;
    }
}

#[test]
fn thermal_tracking_and_energy_ledger() {
    let mut previous = 0.0;
    for dt in [0.0, 30.0, 60.0, 250.0, 260.0] {
        let cfg = WdmConfig {
            delta_t_k: dt,
            ..Default::default()
        };
        let m = evaluate_wdm_link(&cfg).unwrap();
        let e = &m.energy;
        close(m.mrr.thermal_shift_nm, 0.08 * dt);
        close(m.mrr.p_heater_ring_w, 0.012 * 0.08 * dt / 20.0);
        close(m.mrr.p_heater_total_w, 32.0 * m.mrr.p_heater_ring_w);
        close(e.e_laser_j_per_bit, 0.08 / 256e9);
        close(e.e_heater_j_per_bit, m.mrr.p_heater_total_w / 256e9);
        close(e.e_mod_j_per_bit, 4e-15);
        close(e.e_rx_j_per_bit, 1.6e-3 / 16e9);
        close(e.e_total_j_per_bit, 416.5e-15 + e.e_heater_j_per_bit);
        close(e.e_word_32b_j, 32.0 * e.e_total_j_per_bit);
        assert!(e.e_total_j_per_bit > previous);
        previous = e.e_total_j_per_bit;
    }
}

#[test]
fn sensitivity_reproduces_target_with_shot_thermal_and_crosstalk_noise() {
    for n in [1, 16, 32, 64] {
        for noise in [0.0, 15e-12] {
            for target_ber in [1e-3, 1e-12, 1e-20] {
                let mut cfg = WdmConfig {
                    num_channels: n,
                    target_ber,
                    tia_noise_a_per_sqrt_hz: noise,
                    i_dark_a: 0.0,
                    ..Default::default()
                };
                let m = evaluate_wdm_link(&cfg).unwrap();
                cfg.p_pump_opt_w *= m.receiver.p_rx_req_w / m.p_rx_avg_w;
                let adjusted = evaluate_wdm_link(&cfg).unwrap();
                close(adjusted.receiver.q_factor, m.receiver.target_q);
                close(adjusted.receiver.ber, target_ber);
                assert!(adjusted.receiver.link_margin_db.abs() < 1e-12);
                close(
                    adjusted.energy.e_total_j_per_bit,
                    m.energy.e_min_pump_j_per_bit,
                );
            }
        }
    }
}

#[test]
fn fixed_and_minimum_pump_crossings_equal_copper() {
    let cfg = WdmConfig::default();
    let energy = evaluate_wdm_link(&cfg).unwrap().energy;
    let fixed = energy.crossover_length_mm.unwrap();
    close(fixed, (596.5 - 50.0) / 75.0);
    let at = |length_mm| {
        evaluate_wdm_link(&WdmConfig { length_mm, ..cfg })
            .unwrap()
            .energy
    };
    close(at(fixed).e_elec_j_per_bit, energy.e_total_j_per_bit);
    assert_eq!(energy.min_pump_crossovers_mm.len(), 2);
    for &root in &energy.min_pump_crossovers_mm {
        let e = at(root);
        close(e.e_min_pump_j_per_bit, e.e_elec_j_per_bit);
        let left = at(root - 1e-4);
        let right = at(root + 1e-4);
        assert_ne!(
            left.e_min_pump_j_per_bit > left.e_elec_j_per_bit,
            right.e_min_pump_j_per_bit > right.e_elec_j_per_bit
        );
    }
    let flat = evaluate_wdm_link(&WdmConfig {
        waveguide_loss_db_per_cm: 0.0,
        ..cfg
    })
    .unwrap()
    .energy;
    assert_eq!(flat.min_pump_crossovers_mm.len(), 1);
    close(
        flat.min_pump_crossovers_mm[0],
        (flat.e_min_pump_j_per_bit - 50e-15) / 75e-15,
    );
    let cheap = evaluate_wdm_link(&WdmConfig {
        e_elec_j_per_bit_per_mm: 1e-15,
        ..cfg
    })
    .unwrap();
    assert!(cheap.energy.min_pump_crossovers_mm.is_empty());
    let high = evaluate_wdm_link(&WdmConfig {
        e_elec_fixed_j_per_bit: 1e-12,
        ..cfg
    })
    .unwrap();
    assert!(high.energy.crossover_length_mm.is_none());
    assert_eq!(high.energy.min_pump_crossovers_mm.len(), 1);
}

#[test]
fn invalid_links_fail_closed() {
    let cfg = WdmConfig::default();
    for bad in [
        WdmConfig {
            num_channels: 0,
            ..cfg
        },
        WdmConfig {
            num_channels: 65,
            ..cfg
        },
        WdmConfig {
            wall_plug_eff: 1.01,
            ..cfg
        },
        WdmConfig {
            wall_plug_eff: 0.0,
            ..cfg
        },
        WdmConfig {
            comb_conversion_eff: f64::NAN,
            ..cfg
        },
        WdmConfig {
            comb_conversion_eff: 1.1,
            ..cfg
        },
        WdmConfig {
            bit_rate_hz: 0.0,
            ..cfg
        },
        WdmConfig {
            p_pump_opt_w: f64::MAX,
            ..cfg
        },
        WdmConfig {
            delta_t_k: -1.0,
            ..cfg
        },
        WdmConfig {
            dlambda_dt_nm_per_k: f64::MAX,
            ..cfg
        },
        WdmConfig {
            length_mm: f64::INFINITY,
            ..cfg
        },
        WdmConfig {
            length_mm: 2000.0,
            ..cfg
        },
        WdmConfig {
            crossing_loss_db: -0.001,
            ..cfg
        },
        WdmConfig {
            flatness_penalty_db: f64::NAN,
            ..cfg
        },
        WdmConfig { fsr_nm: 0.0, ..cfg },
        WdmConfig { q_mrr: 50.0, ..cfg },
        WdmConfig {
            q_mrr: 2000.0,
            ..cfg
        },
        WdmConfig {
            target_ber: 0.0,
            ..cfg
        },
        WdmConfig {
            target_ber: 0.5,
            ..cfg
        },
        WdmConfig {
            tia_noise_a_per_sqrt_hz: 1e300,
            ..cfg
        },
        WdmConfig {
            resp_a_per_w: 0.0,
            ..cfg
        },
        WdmConfig { er_db: 0.0, ..cfg },
        WdmConfig {
            v_pp: f64::MAX,
            ..cfg
        },
        WdmConfig {
            e_elec_j_per_bit_per_mm: 0.0,
            ..cfg
        },
    ] {
        assert!(evaluate_wdm_link(&bad).is_err(), "{bad:?}");
    }
}
