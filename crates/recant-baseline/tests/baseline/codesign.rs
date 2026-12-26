//! Integration and CLI tests for `recant-baseline codesign`.

use std::process::Command;

use recant_baseline::codesign::{
    CodesignArch, CodesignConfig, CodesignError, evaluate_codesign, kernel_logical_ops_per_pair,
    render_json, render_markdown,
};
use recant_baseline::crossover::{BATCH, KERNELS};

#[test]
fn codesign_evaluates_all_verified_kernels_with_physical_monotonicity() {
    let base_cfg = CodesignConfig::default_analytical();
    let rep = evaluate_codesign(&base_cfg).expect("default codesign");
    assert_eq!(rep.kernels.len(), KERNELS.len());
    assert!(rep.provenance_banner.contains("UNCALIBRATED"));
    assert!(rep.provenance_banner.contains("No measured silicon"));

    for k in &rep.kernels {
        assert_eq!(k.metrics.len(), 4);
        assert_eq!(
            k.batch_logical_ops,
            (BATCH as u64) * kernel_logical_ops_per_pair(k.kernel)
        );
        assert!(!k.frontier_2d.is_empty());
        assert!(!k.frontier_3d_fidelity.is_empty());
        let si = k
            .metrics
            .iter()
            .find(|m| m.arch == CodesignArch::PhotonicClementsSi)
            .unwrap();
        let ln = k
            .metrics
            .iter()
            .find(|m| m.arch == CodesignArch::PhotonicClementsLn)
            .unwrap();
        assert!(ln.energy_per_op_j < si.energy_per_op_j);
        assert!(ln.insertion_loss_db.unwrap() < si.insertion_loss_db.unwrap());
        assert!(k.metrics.iter().all(|m| !m.calibrated));
    }

    let mut high_q = base_cfg;
    high_q.lal2_tank_q = 400.0;
    let rep_high_q = evaluate_codesign(&high_q).unwrap();
    for (lo, hi) in rep.kernels.iter().zip(&rep_high_q.kernels) {
        let e_lo = lo
            .metrics
            .iter()
            .find(|m| m.arch == CodesignArch::Adiabatic2Lal)
            .unwrap()
            .energy_per_op_j;
        let e_hi = hi
            .metrics
            .iter()
            .find(|m| m.arch == CodesignArch::Adiabatic2Lal)
            .unwrap()
            .energy_per_op_j;
        assert!(e_hi < e_lo, "higher tank Q must reduce 2LAL energy/op");
    }

    let mut hot = base_cfg;
    hot.photonic_delta_temp_k = 5.0;
    let rep_hot = evaluate_codesign(&hot).unwrap();
    for (cool, warm) in rep.kernels.iter().zip(&rep_hot.kernels) {
        let f_cool = cool
            .metrics
            .iter()
            .find(|m| m.arch == CodesignArch::PhotonicClementsSi)
            .unwrap()
            .fidelity;
        let f_warm = warm
            .metrics
            .iter()
            .find(|m| m.arch == CodesignArch::PhotonicClementsSi)
            .unwrap()
            .fidelity;
        assert!(f_warm < f_cool, "thermal drift must reduce Si fidelity");
    }
}

#[test]
fn codesign_rejects_non_finite_and_invalid_parameters() {
    let base = CodesignConfig::default_analytical();

    let mut bad_nan = base;
    bad_nan.lal2_tank_q = f64::NAN;
    assert_eq!(
        evaluate_codesign(&bad_nan),
        Err(CodesignError::NonFiniteInput)
    );

    let mut bad_wpe = base;
    bad_wpe.photonic_laser_wpe = 1.2;
    assert!(matches!(
        evaluate_codesign(&bad_wpe),
        Err(CodesignError::InvalidParameter(_))
    ));

    let mut bad_rate = base;
    bad_rate.photonic_symbol_rate_hz = -5.0;
    assert!(matches!(
        evaluate_codesign(&bad_rate),
        Err(CodesignError::InvalidParameter(_))
    ));

    let mut bad_rc = base;
    bad_rc.lal2_rc_over_t_milli = 0;
    assert!(matches!(
        evaluate_codesign(&bad_rc),
        Err(CodesignError::InvalidParameter(_))
    ));

    let mut max_rv_e = base;
    max_rv_e.rv32i_energy_per_instr_j = f64::MAX;
    assert_eq!(
        evaluate_codesign(&max_rv_e),
        Err(CodesignError::NumericOverflow)
    );

    let mut max_lal_cv2 = base;
    max_lal_cv2.lal2_stage_cv2_j = f64::MAX;
    assert_eq!(
        evaluate_codesign(&max_lal_cv2),
        Err(CodesignError::NumericOverflow)
    );

    let mut max_phot_rx = base;
    max_phot_rx.photonic_p_rx_min_w = f64::MAX;
    assert_eq!(
        evaluate_codesign(&max_phot_rx),
        Err(CodesignError::NumericOverflow)
    );

    let mut tiny_clk = base;
    tiny_clk.rv32i_clock_hz = f64::MIN_POSITIVE;
    assert_eq!(
        evaluate_codesign(&tiny_clk),
        Err(CodesignError::NumericOverflow)
    );

    let mut tiny_cv2 = base;
    tiny_cv2.lal2_stage_cv2_j = f64::MIN_POSITIVE;
    let tiny_res = evaluate_codesign(&tiny_cv2);
    assert!(
        matches!(tiny_res, Err(CodesignError::NumericOverflow))
            || tiny_res.as_ref().is_ok_and(|r| r.kernels.iter().all(|k| {
                k.metrics.iter().all(|m| {
                    m.energy_per_op_j.is_finite()
                        && m.latency_s.is_finite()
                        && m.power_w.is_finite()
                })
            }))
    );

    let mut bad_rep = evaluate_codesign(&base).unwrap();
    bad_rep.kernels[0].metrics[0].energy_per_op_j = f64::NAN;
    bad_rep.kernels[0].photonic_ln_vs_lal2_fsym_hz = Some(f64::INFINITY);
    let safe_json = render_json(&bad_rep);
    assert!(safe_json.contains("\"energy_per_op_j\":null"));
    assert!(safe_json.contains("\"photonic_ln_vs_lal2_fsym_hz\":null"));
    assert!(!safe_json.contains("NaN"));
    assert!(!safe_json.contains("inf"));
}

#[test]
fn recant_baseline_codesign_cli_emits_deterministic_json_and_markdown() {
    let cfg = CodesignConfig::default_analytical();
    let rep = evaluate_codesign(&cfg).unwrap();
    let want_json = render_json(&rep);
    let want_md = render_markdown(&rep);

    let out_json = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .args(["codesign", "--format", "json"])
        .env_clear()
        .output()
        .expect("run codesign json");
    assert!(out_json.status.success(), "{out_json:?}");
    let got_json = String::from_utf8(out_json.stdout).unwrap();
    assert_eq!(got_json, want_json);
    assert!(got_json.contains("\"schema_version\":\"1.0.0\""));
    assert!(got_json.contains("\"haar_4x32\""));
    assert!(got_json.contains("\"photonic_clements_ln\""));
    assert!(!got_json.contains("NaN"));

    let out_md = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .args(["codesign", "--format", "markdown"])
        .env_clear()
        .output()
        .expect("run codesign md");
    assert!(out_md.status.success(), "{out_md:?}");
    let got_md = String::from_utf8(out_md.stdout).unwrap();
    assert_eq!(got_md, want_md);
    assert!(got_md.contains("# Multi-Architecture Hybrid Co-Design Report (Baseline)"));
    assert!(got_md.contains("UNCALIBRATED"));

    let out_default = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .arg("codesign")
        .env_clear()
        .output()
        .expect("run codesign default");
    assert!(out_default.status.success(), "{out_default:?}");
    assert_eq!(String::from_utf8(out_default.stdout).unwrap(), want_md);

    let out_bad = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .args(["codesign", "--format", "xml"])
        .env_clear()
        .output()
        .expect("run codesign bad");
    assert!(!out_bad.status.success());
}
