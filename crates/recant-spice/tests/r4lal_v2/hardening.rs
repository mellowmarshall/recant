#![doc = "Hardening regression tests for evaluator consistency, matched controls, raw/log parsing, ASAP7 conversion, and strict RFC 8259 JSON."]

use std::collections::{BTreeMap, BTreeSet};

use recant_spice::card::Converted;
use recant_spice::r4lal_v2::*;

use super::encode_raw;
use super::json_check::validate_rfc8259_json;

fn sample_valid_case_and_cmos() -> (V2CaseResult, CmosRefResult) {
    let spec = V2Spec::gf180_q2_auto_q80();
    let active = 13.0;
    let rf = 21.124272;
    let div = 0.601;
    let d_star = 0.002;
    let d_lc = -0.001;
    let battery = active + rf + div + d_star + d_lc;
    let case = V2CaseResult {
        spec,
        metrics: Some(V2Metrics {
            measured_freq_hz: 1.012e6,
            battery_fj_per_op: battery,
            active_fj_per_op: active,
            rf_loss_fj_per_op: rf,
            divider_fj_per_op: div,
            delta_star_fj_per_op: d_star,
            delta_lc_fj_per_op: d_lc,
            energy_residual_pct: 0.0,
            phase_slips: 0,
            all_min_gap_deg: 82.9,
            all_max_gap_deg: 94.2,
            settled_min_gap_deg: 87.0,
            settled_max_gap_deg: 93.8,
            clk_min_v: -0.02,
            clk_max_v: 1.92,
            worst_rail_err_mv: 0.83,
            bad_checks: 0,
            total_checks: 9 * AluCell::Q2Fredkin.symbol_count() * 4,
            mos_instances: 766,
        }),
    };
    let cmos = CmosRefResult {
        spec: CmosRefSpec::gf180_1p2v(AluCell::Q2Fredkin),
        metrics: Some(CmosRefMetrics {
            energy_fj_per_op: 165.90,
            worst_rail_err_mv: 0.001,
            mos_instances: 140,
        }),
    };
    (case, cmos)
}

#[test]
fn evaluator_rejects_inconsistent_ledger_incomplete_checks_impossible_gaps_and_bad_cmos() {
    let (base_case, base_cmos) = sample_valid_case_and_cmos();
    let ok = evaluate_suite(vec![base_case.clone()], vec![base_cmos.clone()]).unwrap();
    assert!(ok.verdict.passed, "{:?}", ok.verdict.failures);

    let mut stale_rf = base_case.clone();
    stale_rf.metrics.as_mut().unwrap().rf_loss_fj_per_op = 0.0;
    assert!(
        !evaluate_suite(vec![stale_rf], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut neg_res = base_case.clone();
    neg_res.metrics.as_mut().unwrap().energy_residual_pct = -10.0;
    assert!(
        !evaluate_suite(vec![neg_res], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut neg_loss = base_case.clone();
    neg_loss.metrics.as_mut().unwrap().rf_loss_fj_per_op = -0.01;
    assert!(
        !evaluate_suite(vec![neg_loss], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut short_checks = base_case.clone();
    short_checks.metrics.as_mut().unwrap().total_checks = 1;
    assert!(
        !evaluate_suite(vec![short_checks], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut huge_err = base_case.clone();
    huge_err.metrics.as_mut().unwrap().worst_rail_err_mv = 1900.0;
    assert!(
        !evaluate_suite(vec![huge_err], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut wide_settled_gap = base_case.clone();
    {
        let wm = wide_settled_gap.metrics.as_mut().unwrap();
        wm.settled_min_gap_deg = 70.0;
        wm.settled_max_gap_deg = 100.0;
        wm.all_min_gap_deg = 70.0;
        wm.all_max_gap_deg = 100.0;
    }
    assert!(
        !evaluate_suite(vec![wide_settled_gap], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut impossible_gap = base_case.clone();
    impossible_gap.metrics.as_mut().unwrap().all_min_gap_deg = 95.0;
    impossible_gap.metrics.as_mut().unwrap().all_max_gap_deg = 100.0;
    assert!(
        !evaluate_suite(vec![impossible_gap], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut impossible_settled_sum = base_case.clone();
    impossible_settled_sum
        .metrics
        .as_mut()
        .unwrap()
        .settled_max_gap_deg = 90.1;
    assert!(
        !evaluate_suite(vec![impossible_settled_sum], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut impossible_all_sum = base_case.clone();
    impossible_all_sum.metrics.as_mut().unwrap().all_max_gap_deg = 200.0;
    assert!(
        !evaluate_suite(vec![impossible_all_sum], vec![base_cmos.clone()])
            .unwrap()
            .verdict
            .passed
    );

    let mut neg_cmos_err = base_cmos;
    neg_cmos_err.metrics.as_mut().unwrap().worst_rail_err_mv = -0.5;
    assert!(
        !evaluate_suite(vec![base_case], vec![neg_cmos_err])
            .unwrap()
            .verdict
            .passed
    );
}

#[test]
fn matched_ratios_enforce_frequency_load_orbit_and_uniqueness() {
    let (base_case, base_cmos) = sample_valid_case_and_cmos();

    let mut wrong_freq = base_cmos.clone();
    wrong_freq.spec.freq_hz = 2.0e6;
    let s_freq = evaluate_suite(vec![base_case.clone()], vec![wrong_freq]).unwrap();
    assert_eq!(s_freq.verdict.comparison_mode, ComparisonMode::Standalone);
    assert!(suite_to_json(&s_freq).contains("\"cmos_energy_ratio\": null"));

    let mut wrong_load = base_cmos.clone();
    wrong_load.spec.c_wire_ff = 10.0;
    let s_load = evaluate_suite(vec![base_case.clone()], vec![wrong_load]).unwrap();
    assert_eq!(s_load.verdict.comparison_mode, ComparisonMode::Standalone);

    let mut non_whole_orbit = base_case.clone();
    non_whole_orbit.spec.measure_end_cycle = 40;
    non_whole_orbit.metrics.as_mut().unwrap().total_checks =
        10 * AluCell::Q2Fredkin.symbol_count() * 4;
    let s_orb = evaluate_suite(vec![non_whole_orbit], vec![base_cmos.clone()]).unwrap();
    assert_eq!(s_orb.verdict.comparison_mode, ComparisonMode::Standalone);

    let mut fixed_point = base_case.clone();
    fixed_point.spec.init_word = 0;
    let s_fp = evaluate_suite(vec![fixed_point], vec![base_cmos.clone()]).unwrap();
    assert_eq!(s_fp.verdict.comparison_mode, ComparisonMode::Standalone);

    let s_ambig = evaluate_suite(
        vec![base_case.clone()],
        vec![base_cmos.clone(), base_cmos.clone()],
    )
    .unwrap();
    assert_eq!(s_ambig.verdict.comparison_mode, ComparisonMode::Standalone);
    assert!(suite_to_json(&s_ambig).contains("\"cmos_energy_ratio\": null"));

    let md_unmatched = suite_to_markdown(&s_freq);
    assert!(md_unmatched.contains("## Supplied Static CMOS Controls"));
    assert!(!md_unmatched.contains("## Matched Static CMOS Controls"));
    assert!(md_unmatched.contains("No supplied control uniquely matches"));

    let s_no_refs = evaluate_suite(vec![base_case.clone()], vec![]).unwrap();
    let md_no_refs = suite_to_markdown(&s_no_refs);
    assert!(!md_no_refs.contains("Static CMOS Controls"));

    let mut second_case = base_case.clone();
    second_case.spec = V2Spec::asap7_xor2_1ghz_q60();
    second_case.metrics.as_mut().unwrap().total_checks = 9 * AluCell::Xor2Cnot.symbol_count() * 4;
    let s_partial = evaluate_suite(vec![base_case, second_case], vec![base_cmos]).unwrap();
    assert_eq!(s_partial.verdict.comparison_mode, ComparisonMode::Partial);
    let md_partial = suite_to_markdown(&s_partial);
    assert!(md_partial.contains("## Supplied Static CMOS Controls"));
    assert!(md_partial.contains("Only cases with a unique control"));
}

#[test]
fn asap7_card_validator_rejects_comment_only_missing_duplicate_and_empty_models() {
    let comment_only = Converted {
        lib: "* ASAP7 BSIM-CMG cards converted for ngspice OSDI (bsimcmg_va).\n".into(),
        models: 0,
        dropped: BTreeSet::new(),
    };
    assert!(matches!(
        validate_asap7_converted_lib(&comment_only),
        Err(R4lalV2Error::Pdk(_))
    ));

    let ten_params = (0..12)
        .map(|i| format!("+ p{i}={}.0", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let valid_lib = format!(
        "* header\n.model nmos_lvt bsimcmg_va type=1\n{ten_params}\n.model pmos_lvt bsimcmg_va type=-1\n{ten_params}\n"
    );
    let mut dropped = BTreeSet::new();
    dropped.insert("capmod".into());
    dropped.insert("version".into());
    let ok = validate_asap7_converted_lib(&Converted {
        lib: valid_lib.clone(),
        models: 2,
        dropped,
    })
    .unwrap();
    assert_eq!(ok.models, 2);
    assert_eq!(ok.nmos_lvt_params, 12);
    assert_eq!(ok.pmos_lvt_params, 12);
    assert_eq!(ok.dropped_params, vec!["capmod", "version"]);

    let dup_nmos = Converted {
        lib: format!("{valid_lib}.model nmos_lvt bsimcmg_va type=1\n{ten_params}\n"),
        models: 3,
        dropped: BTreeSet::new(),
    };
    assert!(matches!(
        validate_asap7_converted_lib(&dup_nmos),
        Err(R4lalV2Error::Pdk(_))
    ));

    let wrong_type = Converted {
        lib: valid_lib.replace("type=1", "type=-1"),
        models: 2,
        dropped: BTreeSet::new(),
    };
    assert!(matches!(
        validate_asap7_converted_lib(&wrong_type),
        Err(R4lalV2Error::Pdk(_))
    ));

    let sparse = Converted {
        lib: ".model nmos_lvt bsimcmg_va type=1\n+ u0=0.03\n.model pmos_lvt bsimcmg_va type=-1\n+ u0=0.03\n".into(),
        models: 2,
        dropped: BTreeSet::new(),
    };
    assert!(matches!(
        validate_asap7_converted_lib(&sparse),
        Err(R4lalV2Error::Pdk(_))
    ));
}

#[test]
fn cmos_parser_enforces_stop_timestamp_verified_span_and_spec_fingerprint_titles() {
    let mut s1 = V2Spec::gf180_q2_auto_q80();
    let t1 = s1.deck_title();
    s1.c_wire_ff *= 1.1;
    assert_ne!(t1, s1.deck_title());

    let c1 = CmosRefSpec::gf180_1p2v(AluCell::Xor2Cnot);
    let mut c2 = c1.clone();
    c2.vdd_v = 1.9;
    assert_ne!(c1.deck_title(), c2.deck_title());

    let title = c1.deck_title();
    let good = format!(
        "Circuit: * {title}\n\
         cm_tstop = 1.400000e-05 at= 1.400000e-05\n\
         cm_vdd_e = 1.800000e-12 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_ck_e = 2.000000e-13 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_err = 1.000000e-06\n\
         cm_ops = 1.800000e+01\n\
         ngspice-45.2 done\n"
    );
    assert!(parse_cmos_ref_log(&c1, 92, &good).is_ok());
    assert_eq!(
        parse_cmos_ref_log(&c2, 92, &good),
        Err(R4lalV2Error::InvalidLog)
    );

    let bad_at_ts = good.replace("at= 1.400000e-05", "at= 1.000000e-06");
    assert_eq!(
        parse_cmos_ref_log(&c1, 92, &bad_at_ts),
        Err(R4lalV2Error::InvalidMeasurement("cm_tstop"))
    );

    let missing_at = good.replace(" at= 1.400000e-05", "");
    assert_eq!(
        parse_cmos_ref_log(&c1, 92, &missing_at),
        Err(R4lalV2Error::InvalidMeasurement("cm_tstop"))
    );

    let outside_span = format!(
        "cm_err = 1.000000e-06\n{}",
        good.replace("cm_err = 1.000000e-06\n", "")
    );
    assert_eq!(
        parse_cmos_ref_log(&c1, 92, &outside_span),
        Err(R4lalV2Error::InvalidLog)
    );

    let osdi_err = format!(
        "Circuit: * {title}\nError opening osdi lib \"bsimcmg.osdi\": missing!\nngspice-45.2 done\n"
    );
    assert_eq!(
        verify_ngspice_transcript(&title, &osdi_err),
        Err(R4lalV2Error::InvalidLog)
    );
}

#[test]
fn raw_parser_rejects_malformed_headers_and_mismatched_titles_without_panicking() {
    let rows: Vec<Vec<f64>> = (0..12).map(|i| vec![i as f64 * 1.0e-9, 0.5]).collect();
    let valid = encode_raw("t_ok", &["time", "v(p0)"], &rows);
    assert!(parse_raw_bytes(&valid).is_ok());

    let unreal = replace_header_bytes(&valid, "Flags: real", "Flags: unreal");
    assert_eq!(
        parse_raw_bytes(&unreal),
        Err(R4lalV2Error::InvalidRaw("non-real raw flags"))
    );

    let dup_pts = replace_header_bytes(&valid, "No. Points: 12", "No. Points: 3\nNo. Points: 12");
    assert_eq!(
        parse_raw_bytes(&dup_pts),
        Err(R4lalV2Error::InvalidRaw("duplicate No. Points"))
    );

    let dup_idx = replace_header_bytes(&valid, "\t1\tv(p0)", "\t0\tv(p0)");
    assert_eq!(
        parse_raw_bytes(&dup_idx),
        Err(R4lalV2Error::InvalidRaw("out-of-sequence var index"))
    );

    let ac_plot = replace_header_bytes(
        &valid,
        "Plotname: Transient Analysis",
        "Plotname: AC Analysis",
    );
    assert_eq!(
        parse_raw_bytes(&ac_plot),
        Err(R4lalV2Error::InvalidRaw("non-transient raw plotname"))
    );

    let mut ragged = BTreeMap::new();
    ragged.insert("time".to_string(), Vec::new());
    assert!(matches!(
        RawTable::from_columns("t_ok", ragged),
        Err(R4lalV2Error::InvalidRaw(_))
    ));

    let spec = V2Spec::gf180_q2_auto_q80();
    let built = build_symbolic_v2_deck(&spec).unwrap();
    let wrong_title_raw = parse_raw_bytes(&valid).unwrap();
    assert_eq!(
        analyze_v2_raw(&spec, &built, &wrong_title_raw),
        Err(R4lalV2Error::InvalidRaw("raw title mismatch"))
    );
}

fn replace_header_bytes(raw: &[u8], from: &str, to: &str) -> Vec<u8> {
    let marker = b"Binary:\n";
    let pos = raw.windows(marker.len()).position(|w| w == marker).unwrap();
    let hdr = std::str::from_utf8(&raw[..pos]).unwrap().replace(from, to);
    let mut out = hdr.into_bytes();
    out.extend_from_slice(&raw[pos..]);
    out
}

#[test]
fn failed_suite_with_non_finite_and_tiny_negative_values_emits_strict_rfc8259_json() {
    let (mut case, cmos) = sample_valid_case_and_cmos();
    let m = case.metrics.as_mut().unwrap();
    m.rf_loss_fj_per_op = f64::NAN;
    m.battery_fj_per_op = 0.0;
    m.delta_lc_fj_per_op = -1.0e-9;
    m.clk_max_v = f64::INFINITY;
    let suite = evaluate_suite(vec![case], vec![cmos]).unwrap();
    assert!(!suite.verdict.passed);
    let json = suite_to_json(&suite);
    assert!(!json.contains(": NaN"));
    assert!(!json.contains(": inf"));
    assert!(!json.contains(": -inf"));
    assert!(!json.contains("-0.000000"));
    assert!(json.contains("\"rf_loss_fj_per_op\": null"));
    assert!(json.contains("\"clk_max_v\": null"));
    assert!(json.contains("\"cmos_energy_ratio\": null"));
    validate_rfc8259_json(&json).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{json}"));

    let md = suite_to_markdown(&suite);
    assert!(!md.contains("| NaN "));
    assert!(!md.contains("| inf "));
}
