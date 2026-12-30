use super::tests::{build_real_netlist_asta_json, synthetic_perf};
use super::*;
use crate::osc_screen::CornerKind;
use recant_em3d::{Family, ReferencePlane};
use serde_json::json;
use tempfile::tempdir;

#[test]
fn ulp_guard_max_phase_cap_ss_derating_timing_and_srf_pull_gates() {
    assert!(
        size_macro_array(1.0e-12, 2.0e-12)
            .unwrap_err()
            .contains("N_macros=0")
    );
    let c_m = 4.185_153_23e-12_f64;
    let c_r = (131.0 * c_m).next_down();
    let naive = (c_r / c_m).floor();
    assert_eq!(naive, 131.0);
    assert!(c_r - naive * c_m < 0.0);
    let guarded = size_macro_array(c_r, c_m).unwrap();
    assert_eq!(guarded, 130);
    assert!(c_r - (guarded as f64) * c_m >= 0.0);

    let raw = build_real_netlist_asta_json();
    let mut asym = parse_asta_json(&raw).unwrap();
    asym.balance.trimmed_cap_f = [1.0e-12, 1.0e-12, 1.0e-12, 1.005e-12];
    assert_eq!(asym.c_macro_phase_f(), 1.005e-12);
    assert_eq!(
        size_macro_array(100.2e-12, asym.c_macro_phase_f()).unwrap(),
        99
    );

    let asta = parse_asta_json(&raw).unwrap();
    let perf_1m = synthetic_perf(Family::Air, 1_000_000, 50.0e-6, 150.0, 0.0);
    let probe = analyze_with_perf(
        &SiliconCodesignInput::new(
            asta.clone(),
            1_000_000,
            OscFamily::Air,
            ReferencePlane::KeepOut,
            0.5,
            None,
            "explicit_api",
        ),
        &perf_1m,
    )
    .unwrap();
    let gm_crit_tt = probe.corners[0].osc.gm_crit_s;
    let gm_between = 1.70 * gm_crit_tt;
    let ss_fail = analyze_with_perf(
        &SiliconCodesignInput::new(
            asta.clone(),
            1_000_000,
            OscFamily::Air,
            ReferencePlane::KeepOut,
            gm_between,
            None,
            "explicit_api",
        ),
        &perf_1m,
    )
    .unwrap();
    assert!(ss_fail.corners[0].osc.startup_ok);
    assert!(!ss_fail.corners[1].osc.startup_ok);
    assert_eq!(ss_fail.osc.worst_startup_corner, CornerKind::Ss);
    assert!((ss_fail.corners[1].osc.gm_start_s / (0.78 * gm_between) - 1.0).abs() < 1e-12);

    let mut slow_ss = asta.clone();
    slow_ss.corners[1].worst_tau_node_s = 22.5e-9;
    let perf_10m = synthetic_perf(Family::Package, 10_000_000, 153.6e-9, 25.0, 0.0);
    let timing_fail = analyze_with_perf(
        &SiliconCodesignInput::new(
            slow_ss,
            10_000_000,
            OscFamily::Package,
            ReferencePlane::KeepOut,
            0.25,
            None,
            "explicit_api",
        ),
        &perf_10m,
    )
    .unwrap();
    assert!(!timing_fail.timing_passed);
    assert!(timing_fail.worst_rc_to_tramp_op > 0.12);
    assert!(!timing_fail.passed);
    let gate_err = gates::enforce_fail_closed_gates(&timing_fail).unwrap_err();
    assert!(gate_err.contains("FAIL_ASTA_TIMING"), "{gate_err}");

    let mut tight_srf = perf_10m;
    tight_srf.f_srf_hz = 20_000_001.0;
    let srf_fail = analyze_with_perf(
        &SiliconCodesignInput::new(
            asta,
            10_000_000,
            OscFamily::Package,
            ReferencePlane::KeepOut,
            0.25,
            None,
            "explicit_api",
        ),
        &tight_srf,
    )
    .unwrap();
    assert!(!srf_fail.coil_srf_pull_passed);
    assert!(!srf_fail.passed);
    let srf_err = gates::enforce_fail_closed_gates(&srf_fail).unwrap_err();
    assert!(srf_err.contains("FAIL_COIL_SRF_OR_PULL"), "{srf_err}");
}

#[test]
fn toctou_corner_dead_card_summary_block_and_fingerprint_separation() {
    let raw = build_real_netlist_asta_json();
    let asta_a = parse_asta_json(&raw).unwrap();
    let mut asta_b = asta_a.clone();
    asta_b.provenance = "[S] HYBRID_MEASURED_CHARACTERIZATION".into();

    let perf = synthetic_perf(Family::Air, 1_000_000, 50.0e-6, 150.0, 0.0);
    let in_a = SiliconCodesignInput::new(
        asta_a.clone(),
        1_000_000,
        OscFamily::Air,
        ReferencePlane::KeepOut,
        0.25,
        None,
        "explicit_api",
    );
    let in_b = SiliconCodesignInput::new(
        asta_b.clone(),
        1_000_000,
        OscFamily::Air,
        ReferencePlane::KeepOut,
        0.25,
        None,
        "explicit_api",
    );
    let setup_a = physics::build_coupled_setup(&in_a, &perf).unwrap();
    let setup_b = physics::build_coupled_setup(&in_b, &perf).unwrap();
    assert_ne!(setup_a.asta_fingerprint, setup_b.asta_fingerprint);

    let lab_dir = tempdir().unwrap();
    recant_lab::init(lab_dir.path()).unwrap();
    let rep_a = physics::evaluate_from_setup(&asta_a, &setup_a).unwrap();
    let rep_b = physics::evaluate_from_setup(&asta_b, &setup_b).unwrap();
    let rp_a = lab::run_screen_params(&asta_a, &setup_a);
    let rp_b = lab::run_screen_params(&asta_b, &setup_b);
    let ex_a = lab::extra_screen_params(&asta_a, &setup_a);
    let ex_b = lab::extra_screen_params(&asta_b, &setup_b);
    let rec_a = lab::log_verified_run(lab_dir.path(), &rep_a, &rp_a, &ex_a).unwrap();
    let rec_b = lab::log_verified_run(lab_dir.path(), &rep_b, &rp_b, &ex_b).unwrap();
    assert_ne!(rec_a.run_id, rec_b.run_id);
    assert!(rec_a.changed && rec_b.changed);

    let toctou_dir = tempdir().unwrap();
    recant_lab::init(toctou_dir.path()).unwrap();
    let pre = lab::open_lab_screen(toctou_dir.path(), Some(toctou_dir.path()), true).unwrap();
    lab::check_blocked(pre.as_ref(), &asta_a, &setup_a).unwrap();
    recant_lab::log_card(
        toctou_dir.path(),
        json!({
            "card_id": "TOCTOU-TT-BLOCK",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "TT corner blocked after pre-screen",
            "summary": "Verify atomic store-locked corner re-check",
            "reopen_condition": "Increase driver transconductance above 250 mS",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "silicon_codesign"},
                {"field": "corner", "eq": "TT"},
                {"field": "gm_start_s", "lte": 0.25}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let err = lab::log_verified_run(toctou_dir.path(), &rep_a, &rp_a, &ex_a).unwrap_err();
    assert!(err.contains("TOCTOU-TT-BLOCK"), "{err}");
    assert_eq!(recant_lab::stats(toctou_dir.path()).unwrap()["runs"], 0);

    let sum_dir = tempdir().unwrap();
    recant_lab::log_run(
        sum_dir.path(),
        json!({
            "run_id": "prior-summary-fail",
            "domain": "simulation",
            "verdict": "FAIL",
            "params": rp_a
        }),
        &[],
        None,
    )
    .unwrap();
    let sum_screen = lab::open_lab_screen(sum_dir.path(), Some(sum_dir.path()), false).unwrap();
    let err_sum = lab::check_blocked(sum_screen.as_ref(), &asta_a, &setup_a).unwrap_err();
    assert!(err_sum.contains("blocked"), "{err_sum}");
}
