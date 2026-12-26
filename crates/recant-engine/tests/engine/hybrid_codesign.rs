//! Integration tests for hybrid adiabatic + photonic mapping, R-MIR telemetry integration,
//! and cross-crate optical budget parity.

use crate::map::example;
use recant_baseline::codesign::{CodesignArch, CodesignConfig, evaluate_codesign};
use recant_engine::hybrid_report::{
    build_hybrid_report, render_hybrid_json, render_hybrid_markdown,
};
use recant_engine::map::map_with_telemetry;
use recant_engine::optical_map::{HybridTarget, map_rmir_hybrid, select_hybrid_target};
use recant_engine::prices::{Prices, Tables};
use recant_mir::wf;
use recant_sim::optical_budget::{ModulatorTech, OpticalBudgetConfig, evaluate_optical_budget};

#[test]
fn hybrid_report_maps_all_kernels_and_renders_deterministic_json_and_markdown() {
    let report = build_hybrid_report(25.0e9).expect("hybrid report");
    assert_eq!(report.kernels.len(), 6);
    assert!(!report.frontier_2d.is_empty());
    assert!(!report.frontier_3d_fidelity.is_empty());

    let fft = report
        .kernels
        .iter()
        .find(|k| k.kernel_key == "fft")
        .unwrap();
    assert!(fft.photonic_ln.linear_reversible_fit);
    assert_eq!(fft.photonic_ln.mode_count, 16);
    assert_eq!(fft.photonic_ln.mzi_count, 120);
    assert_eq!(fft.photonic_ln.optical_depth, 16);
    let want_passes = fft
        .adiabatic_2lal
        .issued_ops
        .div_ceil(fft.photonic_ln.mzi_count as u64)
        .max(1);
    assert_eq!(fft.photonic_ln.kernel_passes, want_passes);
    assert!(fft.photonic_ln.kernel_latency_s >= fft.photonic_ln.latency_s);
    let fft_pts = fft.to_pareto_points();
    let fft_ln_pt = fft_pts.iter().find(|p| p.id == "fft_phot_ln").unwrap();
    assert_eq!(fft_ln_pt.latency_s, fft.photonic_ln.kernel_latency_s);
    assert_eq!(fft.recommended_target, HybridTarget::PhotonicElectroOptic);
    assert!(fft.photonic_ln.energy_per_op_j < fft.photonic_si.energy_per_op_j);
    assert!(fft.photonic_ln.energy_per_op_j < fft.adiabatic_2lal.energy_per_op_j);

    let mut degraded_ln = fft.photonic_ln.clone();
    degraded_ln.unitary_fidelity = 0.80;
    let (fallback_target, _) =
        select_hybrid_target(&fft.adiabatic_2lal, &fft.photonic_si, &degraded_ln);
    assert_eq!(fallback_target, HybridTarget::PhotonicThermoOptic);

    let mut slow_ln = fft.photonic_ln.clone();
    slow_ln.kernel_latency_s = fft.adiabatic_2lal.cycle_latency_s * 2.0;
    let mut slow_si = fft.photonic_si.clone();
    slow_si.kernel_latency_s = fft.adiabatic_2lal.cycle_latency_s * 2.0;
    let (slow_target, _) = select_hybrid_target(&fft.adiabatic_2lal, &slow_si, &slow_ln);
    assert_eq!(slow_target, HybridTarget::Adiabatic2Lal);

    let crc = report
        .kernels
        .iter()
        .find(|k| k.kernel_key == "crc32")
        .unwrap();
    assert!(!crc.photonic_ln.linear_reversible_fit);
    assert_eq!(crc.recommended_target, HybridTarget::Adiabatic2Lal);
    assert!(crc.adiabatic_2lal.calibrated);
    assert_eq!(crc.photonic_ln.provenance_tag, "[I]");

    let json_a = render_hybrid_json(&report);
    let json_b = render_hybrid_json(&report);
    assert_eq!(json_a, json_b);
    assert!(json_a.contains("\"schema_version\":\"1.0.0\""));
    assert!(json_a.contains("\"kernel_key\":\"fft\""));
    assert!(json_a.contains("\"area_proxy_mm2\":"));
    assert!(json_a.contains("\"kernel_passes\":"));
    assert!(json_a.contains("\"kernel_latency_s\":"));
    assert!(json_a.contains("\"recommended_target\":\"photonic_electro_optic\""));
    assert!(!json_a.contains("NaN"));
    assert!(!json_a.contains("inf"));

    let mut bad_json_rep = report.clone();
    bad_json_rep.symbol_rate_hz = f64::NAN;
    bad_json_rep.kernels[0].adiabatic_2lal.area_proxy_mm2 = f64::INFINITY;
    let safe_json = render_hybrid_json(&bad_json_rep);
    assert!(safe_json.contains("\"symbol_rate_hz\":null"));
    assert!(safe_json.contains("\"area_proxy_mm2\":null"));
    assert!(!safe_json.contains("NaN"));
    assert!(!safe_json.contains("inf"));

    let md = render_hybrid_markdown(&report);
    assert!(md.contains("# Hybrid Adiabatic & Photonic Co-Design Report"));
    assert!(md.contains("UNCALIBRATED"));
    assert!(md.contains("`fft`"));
    assert!(md.contains("`crc32`"));
}

#[test]
fn rmir_mapper_telemetry_feeds_hybrid_mapper_cleanly() {
    let (_, module) = example("scoped/bitonic8");
    let checked = wf::check(&module).unwrap();
    let recv: Vec<usize> = (0..8).collect();
    let lanes = vec![vec![vec![5, 3, 7, 1, 8, 2, 6, 4]; 3]; 2];
    let (res, telemetry) = map_with_telemetry(&checked, 0, &recv, &lanes, Some(2));
    let mapped = res.expect("mapped bitonic8");
    let tables = Tables::committed().unwrap();
    let prices = Prices::at(&tables, 10.0e6, "stage2-10MHz").unwrap();

    let hybrid = map_rmir_hybrid("bitonic8", &mapped, &telemetry, &prices, 20.0e9, false).unwrap();
    assert_eq!(hybrid.adiabatic_2lal.tile_count, 4);
    assert_eq!(hybrid.adiabatic_2lal.mesh_wirelength_hops, 660);
    assert_eq!(hybrid.adiabatic_2lal.max_channel_congestion, 165);
    assert_eq!(hybrid.photonic_ln.mode_count, 10);
    assert_eq!(hybrid.photonic_ln.mzi_count, 45);
    assert_eq!(hybrid.recommended_target, HybridTarget::Adiabatic2Lal);
}

#[test]
fn hybrid_mapper_rejects_invalid_symbol_rate_and_matches_baseline_optical_physics() {
    assert!(build_hybrid_report(f64::NAN).is_err());
    assert!(build_hybrid_report(-1.0e9).is_err());
    assert!(build_hybrid_report(0.0).is_err());

    let cfg = CodesignConfig::default_analytical();
    let baseline_rep = evaluate_codesign(&cfg).expect("baseline codesign");
    let haar = baseline_rep
        .kernels
        .iter()
        .find(|k| k.label == "haar_4x32")
        .unwrap();
    let base_ln = haar
        .metrics
        .iter()
        .find(|m| m.arch == CodesignArch::PhotonicClementsLn)
        .unwrap();
    let sim_cfg = OpticalBudgetConfig::clements_unitary(
        ModulatorTech::ElectroOpticLiNbO3,
        8,
        cfg.photonic_symbol_rate_hz,
    );
    let sim_m = evaluate_optical_budget(&sim_cfg).unwrap();
    assert!((base_ln.insertion_loss_db.unwrap() - sim_m.total_loss_db).abs() < 1.0e-12);
    assert!((base_ln.energy_per_op_j - sim_m.e_op_j).abs() < 1.0e-24);
    assert!((base_ln.fidelity - sim_m.unitary_fidelity).abs() < 1.0e-12);
    assert!((base_ln.snr_db.unwrap() - sim_m.snr_db).abs() < 1.0e-10);
}
