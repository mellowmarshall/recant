#![doc = "Adversarial fail-closed regression suite covering Round-1, Round-2, and Round-3 probes."]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::{AdiabaticCharLib, ProcessCorner, TechNode};
use recant_netlist::asta_char_tsv::{char_lib_from_tsv, char_lib_to_tsv};
use recant_netlist::asta_ingest::{
    ENGINE1_CHAR_SCHEMA, lib_from_engine1_json, parse_em3d_resonator_json, parse_engine1_char_json,
};
use recant_netlist::asta_types::{
    AstaCheckKind, AstaConfig, ClockPhaseRc, ExtractedRcNetwork, GalsCdcLink, MimTrimBankSpec,
    NetRc,
};
use recant_netlist::kernels::{AND4, TOFFOLI4};
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::r4lal::{R4lalCellKind, R4lalNetlist};
use recant_netlist::r4lal_lower::{lower_kernel_r4lal, lower_rev_circuit_r4lal};

const COIL_JSON: &str = r#"{
  "schema_version": "recant.em3d_resonator.v1",
  "entries": [
    {
      "domain": "wound_coil_1mhz",
      "id": "coil_1mhz_opt_1",
      "f_hz": 1000000.0,
      "l_h": 9.667214296493098e-05,
      "r_ac_ohm": 1.0949742392233406,
      "r_dc_ohm": 0.30870093775348084,
      "c_p_f": 3.1759908685975075e-12,
      "q_eff": 548.000611008673,
      "f_srf_hz": 9083010.916783722,
      "delta_t_k": 4.151628814597075e-05,
      "q_thermal_derated": 539.345,
      "solver_err_pct": 0.244,
      "verified_by_exact_pde": true
    }
  ]
}"#;

fn fixed_rc(net: &R4lalNetlist, copies: usize) -> ExtractedRcNetwork {
    let mut net_rc = BTreeMap::new();
    for w in &net.wires {
        net_rc.insert(
            w.id,
            NetRc {
                r_wire_ohm: 14.0,
                c_wire_f: 5.0e-15,
                c_anti_f: 7.5e-17,
            },
        );
    }
    let clock_phases = std::array::from_fn(|p| ClockPhaseRc {
        phase: p,
        r_clk_ohm: 1.8,
        c_clk_f: 4.0e-12,
        tau_elmore_s: 60.0e-12,
        c_anti_f: 1.6e-14,
    });
    ExtractedRcNetwork {
        net_rc,
        clock_phases,
        mim_trim: Some(MimTrimBankSpec {
            bits: 8,
            step_cap_f: 200.0e-15,
            base_cap_f: 50.0e-15,
        }),
        gals_links: Vec::new(),
        resonator: None,
        array_copies: copies,
    }
}

#[test]
fn asta_rejects_subthreshold_vdd_nan_zero_rc_tampered_netlists_and_bad_lib() {
    let lib = AdiabaticCharLib::gf180_r4lal_2w();
    let (_, net) = lower_kernel_r4lal(&TOFFOLI4).expect("toffoli4");
    let cfg = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    let rc = fixed_rc(&net, 64);

    for bad_vdd in [0.6, 0.3, 0.1, 0.0, -1.0, f64::NAN] {
        let mut c = cfg.clone();
        c.vdd_v = bad_vdd;
        assert!(run_asta(&net, &lib, &rc, &c).is_err(), "vdd={bad_vdd}");
    }
    let mut huge_q = cfg.clone();
    huge_q.tank_q = 2.0e5;
    assert!(run_asta(&net, &lib, &rc, &huge_q).is_err());

    let mut nan_clk = rc.clone();
    nan_clk.clock_phases[2].r_clk_ohm = f64::NAN;
    assert!(run_asta(&net, &lib, &nan_clk, &cfg).is_err());

    let mut zero_clk = rc.clone();
    zero_clk.clock_phases[0].r_clk_ohm = 0.0;
    zero_clk.clock_phases[0].c_clk_f = 0.0;
    assert!(run_asta(&net, &lib, &zero_clk, &cfg).is_err());

    let mut zero_wire = rc.clone();
    let w0 = net.cells[0].outputs[0];
    zero_wire.net_rc.insert(w0, NetRc::default());
    assert!(run_asta(&net, &lib, &zero_wire, &cfg).is_err());

    let mut missing_rc = rc.clone();
    missing_rc.net_rc.remove(&w0);
    assert!(run_asta(&net, &lib, &missing_rc, &cfg).is_err());

    let mut nan_lib = lib.clone();
    nan_lib
        .tables
        .get_mut(&(R4lalCellKind::Toffoli, ProcessCorner::Tt))
        .unwrap()
        .t_setup_s = f64::NAN;
    assert!(run_asta(&net, &nan_lib, &rc, &cfg).is_err());

    let mut neg_hold_lib = lib.clone();
    neg_hold_lib
        .tables
        .get_mut(&(R4lalCellKind::Toffoli, ProcessCorner::Ss))
        .unwrap()
        .t_hold_s = -1.0e-9;
    assert!(run_asta(&net, &neg_hold_lib, &rc, &cfg).is_err());

    let mut sine_cfg = AstaConfig::for_node_sine(TechNode::Gf180Mcu5Lm9k);
    assert!(run_asta(&net, &lib, &rc, &sine_cfg).is_err());
    sine_cfg.t_ramp_s = 100.0e-9;
    assert!(sine_cfg.validate(TechNode::Gf180Mcu5Lm9k).is_err());

    let dirty_rev = RevCircuit::from_gates(
        vec!["a".into()],
        1,
        vec![],
        1,
        vec![RevGate::Cnot {
            control: 0,
            target: 1,
        }],
    )
    .unwrap();
    let mut dirty_net = lower_rev_circuit_r4lal(&dirty_rev, "dirty").unwrap();
    assert!(!dirty_net.zero_garbage);
    assert!(run_asta(&dirty_net, &lib, &fixed_rc(&dirty_net, 4), &cfg).is_err());
    dirty_net.zero_garbage = true;
    dirty_net.dirty_scratch_bits = 0;
    assert!(run_asta(&dirty_net, &lib, &fixed_rc(&dirty_net, 4), &cfg).is_err());

    let mut dup_out = net.clone();
    dup_out.outputs[1] = dup_out.outputs[0];
    assert!(run_asta(&dup_out, &lib, &rc, &cfg).is_err());

    let mut empty_out = net.clone();
    empty_out.outputs.clear();
    assert!(run_asta(&empty_out, &lib, &rc, &cfg).is_err());

    let (_, and4) = lower_kernel_r4lal(&AND4).unwrap();
    let bad_rev = and4.simulate_reverse(&[0, 0, 1]);
    assert!(bad_rev.is_err());

    let mut sec_fault = rc.clone();
    let multi = net.cells.iter().find(|c| c.outputs.len() >= 2).unwrap();
    sec_fault.net_rc.insert(
        multi.outputs[1],
        NetRc {
            r_wire_ohm: 100_000.0,
            c_wire_f: 1.0e-9,
            c_anti_f: 0.0,
        },
    );
    let rep = run_asta(&net, &lib, &sec_fault, &cfg).unwrap();
    assert!(!rep.passed);
    assert!(
        rep.violations
            .iter()
            .any(|v| v.kind == AstaCheckKind::RampCompletion)
    );
    assert!(
        rep.violations
            .iter()
            .any(|v| v.kind == AstaCheckKind::RecoveryTiming)
    );
}

#[test]
fn ingestion_tsv_srf_cdc_and_commuting_padding_fail_closed() {
    assert!(parse_engine1_char_json("{}").is_err());
    assert!(lib_from_engine1_json("{}").is_err());
    assert!(parse_em3d_resonator_json("{}").is_err());

    let unknown_cell_with_valid = format!(
        r#"{{
          "schema_version": "{ENGINE1_CHAR_SCHEMA}",
          "pdk": "gf180",
          "corner": "TT",
          "temp_c": 27.0,
          "vdd_v": 1.9,
          "f_clk_hz": 1.0e6,
          "t_ramp_s": 250.0e-9,
          "waveform": "trapezoid",
          "scope": "full_cell",
          "cells": [
            {{"name":"q2_fredkin","r_on_ohm":4200.0,"c_eff_f":1.1e-13,"e_adiab_j":2.7e-14,"e_leak_j":1.0e-15,"e_nonadiab_j":2.0e-15,"phase_err_deg":0.04,"spice_ref_err_pct":0.5,"ledger_residual_pct":0.1}},
            {{"name":"R4LAL_2W_Q2_RSRAM","r_on_ohm":4200.0,"c_eff_f":1.1e-13,"e_adiab_j":2.7e-14,"e_leak_j":1.0e-15,"e_nonadiab_j":2.0e-15,"phase_err_deg":0.04,"spice_ref_err_pct":0.5,"ledger_residual_pct":0.1}}
          ]
        }}"#
    );
    assert!(lib_from_engine1_json(&unknown_cell_with_valid).is_err());

    let dup_alias = unknown_cell_with_valid
        .replace("\"q2_fredkin\"", "\"maj\"")
        .replace("\"R4LAL_2W_Q2_RSRAM\"", "\"cuccaro_maj\"");
    assert!(lib_from_engine1_json(&dup_alias).is_err());

    let missing_quality = format!(
        r#"{{
          "schema_version": "{ENGINE1_CHAR_SCHEMA}",
          "pdk": "gf180",
          "corner": "TT",
          "temp_c": 27.0,
          "vdd_v": 1.9,
          "f_clk_hz": 1.0e6,
          "t_ramp_s": 250.0e-9,
          "cells": [{{"name":"q2_fredkin","r_on_ohm":4200.0,"c_eff_f":1.1e-13,"e_adiab_j":2.7e-14,"e_leak_j":1.0e-15,"e_nonadiab_j":2.0e-15}}]
        }}"#
    );
    assert!(parse_engine1_char_json(&missing_quality).is_err());

    for bad_phase in [180.0, -9999.0] {
        let bad = unknown_cell_with_valid
            .replace("\"R4LAL_2W_Q2_RSRAM\"", "\"r4lal2w_buf\"")
            .replace("0.04", &format!("{bad_phase}"));
        assert!(parse_engine1_char_json(&bad).is_err());
    }
    let bad_scope = unknown_cell_with_valid
        .replace("\"R4LAL_2W_Q2_RSRAM\"", "\"r4lal2w_buf\"")
        .replace("\"scope\": \"full_cell\",", "\"scope\": \"per_wafer\",");
    assert!(parse_engine1_char_json(&bad_scope).is_err());
    let missing_scope = unknown_cell_with_valid
        .replace("\"R4LAL_2W_Q2_RSRAM\"", "\"r4lal2w_buf\"")
        .replace("\"scope\": \"full_cell\",", "");
    assert!(parse_engine1_char_json(&missing_scope).is_err());
    let ambig_scope = unknown_cell_with_valid
        .replace("\"R4LAL_2W_Q2_RSRAM\"", "\"r4lal2w_buf\"")
        .replace(
            "\"scope\": \"full_cell\",",
            "\"scope\": \"per phase stage (not full cell)\",",
        );
    assert!(parse_engine1_char_json(&ambig_scope).is_err());

    let dup_key = COIL_JSON.replace(
        "\"verified_by_exact_pde\": true",
        "\"verified_by_exact_pde\": false, \"verified_by_exact_pde\": true",
    );
    assert!(parse_em3d_resonator_json(&dup_key).is_err());
    assert!(parse_em3d_resonator_json(&COIL_JSON.replace("true", "false")).is_err());
    assert!(
        parse_em3d_resonator_json(&COIL_JSON.replace("3.1759908685975075e-12", "0.0")).is_err()
    );
    assert!(parse_em3d_resonator_json(&COIL_JSON.replace("0.30870093775348084", "2.5")).is_err());

    let lib = AdiabaticCharLib::gf180_r4lal_2w();
    let tsv = char_lib_to_tsv(&lib);
    for forged in [
        "[S] FAKE_UPGRADE",
        "[s] lowercase_upgrade",
        "MEASURED_SILICON",
        "measured_silicon_gf180",
    ] {
        assert!(
            char_lib_from_tsv(TechNode::Gf180Mcu5Lm9k, forged, &tsv).is_err(),
            "forged provenance {forged} must fail"
        );
    }
    let mut bad_row2_lines: Vec<String> = tsv.lines().map(String::from).collect();
    let row_idx = bad_row2_lines
        .iter()
        .position(|l| l.starts_with("r4lal2w_buf\tTT\t"))
        .unwrap()
        + 1;
    bad_row2_lines[row_idx] = bad_row2_lines[row_idx].replacen("2.000000e-9", "NaN", 1);
    assert!(
        char_lib_from_tsv(
            TechNode::Gf180Mcu5Lm9k,
            "[I] BAD_ROW2",
            &bad_row2_lines.join("\n")
        )
        .is_err()
    );

    let (_, net) = lower_kernel_r4lal(&TOFFOLI4).unwrap();
    let cfg = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    let mut coil = parse_em3d_resonator_json(COIL_JSON)
        .unwrap()
        .entries
        .remove(0);
    coil.f_srf_hz = 3.6e6;
    coil.c_p_f = 1.0 / ((2.0 * PI * 3.3e6).powi(2) * coil.l_h);
    let mut rc_srf = fixed_rc(&net, 64);
    rc_srf.resonator = Some(coil);
    let srf_rep = run_asta(&net, &lib, &rc_srf, &cfg).unwrap();
    assert!(!srf_rep.passed);
    assert!(srf_rep.violations.iter().any(
        |v| v.kind == AstaCheckKind::ResonantQBreakeven && v.detail.contains("LC-derived SRF")
    ));

    let mut rc_cdc_fast = fixed_rc(&net, 64);
    rc_cdc_fast.gals_links = vec![GalsCdcLink {
        name: "tight_fast_dst".into(),
        src_island: "a".into(),
        dst_island: "b".into(),
        src_freq_hz: 1.0e6,
        dst_freq_hz: 1.0e6,
        max_freq_drift_ppm: 10_000.0,
        fifo_depth: 16,
        sync_stages: 2,
        link_delay_s: 995.0e-9,
        burst_words: 16,
    }];
    let rep_cdc_fast = run_asta(&net, &lib, &rc_cdc_fast, &cfg).unwrap();
    assert!(!rep_cdc_fast.passed);
    assert!(rep_cdc_fast.gals_cdc[0].sync_slack_s < 0.0);

    for src_f in [1.0e9, 2.0e6] {
        let mut rc_cdc = fixed_rc(&net, 64);
        rc_cdc.gals_links = vec![GalsCdcLink {
            name: "overflow".into(),
            src_island: "fast".into(),
            dst_island: "slow".into(),
            src_freq_hz: src_f,
            dst_freq_hz: 1.0e6,
            max_freq_drift_ppm: 100.0,
            fifo_depth: 4,
            sync_stages: 2,
            link_delay_s: 10.0e-9,
            burst_words: 128,
        }];
        let r = run_asta(&net, &lib, &rc_cdc, &cfg).unwrap();
        assert!(!r.passed);
        assert!(r.gals_cdc[0].required_fifo_depth >= 68);
    }

    let mut shared_ctrl_pad = vec![RevGate::Cnot {
        control: 0,
        target: 3,
    }];
    for _ in 0..64 {
        shared_ctrl_pad.push(RevGate::Cnot {
            control: 0,
            target: 1,
        });
        shared_ctrl_pad.push(RevGate::Cnot {
            control: 0,
            target: 2,
        });
        shared_ctrl_pad.push(RevGate::Cnot {
            control: 0,
            target: 1,
        });
        shared_ctrl_pad.push(RevGate::Cnot {
            control: 0,
            target: 2,
        });
    }
    let pad_rev = RevCircuit::from_gates(
        vec!["a".into(), "b".into(), "c".into(), "d".into()],
        1,
        vec![],
        0,
        shared_ctrl_pad,
    )
    .unwrap();
    let pad_net = lower_rev_circuit_r4lal(&pad_rev, "shared_ctrl_pad").unwrap();
    assert_eq!(pad_net.metrics.useful_logic_ops, 1);
}
