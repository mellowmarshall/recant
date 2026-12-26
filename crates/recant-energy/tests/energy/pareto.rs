//! Integration and CLI tests for the multi-architecture Pareto co-design engine.

use std::process::Command;

use recant_energy::pareto::{
    Architecture, BreakevenValue, OperatingRegime, ParetoError, ParetoObjective, ParetoPoint,
    adiabatic_vs_cmos_tank_q_breakeven, dominates, evaluate_all_regimes, evaluate_regime,
    pareto_frontier, photonic_amortized_batch_breakeven, photonic_vs_adiabatic_max_depth,
    photonic_vs_adiabatic_symbol_rate_breakeven,
};
use recant_energy::pareto_render::{render_pareto_json, render_pareto_markdown};
use recant_sim::optical_budget::{ModulatorTech, OpticalBudgetConfig};
use recant_sim::photonic_mesh::MAX_PHOTONIC_STAGES;
use recant_sim::tank_sweep::{ResonantClockConfig, evaluate_resonant_point};

fn assert_frontier_axioms(
    candidates: &[ParetoPoint],
    frontier: &[ParetoPoint],
    obj: ParetoObjective,
) {
    assert!(!frontier.is_empty());
    let ground_truth_dom = |a: &ParetoPoint, b: &ParetoPoint| match obj {
        ParetoObjective::EnergyLatency2D => {
            a.energy_per_op_j <= b.energy_per_op_j
                && a.latency_s <= b.latency_s
                && (a.energy_per_op_j < b.energy_per_op_j || a.latency_s < b.latency_s)
        }
        ParetoObjective::EnergyLatencyFidelity3D => {
            a.energy_per_op_j <= b.energy_per_op_j
                && a.latency_s <= b.latency_s
                && a.fidelity >= b.fidelity
                && (a.energy_per_op_j < b.energy_per_op_j
                    || a.latency_s < b.latency_s
                    || a.fidelity > b.fidelity)
        }
        ParetoObjective::EnergyLatencyArea3D => {
            a.energy_per_op_j <= b.energy_per_op_j
                && a.latency_s <= b.latency_s
                && a.area_proxy_mm2 <= b.area_proxy_mm2
                && (a.energy_per_op_j < b.energy_per_op_j
                    || a.latency_s < b.latency_s
                    || a.area_proxy_mm2 < b.area_proxy_mm2)
        }
    };
    for (i, a) in frontier.iter().enumerate() {
        for (j, b) in frontier.iter().enumerate() {
            if i != j {
                assert!(
                    !dominates(a, b, obj),
                    "{} should not dominate {}",
                    a.id,
                    b.id
                );
                assert!(
                    !ground_truth_dom(a, b),
                    "{} should not ground-truth dominate {}",
                    a.id,
                    b.id
                );
            }
        }
    }
    for cand in candidates {
        let on_frontier = frontier.iter().any(|f| f.id == cand.id);
        if !on_frontier {
            assert!(
                frontier.iter().any(|f| dominates(f, cand, obj)),
                "dropped candidate {} must be dominated by at least one frontier point",
                cand.id
            );
            assert!(
                frontier.iter().any(|f| ground_truth_dom(f, cand)),
                "dropped candidate {} must be ground-truth dominated by at least one frontier point",
                cand.id
            );
        }
    }
}

#[test]
fn pareto_frontier_satisfies_exact_dominance_and_permutation_invariance() {
    let report = evaluate_all_regimes().expect("evaluate all regimes");
    assert_eq!(report.regimes.len(), 4);

    for rep in &report.regimes {
        assert_frontier_axioms(
            &rep.candidates,
            &rep.frontier_2d,
            ParetoObjective::EnergyLatency2D,
        );
        assert_frontier_axioms(
            &rep.candidates,
            &rep.frontier_3d_fidelity,
            ParetoObjective::EnergyLatencyFidelity3D,
        );
        assert_frontier_axioms(
            &rep.candidates,
            &rep.frontier_3d_area,
            ParetoObjective::EnergyLatencyArea3D,
        );

        let mut reversed = rep.candidates.clone();
        reversed.reverse();
        assert_eq!(
            pareto_frontier(&reversed, ParetoObjective::EnergyLatency2D).unwrap(),
            rep.frontier_2d
        );
        assert_eq!(
            pareto_frontier(&reversed, ParetoObjective::EnergyLatencyFidelity3D).unwrap(),
            rep.frontier_3d_fidelity
        );
    }

    let pooled: Vec<ParetoPoint> = report
        .regimes
        .iter()
        .flat_map(|r| r.candidates.iter().cloned())
        .collect();
    assert_frontier_axioms(
        &pooled,
        &report.global_frontier_2d,
        ParetoObjective::EnergyLatency2D,
    );
    assert_frontier_axioms(
        &pooled,
        &report.global_frontier_3d_fidelity,
        ParetoObjective::EnergyLatencyFidelity3D,
    );
    assert_frontier_axioms(
        &pooled,
        &report.global_frontier_3d_area,
        ParetoObjective::EnergyLatencyArea3D,
    );
}

#[test]
fn provenance_discipline_tags_every_photonic_and_cryo_estimate_uncalibrated() {
    let report = evaluate_all_regimes().expect("all regimes");
    assert!(report.provenance_banner.contains("UNCALIBRATED"));
    assert!(report.provenance_banner.contains("No measured silicon"));

    let mut saw_calibrated_stage2 = false;
    for rep in &report.regimes {
        for pt in &rep.candidates {
            match pt.architecture {
                Architecture::PhotonicClementsSi | Architecture::PhotonicClementsLn => {
                    assert!(
                        !pt.calibrated,
                        "photonic point {} cannot be calibrated",
                        pt.id
                    );
                    assert_eq!(pt.provenance_tag, "[I]");
                    assert!(pt.provenance_note.contains("UNCALIBRATED"));
                    assert!(pt.provenance_note.contains("not measured silicon"));
                }
                _ => {}
            }
            if rep.regime == OperatingRegime::Cryo77K {
                assert!(!pt.calibrated, "cryo point {} cannot be calibrated", pt.id);
                assert_eq!(pt.provenance_tag, "[I]");
            }
            if pt.calibrated {
                saw_calibrated_stage2 = true;
                assert_eq!(pt.architecture, Architecture::Adiabatic2Lal);
                assert_eq!(rep.regime, OperatingRegime::RoomTempBalanced);
                assert_eq!(pt.provenance_tag, "[SIM on I]");
            }
        }
    }
    assert!(saw_calibrated_stage2);
}

#[test]
fn physical_monotonicity_and_pairwise_breakevens_are_consistent() {
    let mut prev_loss = f64::INFINITY;
    for q in [20.0, 60.0, 120.0, 240.0] {
        let mut cfg = ResonantClockConfig::s2lal_asap7_nominal(10.0e6);
        cfg.q_tank = q;
        let pt = evaluate_resonant_point(&cfg, 10.0e6, 0.0, 0.0, true).unwrap();
        assert!(pt.total_loss_j < prev_loss);
        prev_loss = pt.total_loss_j;
    }

    let tank_cfg = ResonantClockConfig::s2lal_asap7_nominal(10.0e6);
    let q_be = adiabatic_vs_cmos_tank_q_breakeven(&tank_cfg, 30.0e-12, 0.15e-12, 19.22e-12)
        .expect("tank q breakeven");
    assert!(
        matches!(q_be, BreakevenValue::At(q) if (0.1..5.0).contains(&q)),
        "expected true finite Q* in (0.1, 5.0), got {q_be:?}"
    );

    let phot_ln =
        OpticalBudgetConfig::clements_unitary(ModulatorTech::ElectroOpticLiNbO3, 8, 25.0e9);
    let target_2lal_j = 1.0e-12;
    let fsym_be = photonic_vs_adiabatic_symbol_rate_breakeven(&phot_ln, target_2lal_j)
        .expect("symbol rate breakeven");
    let BreakevenValue::At(f_star) = fsym_be else {
        panic!("expected finite symbol rate crossing, got {fsym_be:?}");
    };
    let mut below = phot_ln;
    below.f_sym_hz = f_star * 0.5;
    let mut above = phot_ln;
    above.f_sym_hz = f_star * 2.0;
    let m_below = recant_sim::optical_budget::evaluate_optical_budget(&below).unwrap();
    let m_above = recant_sim::optical_budget::evaluate_optical_budget(&above).unwrap();
    assert!(m_below.e_op_j > target_2lal_j);
    assert!(m_above.e_op_j < target_2lal_j);

    let max_d = photonic_vs_adiabatic_max_depth(&phot_ln, MAX_PHOTONIC_STAGES, target_2lal_j, 0.90)
        .expect("max depth")
        .expect("some depth beats 2LAL");
    assert!(
        max_d > 48,
        "max depth should not hit artificial 48 cap: {max_d}"
    );
    let mut next_d_cfg = phot_ln;
    next_d_cfg.optical_depth = max_d + 1;
    let next_violates = match recant_sim::optical_budget::evaluate_optical_budget(&next_d_cfg) {
        Ok(m) => m.e_op_j > target_2lal_j || m.unitary_fidelity < 0.90,
        Err(_) => true,
    };
    assert!(
        next_violates,
        "depth {} + 1 must violate energy or fidelity bound",
        max_d
    );

    let mut bad_nan_phot = phot_ln;
    bad_nan_phot.f_sym_hz = f64::NAN;
    assert!(matches!(
        photonic_vs_adiabatic_max_depth(&bad_nan_phot, 64, target_2lal_j, 0.90),
        Err(ParetoError::Optical(_))
    ));
    let mut bad_wpe_phot = phot_ln;
    bad_wpe_phot.laser_wpe = 0.0;
    assert!(matches!(
        photonic_vs_adiabatic_max_depth(&bad_wpe_phot, 64, target_2lal_j, 0.90),
        Err(ParetoError::Optical(_))
    ));
    let mut bad_modes_phot = phot_ln;
    bad_modes_phot.num_modes = 1;
    assert!(matches!(
        photonic_vs_adiabatic_max_depth(&bad_modes_phot, 64, target_2lal_j, 0.90),
        Err(ParetoError::Optical(_))
    ));

    let mut tiny_phot = phot_ln;
    tiny_phot.p_rx_min_w = f64::MIN_POSITIVE;
    tiny_phot.p_heater_per_mzi_w = 0.0;
    tiny_phot.transceiver_energy_per_mode_j = 0.0;
    tiny_phot.edge_coupler_loss_db = 0.0;
    tiny_phot.waveguide_loss_db_per_cm = 0.0;
    tiny_phot.noise.mzi_insertion_loss_db = 0.0;
    assert_eq!(
        photonic_vs_adiabatic_symbol_rate_breakeven(&tiny_phot, 1.0e100).unwrap(),
        BreakevenValue::Always
    );

    let batch_be =
        photonic_amortized_batch_breakeven(&phot_ln, 1.0e-9, 19.22e-12).expect("batch breakeven");
    assert!(matches!(batch_be, BreakevenValue::At(n) if n >= 1.0));

    let room_rep = evaluate_regime(OperatingRegime::RoomTempBalanced).expect("room regime");
    let p_10m = room_rep
        .candidates
        .iter()
        .find(|p| p.id == "room_2lal_10mhz")
        .unwrap();
    let p_25m = room_rep
        .candidates
        .iter()
        .find(|p| p.id == "room_2lal_25mhz")
        .unwrap();
    let p_s2 = room_rep
        .candidates
        .iter()
        .find(|p| p.id == "room_s2lal_10mhz")
        .unwrap();
    assert!(p_25m.energy_per_op_j > p_10m.energy_per_op_j);
    assert!(p_s2.energy_per_op_j > p_10m.energy_per_op_j);
    assert!(
        room_rep
            .frontier_3d_fidelity
            .iter()
            .any(|p| p.id == "room_2lal_10mhz")
    );
    assert!(
        room_rep
            .frontier_3d_area
            .iter()
            .any(|p| p.id == "room_2lal_10mhz")
    );

    let opt_rep = evaluate_regime(OperatingRegime::HighThroughputOptical).expect("optical regime");
    let p_50m = opt_rep
        .candidates
        .iter()
        .find(|p| p.id == "opt_2lal_50mhz")
        .unwrap();
    assert!(p_50m.energy_per_op_j > p_25m.energy_per_op_j);
    assert!(
        opt_rep
            .frontier_2d
            .iter()
            .any(|p| p.architecture == Architecture::PhotonicClementsLn)
    );

    let cryo_rep = evaluate_regime(OperatingRegime::Cryo77K).expect("cryo regime");
    let cryo_si = cryo_rep
        .candidates
        .iter()
        .find(|p| p.id == "cryo_phot_si_n8")
        .unwrap();
    let cryo_ln = cryo_rep
        .candidates
        .iter()
        .find(|p| p.id == "cryo_phot_ln_n8")
        .unwrap();
    assert!(
        cryo_ln.fidelity > cryo_si.fidelity,
        "LiNbO3 must beat Si on cryogenic thermal-drift fidelity"
    );
    let room_freq = room_rep
        .breakevens
        .iter()
        .find(|b| b.parameter == "clock_frequency_hz")
        .unwrap();
    let cryo_freq = cryo_rep
        .breakevens
        .iter()
        .find(|b| b.parameter == "clock_frequency_hz")
        .unwrap();
    assert_ne!(room_freq.value, cryo_freq.value);

    let edge_rep = evaluate_regime(OperatingRegime::EdgeMicroWatt).expect("edge regime");
    assert!(
        edge_rep
            .frontier_2d
            .iter()
            .any(|p| p.architecture == Architecture::Adiabatic2Lal)
    );
}

#[test]
fn pareto_rejects_invalid_and_non_finite_candidates() {
    assert_eq!(
        pareto_frontier(&[], ParetoObjective::EnergyLatency2D),
        Err(ParetoError::EmptyCandidates)
    );
    let rep = evaluate_regime(OperatingRegime::RoomTempBalanced).unwrap();
    let mut bad_nan = rep.candidates[0].clone();
    bad_nan.energy_per_op_j = f64::NAN;
    assert!(matches!(
        pareto_frontier(&[bad_nan], ParetoObjective::EnergyLatency2D),
        Err(ParetoError::InvalidPoint(_))
    ));
    let mut bad_fid = rep.candidates[0].clone();
    bad_fid.fidelity = 1.2;
    assert!(matches!(
        pareto_frontier(&[bad_fid], ParetoObjective::EnergyLatencyFidelity3D),
        Err(ParetoError::InvalidPoint(_))
    ));
    let mut bad_neg = rep.candidates[0].clone();
    bad_neg.latency_s = -1.0e-9;
    assert!(matches!(
        pareto_frontier(&[bad_neg], ParetoObjective::EnergyLatency2D),
        Err(ParetoError::InvalidPoint(_))
    ));

    let mut non_finite_rep = evaluate_all_regimes().unwrap();
    non_finite_rep.regimes[0].candidates[0].energy_per_op_j = f64::NAN;
    non_finite_rep.regimes[0].candidates[0].latency_s = f64::INFINITY;
    let safe_json = render_pareto_json(&non_finite_rep);
    assert!(safe_json.contains("\"energy_per_op_j\":null"));
    assert!(safe_json.contains("\"latency_s\":null"));
    assert!(!safe_json.contains("NaN"));
    assert!(!safe_json.contains("inf"));
}

#[test]
fn recant_pareto_cli_emits_deterministic_json_and_markdown() {
    let report = evaluate_all_regimes().unwrap();
    let expected_json = render_pareto_json(&report);
    let expected_md = render_pareto_markdown(&report);

    let json_out = Command::new(env!("CARGO_BIN_EXE_recant-pareto"))
        .args(["pareto", "--format", "json", "--regime", "all"])
        .env_clear()
        .output()
        .expect("run recant-pareto json");
    assert!(json_out.status.success(), "{json_out:?}");
    let json_text = String::from_utf8(json_out.stdout).unwrap();
    assert_eq!(json_text, expected_json);
    assert!(json_text.contains("\"schema_version\":\"1.0.0\""));
    assert!(json_text.contains("\"photonic_clements_ln\""));
    assert!(json_text.contains("\"cryo_77k\""));
    assert!(!json_text.contains("NaN"));
    assert!(!json_text.contains("inf"));

    let md_out = Command::new(env!("CARGO_BIN_EXE_recant-pareto"))
        .args(["--format", "markdown", "--regime", "all"])
        .env_clear()
        .output()
        .expect("run recant-pareto md");
    assert!(md_out.status.success(), "{md_out:?}");
    let md_text = String::from_utf8(md_out.stdout).unwrap();
    assert_eq!(md_text, expected_md);
    assert!(md_text.contains("# Multi-Architecture Pareto Co-Design Report"));
    assert!(md_text.contains("UNCALIBRATED"));

    let bad_out = Command::new(env!("CARGO_BIN_EXE_recant-pareto"))
        .args(["--regime", "invalid_regime"])
        .env_clear()
        .output()
        .expect("run bad arg");
    assert!(!bad_out.status.success());
}
