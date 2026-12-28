#![doc = "Offline unit, bijection, deck, fail-closed raw/log parser, and report determinism tests for R4LAL-v2."]

mod autonomous_raw;
mod hardening;
mod json_check;
#[cfg(feature = "opt-in")]
mod live;

use std::collections::BTreeSet;
use std::f64::consts::PI;

use recant_spice::r4lal_v2::*;

#[test]
fn all_three_alu_primitives_are_exact_bijections_with_verified_orbits() {
    let mut q2_img = BTreeSet::new();
    for w in 0..8u8 {
        q2_img.insert(step_q2(w));
        assert_eq!(advance_word(AluCell::Q2Fredkin, w, 3), w);
        assert_eq!(step_q2(prev_word(AluCell::Q2Fredkin, w)), w);
    }
    assert_eq!(q2_img.len(), 8);
    let q2_orb: BTreeSet<u8> = (0..3)
        .map(|c| advance_word(AluCell::Q2Fredkin, 5, c))
        .collect();
    assert_eq!(q2_orb.len(), 3);
    assert!(same_orbit(AluCell::Q2Fredkin, 5, step_q2(5)));
    assert!(!same_orbit(AluCell::Q2Fredkin, 5, 0));

    let mut xor_img = BTreeSet::new();
    for w in 0..4u8 {
        xor_img.insert(step_xor2(w));
        assert_eq!(advance_word(AluCell::Xor2Cnot, w, 3), w);
        assert_eq!(step_xor2(prev_word(AluCell::Xor2Cnot, w)), w);
    }
    assert_eq!(xor_img.len(), 4);
    let xor_orb: BTreeSet<u8> = (0..3)
        .map(|c| advance_word(AluCell::Xor2Cnot, 2, c))
        .collect();
    assert_eq!(xor_orb.len(), 3);
    assert!(same_orbit(AluCell::Xor2Cnot, 2, step_xor2(2)));
    assert!(!same_orbit(AluCell::Xor2Cnot, 2, 0));

    let mut maj_img = BTreeSet::new();
    for w in 0..8u8 {
        let nxt = step_maj(w);
        maj_img.insert(nxt);
        assert_eq!(inv_maj(nxt), w);
        assert_eq!(advance_word(AluCell::CuccaroMaj, w, 6), w);
        assert_eq!(step_maj(prev_word(AluCell::CuccaroMaj, w)), w);
    }
    assert_eq!(maj_img.len(), 8);
    let maj_orb: BTreeSet<u8> = (0..6)
        .map(|c| advance_word(AluCell::CuccaroMaj, 6, c))
        .collect();
    assert_eq!(maj_orb.len(), 6);
    assert!(same_orbit(AluCell::CuccaroMaj, 6, step_maj(6)));
    assert!(!same_orbit(AluCell::CuccaroMaj, 6, 0));
}

#[test]
fn spec_and_cmos_validation_fail_closed_on_out_of_domain_parameters() {
    for spec in canonical_v2_specs() {
        assert!(spec.validate().is_ok(), "{}", spec.label);
    }
    for cmos in canonical_cmos_specs() {
        assert!(cmos.validate().is_ok(), "{}", cmos.label);
    }

    let mut bad = V2Spec::gf180_q2_auto_q80();
    bad.label = "bad label!".into();
    assert_eq!(bad.validate(), Err(R4lalV2Error::InvalidParameter("label")));

    let mut bad_v = V2Spec::asap7_q2_1ghz_q60();
    bad_v.vdd_v = 1.9;
    assert_eq!(
        bad_v.validate(),
        Err(R4lalV2Error::InvalidParameter("vdd_v"))
    );

    let mut bad_f = V2Spec::gf180_q2_auto_q80();
    bad_f.freq_hz = 1.0e9;
    assert_eq!(
        bad_f.validate(),
        Err(R4lalV2Error::InvalidParameter("freq_hz"))
    );

    let mut bad_copies = V2Spec::asap7_q2_1ghz_q60();
    bad_copies.copies = MAX_COPIES + 1;
    assert_eq!(
        bad_copies.validate(),
        Err(R4lalV2Error::InvalidParameter("copies"))
    );

    let mut bad_word = V2Spec::gf180_xor2_auto_q250();
    bad_word.init_word = 4;
    assert_eq!(
        bad_word.validate(),
        Err(R4lalV2Error::InvalidParameter("init_word"))
    );

    let mut bad_win = V2Spec::gf180_q2_auto_q80();
    bad_win.measure_start_cycle = 38;
    bad_win.measure_end_cycle = 38;
    assert_eq!(
        bad_win.validate(),
        Err(R4lalV2Error::InvalidParameter("measure_window"))
    );

    let mut bad_samples = V2Spec::gf180_q2_auto_q80();
    bad_samples.total_cycles = MAX_CYCLES;
    bad_samples.steps_per_cycle = MAX_STEPS_PER_CYCLE;
    assert!(bad_samples.validate().is_ok());

    let mut bad_q = V2Spec::asap7_q2_1ghz_q60();
    if let ClockArchitecture::AutonomousStar { ref mut tank_q, .. } = bad_q.clock {
        *tank_q = 5.0;
    }
    assert_eq!(
        bad_q.validate(),
        Err(R4lalV2Error::InvalidParameter("tank_q"))
    );

    let mut bad_boot = V2Spec::gf180_q2_auto_q80();
    if let ClockArchitecture::AutonomousStar {
        ref mut toff_frac,
        boot_frac,
        ..
    } = bad_boot.clock
    {
        *toff_frac = boot_frac;
    }
    assert_eq!(
        bad_boot.validate(),
        Err(R4lalV2Error::InvalidParameter("toff_frac"))
    );

    let mut bad_cmos = CmosRefSpec::gf180_1p2v(AluCell::Q2Fredkin);
    bad_cmos.vdd_v = f64::NAN;
    assert_eq!(
        bad_cmos.validate(),
        Err(R4lalV2Error::InvalidParameter("vdd_v"))
    );
}

#[test]
fn symbolic_decks_enforce_zero_ic_single_battery_and_exact_tank_synthesis() {
    for spec in canonical_v2_specs() {
        let built = build_symbolic_v2_deck(&spec).unwrap();
        assert_eq!(built.symbols.len(), spec.cell.symbol_count());
        assert!(built.text.contains(&spec.deck_title()));
        assert!(!built.text.contains(".ic "));
        assert!(!built.text.contains(".nodeset"));
        assert!(!built.text.contains(" uic"));
        assert!(built.text.contains("Vbat bat 0 PWL("));
        assert!(!built.text.contains("PULSE("));
        assert!(built.tanks.is_some());
        let tanks = built.tanks.unwrap();
        for tk in tanks {
            assert!(tk.l_h > 0.0 && tk.l_h.is_finite());
            assert!(tk.rs_ohm > 0.0 && tk.rp_ohm > 0.0);
        }
        if spec.label == "gf180_q2_1mhz_q80" {
            let om = 2.0 * PI * spec.freq_hz;
            let c0 = (234.0 + 58.0) * 128.0e-15 + 4.0e-12;
            let expected_l0 = (1.0 - (1.0 / 25.0_f64).powi(2)) / (om * om * c0);
            assert!((tanks[0].l_h - expected_l0).abs() / expected_l0 < 1.0e-9);
        }
        match spec.node {
            ProcessNode::Gf180mcu => {
                assert!(built.text.contains("sm141064.ngspice"));
                assert!(built.text.contains("Cp0 p0 star"));
                assert!(built.text.contains("Cpad0 p0 0"));
            }
            ProcessNode::Asap7 => {
                assert!(built.text.contains("pre_osdi bsimcmg.osdi"));
                assert!(built.text.contains("nmos_lvt"));
                assert!(!built.text.contains("Cp0 p0 star"));
            }
        }
    }

    let mut ideal = V2Spec::asap7_xor2_1ghz_q60();
    ideal.clock = ClockArchitecture::IdealPureSine;
    ideal.copies = 1;
    let built_ideal = build_symbolic_v2_deck(&ideal).unwrap();
    assert!(built_ideal.tanks.is_none());
    assert!(built_ideal.text.contains("Bp0 p0s 0 V ="));
    assert!(built_ideal.text.contains("Vp0 p0s p0 DC 0"));

    for cmos in canonical_cmos_specs() {
        let (deck, mos) = build_symbolic_cmos_deck(&cmos).unwrap();
        assert!(deck.contains(&cmos.deck_title()));
        match cmos.cell {
            AluCell::Q2Fredkin => assert_eq!(mos, 140),
            AluCell::Xor2Cnot => assert_eq!(mos, 92),
            AluCell::CuccaroMaj => assert_eq!(mos, 84),
        }
    }
}

pub(crate) fn encode_raw(title: &str, vars: &[&str], rows: &[Vec<f64>]) -> Vec<u8> {
    let mut header = format!(
        "Title: * {title}\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: {}\nNo. Points: {}\nVariables:\n",
        vars.len(),
        rows.len()
    );
    for (i, v) in vars.iter().enumerate() {
        let kind = if i == 0 { "time" } else { "voltage" };
        header.push_str(&format!("\t{i}\t{v}\t{kind}\n"));
    }
    header.push_str("Binary:\n");
    let mut bytes = header.into_bytes();
    for row in rows {
        for &val in row {
            bytes.extend_from_slice(&val.to_le_bytes());
        }
    }
    bytes
}

#[test]
fn raw_parser_and_ideal_analyzer_verify_exact_energy_and_fail_closed_on_corruption() {
    assert_eq!(
        parse_raw_bytes(b"not a raw file"),
        Err(R4lalV2Error::InvalidRaw("missing Binary header"))
    );
    let complex_raw = b"Title: * t\nPlotname: Transient Analysis\nFlags: complex\nNo. Variables: 1\nNo. Points: 10\nVariables:\n\t0\ttime\ttime\nBinary:\n";
    assert_eq!(
        parse_raw_bytes(complex_raw),
        Err(R4lalV2Error::InvalidRaw("non-real raw flags"))
    );

    let mut good_rows = Vec::new();
    for i in 0..12 {
        good_rows.push(vec![i as f64 * 1.0e-9, 0.7]);
    }
    let mut trunc = encode_raw("sample", &["time", "v(p0)"], &good_rows);
    trunc.pop();
    assert_eq!(
        parse_raw_bytes(&trunc),
        Err(R4lalV2Error::InvalidRaw(
            "truncated or oversized binary payload"
        ))
    );

    let mut nan_rows = good_rows.clone();
    nan_rows[5][1] = f64::NAN;
    assert_eq!(
        parse_raw_bytes(&encode_raw("sample", &["time", "v(p0)"], &nan_rows)),
        Err(R4lalV2Error::InvalidRaw(
            "non-finite sample in raw waveform"
        ))
    );

    let mut non_mono = good_rows;
    non_mono[4][0] = 2.0e-9;
    assert_eq!(
        parse_raw_bytes(&encode_raw("sample", &["time", "v(p0)"], &non_mono)),
        Err(R4lalV2Error::InvalidRaw("non-monotonic time vector"))
    );

    let mut spec = V2Spec::asap7_xor2_1ghz_q60();
    spec.clock = ClockArchitecture::IdealPureSine;
    spec.copies = 1;
    spec.total_cycles = 5;
    spec.measure_start_cycle = 1;
    spec.measure_end_cycle = 4;
    let built = build_symbolic_v2_deck(&spec).unwrap();

    let mut var_names = vec![
        "time".to_string(),
        "v(vdd)".to_string(),
        "i(vvdd)".to_string(),
        "v(p0)".to_string(),
        "v(p1)".to_string(),
        "v(p2)".to_string(),
        "v(p3)".to_string(),
        "i(vp0)".to_string(),
        "i(vp1)".to_string(),
        "i(vp2)".to_string(),
        "i(vp3)".to_string(),
    ];
    for sym in &built.symbols {
        var_names.push(format!("v({})", sym.hi));
        var_names.push(format!("v({})", sym.lo));
    }

    let tper = 1.0 / spec.freq_hz;
    let n_pts = 501usize;
    let mut rows = Vec::with_capacity(n_pts);
    for idx in 0..n_pts {
        let t = (idx as f64 / (n_pts - 1) as f64) * 5.0 * tper;
        let cyc = (t / tper).floor() as usize;
        let mut row = Vec::with_capacity(var_names.len());
        row.push(t);
        row.push(spec.vdd_v);
        row.push(-1.0e-7);
        for k in 0..4usize {
            let ph = -(k as f64) * PI * 0.5;
            row.push(0.5 * spec.vdd_v * (1.0 + (2.0 * PI * spec.freq_hz * t + ph).sin()));
        }
        row.extend([0.0; 4]);
        for sym in &built.symbols {
            let phase_c = (t / tper - 0.25 * sym.stage as f64).floor().max(0.0) as usize;
            let use_c = if cyc == 0 { 0 } else { phase_c.min(cyc) };
            let bits = expected_xor2_stage(spec.init_word, use_c, sym.stage);
            let act = match sym.key {
                SymbolKey::Indexed { bit, ctrl, val } => {
                    is_q2_or_xor2_active(sym.stage, bit, ctrl, val, &bits)
                }
                SymbolKey::Maj { .. } => false,
            };
            let ph = -(sym.stage as f64) * PI * 0.5;
            let clk = 0.5 * spec.vdd_v * (1.0 + (2.0 * PI * spec.freq_hz * t + ph).sin());
            if act {
                row.push(clk);
                row.push(spec.vdd_v - clk);
            } else {
                row.push(0.0);
                row.push(spec.vdd_v);
            }
        }
        rows.push(row);
    }
    let name_refs: Vec<&str> = var_names.iter().map(String::as_str).collect();
    let raw_bytes = encode_raw(&spec.deck_title(), &name_refs, &rows);
    let parsed = parse_raw_bytes(&raw_bytes).unwrap();
    let metrics = analyze_v2_raw(&spec, &built, &parsed).unwrap();
    assert_eq!(metrics.bad_checks, 0);
    assert_eq!(
        metrics.total_checks,
        3 * AluCell::Xor2Cnot.symbol_count() * 4
    );
    assert!(metrics.worst_rail_err_mv < 1.0e-3);
    assert!((metrics.battery_fj_per_op - 0.035).abs() < 1.0e-4);
}

#[test]
fn transcript_verifier_and_cmos_parser_reject_tampered_logs_and_windows() {
    let spec = CmosRefSpec::gf180_1p2v(AluCell::Xor2Cnot);
    let title = spec.deck_title();
    let good_log = format!(
        "Circuit: * {title}\n\
         Error: library lib/ngspice/analog.cm couldn't be loaded!\n\
         cm_tstop = 1.400000e-05 at= 1.400000e-05\n\
         cm_vdd_e = 1.800000e-12 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_ck_e = 2.000000e-13 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_err = 1.000000e-06\n\
         cm_ops = 1.800000e+01\n\
         ngspice-45.2 done\n"
    );
    let m = parse_cmos_ref_log(&spec, 92, &good_log).unwrap();
    assert!((m.energy_fj_per_op - (2.0e-12 / 18.0 * 1.0e15)).abs() < 1.0e-6);
    assert_eq!(m.mos_instances, 92);

    let bad_err = good_log.replace("analog.cm", "custom_evil.cm");
    assert_eq!(
        parse_cmos_ref_log(&spec, 92, &bad_err),
        Err(R4lalV2Error::InvalidLog)
    );

    let shifted_win = good_log.replace("2.250000e-06", "2.300000e-06");
    assert_eq!(
        parse_cmos_ref_log(&spec, 92, &shifted_win),
        Err(R4lalV2Error::InvalidMeasurement("cm_vdd_e"))
    );

    let wrong_title = good_log.replace(&title, "other_circuit");
    assert_eq!(
        parse_cmos_ref_log(&spec, 92, &wrong_title),
        Err(R4lalV2Error::InvalidLog)
    );
}

#[test]
fn offline_canonical_suite_and_reports_are_byte_identical_and_fail_closed() {
    let s1 = build_offline_canonical_suite().unwrap();
    let s2 = build_offline_canonical_suite().unwrap();
    assert!(!s1.verdict.passed);
    assert!(!s1.verdict.live_measured);
    assert_eq!(s1.verdict.comparison_mode, ComparisonMode::Matched);
    assert_eq!(s1.provenance, OFFLINE_PROVENANCE);
    assert_eq!(suite_to_json(&s1), suite_to_json(&s2));
    assert_eq!(suite_to_markdown(&s1), suite_to_markdown(&s2));
    assert!(suite_to_json(&s1).contains(SCHEMA));
    assert!(suite_to_markdown(&s1).contains("EXPERIMENTAL_PRE_LAYOUT"));

    let mut live_case = V2CaseResult {
        spec: V2Spec::asap7_xor2_1ghz_q60(),
        metrics: Some(V2Metrics {
            measured_freq_hz: 0.978e9,
            battery_fj_per_op: 0.3332,
            active_fj_per_op: 0.2472,
            rf_loss_fj_per_op: 0.085,
            divider_fj_per_op: 0.001,
            delta_star_fj_per_op: -0.0,
            delta_lc_fj_per_op: 0.0,
            energy_residual_pct: 0.0,
            phase_slips: 0,
            all_min_gap_deg: 56.8,
            all_max_gap_deg: 123.1,
            settled_min_gap_deg: 87.3,
            settled_max_gap_deg: 94.0,
            clk_min_v: -0.005,
            clk_max_v: 0.704,
            worst_rail_err_mv: 20.4,
            bad_checks: 0,
            total_checks: 9 * AluCell::Xor2Cnot.symbol_count() * 4,
            mos_instances: 340,
        }),
    };
    let cmos_case = CmosRefResult {
        spec: CmosRefSpec::asap7_1ghz(AluCell::Xor2Cnot),
        metrics: Some(CmosRefMetrics {
            energy_fj_per_op: 3.1597,
            worst_rail_err_mv: 0.006,
            mos_instances: 92,
        }),
    };
    let ok_suite = evaluate_suite(vec![live_case.clone()], vec![cmos_case.clone()]).unwrap();
    assert!(ok_suite.verdict.passed, "{:?}", ok_suite.verdict.failures);
    assert_eq!(ok_suite.verdict.comparison_mode, ComparisonMode::Matched);
    let ok_json = suite_to_json(&ok_suite);
    assert!(!ok_json.contains("-0.000000"));
    assert!(ok_json.contains("\"cmos_energy_ratio\": 9.482893"));

    live_case.metrics.as_mut().unwrap().phase_slips = 1;
    let fail_suite = evaluate_suite(vec![live_case], vec![cmos_case]).unwrap();
    assert!(!fail_suite.verdict.passed);
    assert!(!fail_suite.verdict.failures.is_empty());
}
