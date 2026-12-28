#![doc = "Fail-closed autonomous raw waveform analysis, phase-slip detection, and ledger integrity tests."]

use std::f64::consts::PI;

use recant_spice::r4lal_v2::*;

fn encode_raw(vars: &[&str], rows: &[Vec<f64>]) -> Vec<u8> {
    let mut header = format!(
        "Title: synthetic_auto\nFlags: real\nNo. Variables: {}\nNo. Points: {}\nVariables:\n",
        vars.len(),
        rows.len()
    );
    for (i, v) in vars.iter().enumerate() {
        header.push_str(&format!("\t{i}\t{v}\tvoltage\n"));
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
fn raw_format_and_cmos_parser_enforce_duplicate_time_and_strict_window_bounds() {
    let dup_rows = vec![vec![0.0, 0.1, 0.2]; 12];
    let mut fixed_dup = dup_rows;
    for (i, r) in fixed_dup.iter_mut().enumerate() {
        r[0] = i as f64 * 1.0e-9;
    }
    assert_eq!(
        parse_raw_bytes(&encode_raw(&["time", "v(p0)", "v(p0)"], &fixed_dup)),
        Err(R4lalV2Error::InvalidRaw("duplicate variable name"))
    );

    let mut neg_t = vec![vec![0.0, 0.1]; 12];
    for (i, r) in neg_t.iter_mut().enumerate() {
        r[0] = (i as f64 - 1.0) * 1.0e-9;
    }
    assert_eq!(
        parse_raw_bytes(&encode_raw(&["time", "v(p0)"], &neg_t)),
        Err(R4lalV2Error::InvalidRaw("negative initial time"))
    );

    let spec = CmosRefSpec::gf180_1p2v(AluCell::Xor2Cnot);
    let title = spec.deck_title();
    let bad_at = format!(
        "Circuit: * {title}\n\
         cm_tstop = 1.400000e-05 at= nan\n\
         cm_vdd_e = 1.800000e-12 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_ck_e = 2.000000e-13 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_err = 1.000000e-06\n\
         cm_ops = 1.800000e+01\n\
         ngspice-45.2 done\n"
    );
    assert_eq!(
        parse_cmos_ref_log(&spec, 92, &bad_at),
        Err(R4lalV2Error::InvalidMeasurement("at"))
    );

    let tiny_shift = bad_at
        .replace("at= nan", "at= 1.400000e-05")
        .replace("2.250000e-06", "2.250050e-06");
    assert_eq!(
        parse_cmos_ref_log(&spec, 92, &tiny_shift),
        Err(R4lalV2Error::InvalidMeasurement("cm_vdd_e"))
    );
}

#[test]
fn autonomous_analyzer_verifies_quadrature_lock_ledger_and_catches_slips_and_leaks() {
    let mut spec = V2Spec::asap7_xor2_1ghz_q60();
    spec.total_cycles = 8;
    spec.measure_start_cycle = 2;
    spec.measure_end_cycle = 6;
    spec.copies = 1;
    let built = build_symbolic_v2_deck(&spec).unwrap();
    let tanks = built.tanks.unwrap();

    let mut vars: Vec<String> = [
        "time", "v(bat)", "v(star)", "v(init)", "i(vbat)", "i(vam)", "i(vos)", "i(vbu)",
        "i(vport)", "v(p0)", "v(p1)", "v(p2)", "v(p3)", "i(l0)", "i(l1)", "i(l2)", "i(l3)",
        "i(vclk0)", "i(vclk1)", "i(vclk2)", "i(vclk3)", "i(vact0)", "i(vact1)", "i(vact2)",
        "i(vact3)",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for sym in &built.symbols {
        vars.push(format!("v({})", sym.hi));
        vars.push(format!("v({})", sym.lo));
    }

    let tper = 1.0 / spec.freq_hz;
    let om = 2.0 * PI * spec.freq_hz;
    let vdd = spec.vdd_v;
    let v_star = 0.5 * vdd;
    let n_pts = 801usize;

    let build_rows = |slip_mode: u8, leak_a: f64| -> Vec<Vec<f64>> {
        let mut rows = Vec::with_capacity(n_pts);
        for idx in 0..n_pts {
            let t = (idx as f64 / (n_pts - 1) as f64) * spec.total_cycles as f64 * tper;
            let init_v = if t < 0.17 * tper { vdd } else { 0.0 };
            let mut p = [0.0f64; 4];
            for (k, slot) in p.iter_mut().enumerate() {
                let ph = -(k as f64) * PI * 0.5;
                let mut val = v_star + v_star * (om * t + ph).sin();
                if slip_mode == 1 && k == 1 && t > 3.0 * tper && t < 4.0 * tper {
                    val = 0.0;
                } else if slip_mode == 2 && t > 3.0 * tper && t < 4.0 * tper {
                    if k == 2 {
                        val = 0.0;
                    } else if k == 1 && t > 3.30 * tper && t < 3.45 * tper {
                        val = 0.0;
                    }
                }
                *slot = val;
            }
            let p_div_w = ((vdd - v_star).powi(2) + v_star * v_star) / built.r_star_ohm;
            let mut p_rf_w = 0.0;
            for (k, tk) in tanks.iter().enumerate() {
                let dv = p[k] - v_star;
                p_rf_w += (dv * dv) / tk.rp_ohm;
            }
            let i_am = 1.0e-6;
            let i_bat = -((p_div_w + p_rf_w) / vdd + i_am + leak_a);
            let mut row = Vec::with_capacity(vars.len());
            row.extend([t, vdd, v_star, init_v, i_bat, i_am, 0.0, 0.0, 0.0]);
            row.extend(p);
            row.extend([0.0; 12]);
            for sym in &built.symbols {
                let cyc_f = (t / tper - 1.0 - 0.25 * sym.stage as f64).floor();
                let cyc = cyc_f.max(0.0) as usize;
                let bits = expected_xor2_stage(spec.init_word, cyc, sym.stage);
                let act = match sym.key {
                    SymbolKey::Indexed { bit, ctrl, val } => {
                        is_q2_or_xor2_active(sym.stage, bit, ctrl, val, &bits)
                    }
                    SymbolKey::Maj { .. } => false,
                };
                let clk = p[sym.stage];
                if act {
                    row.push(clk);
                    row.push(vdd - clk);
                } else {
                    row.push(0.0);
                    row.push(vdd);
                }
            }
            rows.push(row);
        }
        rows
    };

    let name_refs: Vec<&str> = vars.iter().map(String::as_str).collect();
    let raw_ok = parse_raw_bytes(&encode_raw(&name_refs, &build_rows(0, 0.0))).unwrap();
    let m_ok = analyze_v2_raw(&spec, &built, &raw_ok).unwrap();
    assert_eq!(m_ok.phase_slips, 0);
    assert_eq!(m_ok.bad_checks, 0);
    assert!(
        m_ok.energy_residual_pct < 0.01,
        "res={}",
        m_ok.energy_residual_pct
    );
    assert!((m_ok.min_gap_deg - 90.0).abs() < 0.5);
    assert!((m_ok.max_gap_deg - 90.0).abs() < 0.5);

    let raw_slip = parse_raw_bytes(&encode_raw(&name_refs, &build_rows(1, 0.0))).unwrap();
    let m_slip = analyze_v2_raw(&spec, &built, &raw_slip).unwrap();
    assert!(m_slip.phase_slips > 0);

    let raw_double_drop = parse_raw_bytes(&encode_raw(&name_refs, &build_rows(2, 0.0))).unwrap();
    let m_dd = analyze_v2_raw(&spec, &built, &raw_double_drop).unwrap();
    assert!(m_dd.phase_slips > 0);

    let raw_leak = parse_raw_bytes(&encode_raw(&name_refs, &build_rows(0, 5.0e-5))).unwrap();
    let m_leak = analyze_v2_raw(&spec, &built, &raw_leak).unwrap();
    assert!(m_leak.energy_residual_pct > 5.0);

    let bad_suite = evaluate_suite(
        vec![V2CaseResult {
            spec: spec.clone(),
            metrics: Some(m_leak),
        }],
        vec![],
    )
    .unwrap();
    assert!(!bad_suite.verdict.passed);

    let mut malformed = m_ok;
    malformed.clk_min_v = 0.8;
    malformed.clk_max_v = 0.2;
    let bad_bounds = evaluate_suite(
        vec![V2CaseResult {
            spec,
            metrics: Some(malformed),
        }],
        vec![],
    )
    .unwrap();
    assert!(!bad_bounds.verdict.passed);
}
