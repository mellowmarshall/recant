//! Default Tier 1 tests for `recant_spice::schedule_signoff` (runs without `ngspice`).

use std::ffi::OsStr;
use std::fs;

use recant_spice::schedule_signoff::{
    ANALYTICAL_PROVENANCE, ClockFamily, MAX_CANDIDATES, MAX_HTREE_STAGES, MAX_SIM_CYCLES,
    MAX_STEPS_PER_CYCLE, ResonantTankSpec, SCHEMA_VERSION, SPICE_PROVENANCE, ScheduleCandidate,
    ScheduleKind, SignoffBenchmark, SignoffError, analyze_candidate, canonical_benchmarks,
    emit_deck, fft8_q15_butterfly_2lal, fft8_q15_butterfly_s2lal, locate_ngspice_in,
    multi_island_hybrid_bond, parse_spice_measurements, ripple_carry_adder_2lal,
    run_benchmark_analytical, run_suite_analytical, run_suite_spice, suite_to_json,
    suite_to_markdown, validate_deck,
};

fn synth_spice_output(bench: &SignoffBenchmark, cand: &ScheduleCandidate, scale: f64) -> String {
    let mut out = String::new();
    let period = 1.0 / bench.tank.freq_hz;
    let e_sup = 5.0e-12 * scale;
    let e_mid = 1.0e-13 * scale;
    out.push_str(&format!("e_sup = {e_sup:.9e}\n"));
    out.push_str(&format!("e_mid = {e_mid:.9e}\n"));
    out.push_str(&format!("i_sup_avg = {:.9e}\n", 2.0e-5 * scale));
    out.push_str(&format!("i_sup_peak = {:.9e}\n", 8.0e-4 * scale * scale));
    out.push_str(&format!("i_sup_rms = {:.9e}\n", 1.5e-4 * scale));
    for c in 0..bench.steady_window_cycles {
        out.push_str(&format!(
            "e_cyc_{c} = {:.9e}\n",
            (e_sup + e_mid) / bench.steady_window_cycles as f64
        ));
    }
    let cross_cycle = bench.sim_cycles - 2;
    let n_a = cand.c_phase_f.len();
    for (p, &cp) in cand.c_phase_f.iter().enumerate() {
        let t_nom = (cross_cycle as f64 + p as f64 / n_a as f64) * period;
        let lag = (cp * 1e12) * 120.0e-12 * scale;
        out.push_str(&format!("il1_a{p} = 1.0e-3\nil2_a{p} = 1.0e-3\n"));
        out.push_str(&format!("vt1_a{p} = 0.35\nvt2_a{p} = 0.35\n"));
        out.push_str(&format!("tc_a{p} = {:.12e}\n", t_nom + lag));
        out.push_str(&format!("vpk_a{p} = 0.702\nvmn_a{p} = -0.001\n"));
    }
    if bench.hybrid_bridge.is_some() {
        let n_b = cand.secondary_c_phase_f.len();
        for (p, &cp) in cand.secondary_c_phase_f.iter().enumerate() {
            let t_nom = (cross_cycle as f64 + p as f64 / n_b as f64) * period;
            let lag = (cp * 1e12) * 110.0e-12 * scale;
            out.push_str(&format!("il1_b{p} = 8.0e-4\nil2_b{p} = 8.0e-4\n"));
            out.push_str(&format!("vt1_b{p} = 0.35\nvt2_b{p} = 0.35\n"));
            out.push_str(&format!("tc_b{p} = {:.12e}\n", t_nom + lag));
            out.push_str(&format!("vpk_b{p} = 0.701\nvmn_b{p} = -0.001\n"));
        }
        for k in 0..n_a {
            out.push_str(&format!("e_hb_{k} = {:.9e}\n", 2.0e-15 * scale));
        }
    }
    out
}

#[test]
fn canonical_benchmarks_validate_and_rank_monotonically() {
    let benches = canonical_benchmarks();
    assert_eq!(benches.len(), 4);
    assert_eq!(benches[0].family, ClockFamily::Lal2);
    assert_eq!(benches[1].family, ClockFamily::Lal2);
    assert_eq!(benches[2].family, ClockFamily::S2lal);
    assert_eq!(benches[3].edition, "2028");
    assert!(benches[3].hybrid_bridge.is_some());

    for bench in &benches {
        bench.validate().expect("canonical benchmark validates");
        let rep = run_benchmark_analytical(bench).expect("analytical run");
        assert!(
            rep.ranking.analytical_beats_unbalanced,
            "{} analytical ranking failed",
            bench.id
        );
        assert_eq!(rep.ranking.spice_beats_unbalanced, None);
        assert_eq!(rep.ranking.ranking_agrees, None);

        let unb = rep
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::Unbalanced)
            .expect("unbalanced");
        let bal = rep
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::PhaseBalanced)
            .expect("balanced");
        let wst = rep
            .candidates
            .iter()
            .find(|c| c.kind == ScheduleKind::WorstSkew)
            .expect("worst_skew");

        assert_eq!(bal.analytical.provenance, ANALYTICAL_PROVENANCE);
        assert!(
            bal.analytical.analytical_dissipation_fj < unb.analytical.analytical_dissipation_fj
        );
        assert!(
            unb.analytical.analytical_dissipation_fj < wst.analytical.analytical_dissipation_fj
        );
        assert!(bal.analytical.analytical_eta_recovery > unb.analytical.analytical_eta_recovery);
        assert!(unb.analytical.analytical_eta_recovery > wst.analytical.analytical_eta_recovery);
        assert!(bal.analytical.elmore_skew_ps < unb.analytical.elmore_skew_ps);
        assert!(unb.analytical.elmore_skew_ps < wst.analytical.elmore_skew_ps);
        assert!(bal.analytical.analytical_ripple_papr < unb.analytical.analytical_ripple_papr);
        assert!(unb.analytical.analytical_ripple_papr < wst.analytical.analytical_ripple_papr);
        assert!(bal.analytical.max_detuning_frac < unb.analytical.max_detuning_frac);
        assert!(unb.analytical.max_detuning_frac < wst.analytical.max_detuning_frac);
        assert!(bal.analytical.phase_load_variance_f2 < unb.analytical.phase_load_variance_f2);
        assert!(unb.analytical.phase_load_variance_f2 < wst.analytical.phase_load_variance_f2);
        assert!(bal.analytical.modulation_depth < unb.analytical.modulation_depth);
        assert!(unb.analytical.modulation_depth < wst.analytical.modulation_depth);
    }

    let rca = ripple_carry_adder_2lal();
    let bal_rca = analyze_candidate(&rca, &rca.candidates[1]).expect("rca bal");
    assert_eq!(bal_rca.elmore_skew_ps, 0.0);
    assert_eq!(bal_rca.phase_load_variance_f2, 0.0);
    assert_eq!(bal_rca.modulation_depth, 0.0);
    assert!((bal_rca.peak_to_mean_load - 1.0).abs() < 1e-12);
    assert!(bal_rca.max_detuning_frac < 1e-12);
    let expected_elmore_ps = rca.htree.r_tree_ohm * (0.5 * rca.htree.c_wire_f + 1.60e-12) * 1e12;
    assert!((bal_rca.elmore_delays_ps[0] - expected_elmore_ps).abs() < 1e-6);

    let hb = multi_island_hybrid_bond();
    let bal_hb = analyze_candidate(&hb, &hb.candidates[1]).expect("hb bal");
    assert!(
        bal_hb.analytical_eta_recovery > 0.97 && bal_hb.analytical_eta_recovery < 0.99,
        "two-island analytical eta must include secondary CMOS reference energy, got {}",
        bal_hb.analytical_eta_recovery
    );
}

#[test]
fn validation_fails_closed_on_invalid_parameters_and_loads() {
    let base = ripple_carry_adder_2lal();

    let mut bad_l = base.clone();
    bad_l.tank.l_tank_h = 0.0;
    assert!(matches!(
        bad_l.validate(),
        Err(SignoffError::InvalidParameter {
            field: "l_tank_h",
            ..
        })
    ));

    let mut nan_r = base.clone();
    nan_r.tank.r_coil_ohm = f64::NAN;
    assert!(nan_r.validate().is_err());

    let mut inf_f = base.clone();
    inf_f.tank.freq_hz = f64::INFINITY;
    assert!(inf_f.validate().is_err());

    let mut neg_v = base.clone();
    neg_v.tank.vdd_v = -0.7;
    assert!(neg_v.validate().is_err());

    let mut zero_cbal = base.clone();
    zero_cbal.tank.c_ballast_f = 0.0;
    assert!(zero_cbal.validate().is_err());

    let mut zero_rtree = base.clone();
    zero_rtree.htree.r_tree_ohm = 0.0;
    assert!(zero_rtree.validate().is_err());

    let mut zero_cwire = base.clone();
    zero_cwire.htree.c_wire_f = -1e-15;
    assert!(zero_cwire.validate().is_err());

    let mut bad_stages = base.clone();
    bad_stages.htree.stages = 0;
    assert!(bad_stages.validate().is_err());
    bad_stages.htree.stages = MAX_HTREE_STAGES + 1;
    assert!(bad_stages.validate().is_err());

    let mut bad_cycles = base.clone();
    bad_cycles.sim_cycles = 1;
    assert!(bad_cycles.validate().is_err());
    bad_cycles.sim_cycles = MAX_SIM_CYCLES + 1;
    assert!(bad_cycles.validate().is_err());

    let mut bad_win = base.clone();
    bad_win.steady_window_cycles = bad_win.sim_cycles;
    assert!(bad_win.validate().is_err());

    let mut bad_steps = base.clone();
    bad_steps.steps_per_cycle = 8;
    assert!(bad_steps.validate().is_err());
    bad_steps.steps_per_cycle = MAX_STEPS_PER_CYCLE + 1;
    assert!(bad_steps.validate().is_err());

    let mut empty = base.clone();
    empty.candidates.clear();
    assert_eq!(empty.validate(), Err(SignoffError::EmptySchedule));

    let mut dup = base.clone();
    dup.candidates[1].name = dup.candidates[0].name.clone();
    assert!(matches!(
        dup.validate(),
        Err(SignoffError::DuplicateCandidate(_))
    ));

    let mut too_many = base.clone();
    too_many.candidates = (0..=MAX_CANDIDATES)
        .map(|i| ScheduleCandidate {
            name: format!("c{i}"),
            kind: ScheduleKind::PhaseBalanced,
            c_phase_f: vec![1.6e-12; 4],
            secondary_c_phase_f: Vec::new(),
        })
        .collect();
    assert!(matches!(
        too_many.validate(),
        Err(SignoffError::TooManyCandidates { .. })
    ));

    let mut bad_2lal_len = base.clone();
    bad_2lal_len.candidates[0].c_phase_f = vec![1.6e-12; 3];
    assert!(matches!(
        bad_2lal_len.validate(),
        Err(SignoffError::PhaseCountMismatch {
            island: "primary",
            expected: 4,
            actual: 3
        })
    ));

    let mut bad_s2lal_len = fft8_q15_butterfly_s2lal();
    bad_s2lal_len.candidates[0].c_phase_f = vec![1.5e-12; 4];
    assert!(matches!(
        bad_s2lal_len.validate(),
        Err(SignoffError::PhaseCountMismatch {
            island: "primary",
            expected: 8,
            actual: 4
        })
    ));

    let mut neg_load = base.clone();
    neg_load.candidates[0].c_phase_f[2] = -1e-15;
    assert!(matches!(
        neg_load.validate(),
        Err(SignoffError::NegativePhaseLoad { phase: 2, .. })
    ));

    let mut zero_tot = base.clone();
    zero_tot.candidates[0].c_phase_f = vec![0.0; 4];
    assert!(matches!(
        zero_tot.validate(),
        Err(SignoffError::ZeroTotalPhaseLoad { .. })
    ));

    let mut hb_bad = multi_island_hybrid_bond();
    hb_bad.hybrid_bridge.as_mut().expect("hb").r_bridge_ohm = 0.0;
    assert!(hb_bad.validate().is_err());

    let mut hb_vdd = multi_island_hybrid_bond();
    hb_vdd
        .hybrid_bridge
        .as_mut()
        .expect("hb")
        .secondary_tank
        .vdd_v = 0.65;
    assert!(hb_vdd.validate().is_err());

    let mut hb_sec_len = multi_island_hybrid_bond();
    hb_sec_len.candidates[0].secondary_c_phase_f = vec![1.5e-12; 4];
    assert!(matches!(
        hb_sec_len.validate(),
        Err(SignoffError::PhaseCountMismatch {
            island: "secondary",
            expected: 8,
            actual: 4
        })
    ));

    assert!(ResonantTankSpec::tuned(0.0, 0.7, 1e-12, 1e-12, 1e-12, 45.0, 120.0).is_err());
    assert!(ResonantTankSpec::tuned(25e6, 0.7, 1e-12, 1e-12, 1e-12, 0.0, 120.0).is_err());
}

#[test]
fn deck_emission_is_deterministic_and_validator_rejects_corruptions() {
    for bench in canonical_benchmarks() {
        for cand in &bench.candidates {
            let d1 = emit_deck(&bench, cand).expect("emit deck 1");
            let d2 = emit_deck(&bench, cand).expect("emit deck 2");
            assert_eq!(d1, d2, "deck emission must be byte-identical");
            assert!(d1.deck.contains(".subckt htree_a "));
            assert!(d1.deck.contains(".ends htree_a"));
            assert!(d1.deck.contains(".ic "));
            assert!(d1.deck.contains(".tran "));
            assert!(d1.deck.ends_with(".end\n"));
            assert!(d1.summary.subckt_count >= 1);
            assert!(d1.summary.instance_count >= bench.family.phase_count());
            assert!(d1.summary.inductor_count >= bench.family.phase_count());
            assert!(d1.summary.switch_count >= bench.family.phase_count() * 2);
            assert!(d1.summary.meas_count >= 5 + bench.steady_window_cycles);
            if bench.hybrid_bridge.is_some() {
                assert_eq!(d1.summary.subckt_count, 3);
                assert_eq!(d1.hybrid_bridge_links, 4);
                assert!(d1.deck.contains(".subckt hybrid_bridge "));
                assert!(d1.deck.contains(".meas tran e_hb_0 "));
            }
        }
    }

    let bench = fft8_q15_butterfly_2lal();
    let valid = emit_deck(&bench, &bench.candidates[0]).expect("valid deck");
    assert!(validate_deck(&valid.deck).is_ok());

    let no_end = valid.deck.replace(".end\n", "");
    assert!(validate_deck(&no_end).is_err());

    let unclosed = valid.deck.replace(".ends htree_a", "* removed");
    assert!(validate_deck(&unclosed).is_err());

    let orphan_ends = format!(".ends bogus\n{}", valid.deck);
    assert!(validate_deck(&orphan_ends).is_err());

    let bad_subckt_name = valid.deck.replace(".ends htree_a", ".ends wrong_name");
    assert!(validate_deck(&bad_subckt_name).is_err());

    let has_nan = valid.deck.replace("Rht_0 root n1 ", "Rht_0 root n1 NaN ");
    assert!(validate_deck(&has_nan).is_err());

    let ic_nan = valid.deck.replacen(".ic ", ".ic v(tanka0)=NaN ", 1);
    assert!(validate_deck(&ic_nan).is_err());

    let ic_inf = valid.deck.replacen(".ic ", ".ic v(tanka0)=+Infinity ", 1);
    assert!(validate_deck(&ic_inf).is_err());
    for prefix in ["R", "C", "L"] {
        let shorted = valid
            .deck
            .replace(".end\n", &format!("{prefix}extra leafA0 leafa0 1\n.end\n"));
        assert!(
            validate_deck(&shorted).is_err(),
            "{prefix} with identical pins"
        );
    }

    let vsup_inf = valid
        .deck
        .replacen("Vsup vsup 0 DC ", "Vsup vsup 0 DC Inf ", 1);
    assert!(validate_deck(&vsup_inf).is_err());

    let neg_res = valid
        .deck
        .replacen("Rht_0 root n1 ", "Rht_0 root n1 -5.0 * ", 1);
    assert!(validate_deck(&neg_res).is_err());

    let missing_sub = valid.deck.replace("htree_a vinit=", "missing_sub vinit=");
    assert!(validate_deck(&missing_sub).is_err());

    let trailing = format!("{}Rextra a b 10\n", valid.deck);
    assert!(validate_deck(&trailing).is_err());

    let no_ic = valid
        .deck
        .lines()
        .filter(|l| !l.starts_with(".ic"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert!(validate_deck(&no_ic).is_err());
}

#[test]
fn spice_measurement_parser_validates_physics_and_fails_closed() {
    let hb = multi_island_hybrid_bond();
    let unb_cand = &hb.candidates[0];
    let bal_cand = &hb.candidates[1];
    let unb_deck = emit_deck(&hb, unb_cand).expect("unb deck");
    let bal_deck = emit_deck(&hb, bal_cand).expect("bal deck");

    let unb_raw = synth_spice_output(&hb, unb_cand, 1.3);
    let bal_raw = synth_spice_output(&hb, bal_cand, 1.0);
    let unb_m = parse_spice_measurements(&hb, unb_cand, &unb_deck, &unb_raw).expect("unb parsed");
    let bal_m = parse_spice_measurements(&hb, bal_cand, &bal_deck, &bal_raw).expect("bal parsed");

    assert_eq!(bal_m.provenance, SPICE_PROVENANCE);
    assert_eq!(bal_m.cycle_supply_energy_fj.len(), hb.steady_window_cycles);
    assert!(bal_m.hybrid_bridge_loss_fj.expect("hb loss") > 0.0);
    assert!(bal_m.e_diss_fj < unb_m.e_diss_fj);
    assert!(bal_m.i_ripple_papr < unb_m.i_ripple_papr);
    assert!(bal_m.skew_ps < unb_m.skew_ps);
    assert!(bal_m.eta_recovery > unb_m.eta_recovery);

    let missing_esup = bal_raw
        .lines()
        .filter(|l| !l.starts_with("e_sup"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        parse_spice_measurements(&hb, bal_cand, &bal_deck, &missing_esup),
        Err(SignoffError::MissingMeasurement { ref metric, .. }) if metric == "e_sup"
    ));

    super::schedule_signoff_bounds::check_measurements(&hb, bal_cand, &bal_deck, &bal_raw);
    let rounded_to_one = bal_raw
        .replace("e_sup = 5.000000000e-12", "e_sup = 1e-30")
        .replace("e_mid = 1.000000000e-13", "e_mid = 0");
    assert!(matches!(
        parse_spice_measurements(&hb, bal_cand, &bal_deck, &rounded_to_one),
        Err(SignoffError::NonFiniteMeasurement { ref metric, .. }) if metric == "eta_recovery"
    ));

    let collapsed_swing = bal_raw.replace("vpk_a0 = 0.702", "vpk_a0 = 0.01");
    assert!(matches!(
        parse_spice_measurements(&hb, bal_cand, &bal_deck, &collapsed_swing),
        Err(SignoffError::NonFiniteMeasurement { .. })
    ));

    let neg_diss = bal_raw
        .replace("e_sup = 5.000000000e-12", "e_sup = -1.0e-12")
        .replace("e_mid = 1.000000000e-13", "e_mid = -1.0e-13");
    assert!(matches!(
        parse_spice_measurements(&hb, bal_cand, &bal_deck, &neg_diss),
        Err(SignoffError::NonFiniteMeasurement { .. })
    ));
}

#[test]
fn locator_prefers_tools_dir_over_path_and_fails_closed_when_absent() {
    let tmp = std::env::temp_dir().join(format!("recant-spice-signoff-loc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let tools_bin = tmp.join("tools/bin");
    let path_bin = tmp.join("pathbin");
    fs::create_dir_all(&tools_bin).expect("tools bin");
    fs::create_dir_all(&path_bin).expect("path bin");
    let tools_ng = tools_bin.join("ngspice");
    let path_ng = path_bin.join("ngspice");
    fs::write(&tools_ng, "#!/bin/sh\n").expect("write tools ng");
    fs::write(&path_ng, "#!/bin/sh\n").expect("write path ng");

    let found_tools = locate_ngspice_in(&tmp.join("tools"), Some(path_bin.as_os_str()))
        .expect("found in tools_dir");
    assert_eq!(found_tools.source, "tools_dir");
    assert_eq!(found_tools.ngspice, tools_ng);
    assert!(matches!(
        run_suite_spice(&[], &found_tools),
        Err(SignoffError::InvalidParameter {
            field: "benchmarks",
            ..
        })
    ));

    let missing_tools = tmp.join("no_tools");
    let found_path =
        locate_ngspice_in(&missing_tools, Some(path_bin.as_os_str())).expect("fallback PATH");
    assert_eq!(found_path.source, "path");
    assert_eq!(found_path.ngspice, path_ng);

    let empty_dir = tmp.join("empty_dir");
    fs::create_dir_all(&empty_dir).expect("empty dir");
    let err = locate_ngspice_in(&missing_tools, Some(OsStr::new(&empty_dir)))
        .expect_err("must fail closed when ngspice absent");
    assert!(matches!(err, SignoffError::ToolUnavailable(_)));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn json_and_markdown_reports_escape_and_separate_provenance_deterministically() {
    let mut benches = canonical_benchmarks();
    benches[0].id = "bench|\"quote\"\\\nctrl\x07".into();
    let r1 = run_suite_analytical(&benches).expect("suite 1");
    let r2 = run_suite_analytical(&benches).expect("suite 2");
    let j1 = suite_to_json(&r1);
    let j2 = suite_to_json(&r2);
    let m1 = suite_to_markdown(&r1);
    let m2 = suite_to_markdown(&r2);

    assert_eq!(j1, j2, "JSON output must be deterministic");
    assert_eq!(m1, m2, "Markdown output must be deterministic");
    assert!(j1.contains(&format!("\"schema_version\": \"{SCHEMA_VERSION}\"")));
    assert!(j1.contains(ANALYTICAL_PROVENANCE));
    assert_eq!(r1.spice_provenance, None);
    assert!(!j1.contains(SPICE_PROVENANCE));
    assert!(j1.contains("\"spice_provenance\": null"));
    assert!(j1.contains("\"spice_executed\": false"));
    assert!(j1.contains("\\\"quote\\\"\\\\\\nctrl\\u0007"));
    assert!(!j1.contains('\x07'));

    assert!(m1.contains(ANALYTICAL_PROVENANCE));
    assert!(!m1.contains(SPICE_PROVENANCE));
    assert!(!m1.contains("[S]"));
    assert!(m1.contains("| SPICE Provenance | not executed |"));
    assert!(m1.contains("### Live Transient Signoff (Not Executed)"));
    assert!(m1.contains("- **SPICE Ranking**: not executed"));
    assert!(m1.contains("bench\\|"));
}
