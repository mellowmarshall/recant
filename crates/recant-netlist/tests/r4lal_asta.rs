#![doc = "Real Engine 1/2 payloads and live ngspice 45.2 GF180MCU BSIM4 multi-corner A-STA signoff tests."]

use std::collections::BTreeMap;

use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::{AdiabaticCharLib, ClockWaveform, ProcessCorner, TechNode};
use recant_netlist::asta_char_tsv::{char_lib_from_tsv, char_lib_to_tsv};
use recant_netlist::asta_ingest::{
    ENGINE1_CHAR_SCHEMA, ENGINE2_RESONATOR_SCHEMA, Em3dResonatorEntry, Engine1Scope,
    lib_from_engine1_json, lib_from_engine1_json_hybrid, lib_from_engine1_payloads,
    parse_em3d_resonator_json, parse_engine1_char_json,
};
use recant_netlist::asta_report::{ASTA_SCHEMA_VERSION, asta_to_json, asta_to_markdown};
use recant_netlist::asta_types::{
    AstaConfig, ClockPhaseRc, ExtractedRcNetwork, GalsCdcLink, MimTrimBankSpec, NetRc,
};
use recant_netlist::kernels::ADDER;
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::optical_synth::synthesize_module;
use recant_netlist::r4lal::{R4lalCellKind, R4lalNetlist};
use recant_netlist::r4lal_lower::lower_rev_circuit_r4lal;

const ENGINE2_COIL_1MHZ_OPT1_JSON: &str = r#"{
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

const ENGINE1_ROUND2_FREDKIN_TT_JSON: &str = r#"{
  "schema_version": "recant.asta_char.v1",
  "pdk": "gf180",
  "corner": "TT",
  "temp_c": 27,
  "vdd_v": 1.9,
  "f_clk_hz": 1000000.0,
  "t_ramp_s": 5e-07,
  "waveform": "sine",
  "scope": "mean per phase stage per cycle, four stages per Fredkin tile",
  "cells": [
    {
      "name": "q2_fredkin",
      "r_on_ohm": 63418.820160020136,
      "c_eff_f": 7.099302299913816e-14,
      "e_adiab_j": 4.615478056048141e-15,
      "e_leak_j": 2.7575303191651298e-18,
      "e_nonadiab_j": 1.8578153152852294e-17,
      "phase_err_deg": 3.150061188695951e-05,
      "spice_ref_err_pct": 0.17627842844739616,
      "ledger_residual_pct": 0.18591457022081315
    }
  ]
}"#;

fn fixed_clock_island_rc(
    net: &R4lalNetlist,
    array_copies: usize,
    fixed_c_clk_f: f64,
    resonator: Option<Em3dResonatorEntry>,
) -> ExtractedRcNetwork {
    let mut net_rc = BTreeMap::new();
    for w in &net.wires {
        let c_wire_f = 5.0e-15;
        net_rc.insert(
            w.id,
            NetRc {
                r_wire_ohm: 14.0,
                c_wire_f,
                c_anti_f: c_wire_f * 0.015,
            },
        );
    }
    let clock_phases = std::array::from_fn(|p| ClockPhaseRc {
        phase: p,
        r_clk_ohm: 1.8,
        c_clk_f: fixed_c_clk_f,
        tau_elmore_s: 60.0e-12,
        c_anti_f: fixed_c_clk_f * 0.004,
    });
    ExtractedRcNetwork {
        net_rc,
        clock_phases,
        mim_trim: Some(MimTrimBankSpec {
            bits: 8,
            step_cap_f: 200.0e-15,
            base_cap_f: 50.0e-15,
        }),
        gals_links: vec![GalsCdcLink {
            name: "island0_to_island1".into(),
            src_island: "mac_tile_0".into(),
            dst_island: "mac_tile_1".into(),
            src_freq_hz: 1.0e6,
            dst_freq_hz: 1.0e6,
            max_freq_drift_ppm: 500.0,
            fifo_depth: 8,
            sync_stages: 2,
            link_delay_s: 15.0e-9,
            burst_words: 64,
        }],
        resonator,
        array_copies,
    }
}

type LiveCellRow = (&'static str, f64, f64, f64, f64, f64);

fn live_ngspice_corner_json(
    corner: &str,
    temp_c: f64,
    waveform: &str,
    t_ramp_s: f64,
    rows: &[LiveCellRow],
) -> String {
    let entries: Vec<String> = rows
        .iter()
        .map(|&(name, r_on, c_eff, e_ad, e_lk, e_na)| {
            format!(
                r#"{{"name":"{name}","r_on_ohm":{r_on},"c_eff_f":{c_eff},"e_adiab_j":{e_ad},"e_leak_j":{e_lk},"e_nonadiab_j":{e_na},"phase_err_deg":0.02,"spice_ref_err_pct":0.0,"ledger_residual_pct":0.0}}"#
            )
        })
        .collect();
    format!(
        r#"{{"schema_version":"{ENGINE1_CHAR_SCHEMA}","pdk":"gf180mcu_5lm_9k","corner":"{corner}","temp_c":{temp_c},"vdd_v":1.9,"f_clk_hz":1.0e6,"t_ramp_s":{t_ramp_s},"waveform":"{waveform}","scope":"full_cell","cells":[{}]}}"#,
        entries.join(",")
    )
}

const LIVE_NGSPICE_SINE_FREDKIN_TT: &[LiveCellRow] = &[(
    "q2_fredkin",
    32_478.6,
    6.9553e-14,
    2.0893e-16,
    4.5986e-17,
    1.2530e-14,
)];
const LIVE_NGSPICE_SINE_FREDKIN_SS: &[LiveCellRow] = &[(
    "q2_fredkin",
    141_843.6,
    6.7074e-14,
    5.2193e-16,
    0.0,
    1.1677e-14,
)];
const LIVE_NGSPICE_SINE_FREDKIN_FF: &[LiveCellRow] = &[(
    "q2_fredkin",
    20_307.6,
    7.4793e-14,
    1.4193e-16,
    5.8883e-15,
    1.4751e-14,
)];

const LIVE_NGSPICE_TRAP_TT: &[LiveCellRow] = &[
    (
        "r4lal2w_buf",
        24_747.8,
        1.8529e-14,
        5.4949e-17,
        1.6210e-18,
        1.8101e-16,
    ),
    (
        "r4lal2w_inv",
        24_747.8,
        1.8529e-14,
        5.4949e-17,
        1.6210e-18,
        1.8101e-16,
    ),
    (
        "r4lal2w_swap",
        24_747.8,
        3.7058e-14,
        1.0992e-16,
        3.3394e-18,
        3.6150e-16,
    ),
    (
        "xor2_cnot",
        32_478.6,
        4.7737e-14,
        1.4869e-16,
        7.6435e-17,
        8.4994e-15,
    ),
    (
        "r4lal2w_toffoli",
        39_654.6,
        7.4885e-14,
        2.4397e-16,
        1.6282e-16,
        1.6551e-14,
    ),
    (
        "q2_fredkin",
        32_478.6,
        7.7019e-14,
        2.4600e-16,
        1.5565e-16,
        1.6802e-14,
    ),
    (
        "cuccaro_maj",
        39_654.6,
        1.0502e-13,
        4.2827e-16,
        3.3950e-16,
        3.6140e-14,
    ),
];
const LIVE_NGSPICE_TRAP_SS: &[LiveCellRow] = &[
    (
        "r4lal2w_buf",
        95_491.0,
        1.8287e-14,
        1.5493e-16,
        0.0,
        4.3266e-16,
    ),
    (
        "r4lal2w_inv",
        95_491.0,
        1.8287e-14,
        1.5884e-16,
        0.0,
        3.9358e-16,
    ),
    (
        "r4lal2w_swap",
        95_491.0,
        3.6575e-14,
        3.0979e-16,
        0.0,
        8.6539e-16,
    ),
    (
        "xor2_cnot",
        141_843.6,
        4.6465e-14,
        4.3296e-16,
        0.0,
        7.7537e-15,
    ),
    (
        "r4lal2w_toffoli",
        180_696.9,
        7.2624e-14,
        6.8596e-16,
        0.0,
        1.4551e-14,
    ),
    (
        "q2_fredkin",
        141_843.6,
        7.4685e-14,
        7.1751e-16,
        0.0,
        1.5069e-14,
    ),
    (
        "cuccaro_maj",
        180_696.9,
        1.0071e-13,
        1.1975e-15,
        1.7898e-16,
        3.0880e-14,
    ),
];
const LIVE_NGSPICE_TRAP_FF: &[LiveCellRow] = &[
    (
        "r4lal2w_buf",
        15_877.9,
        1.9391e-14,
        3.6235e-17,
        1.7450e-15,
        1.0617e-16,
    ),
    (
        "r4lal2w_inv",
        15_877.9,
        1.9391e-14,
        3.6237e-17,
        1.7450e-15,
        1.0615e-16,
    ),
    (
        "r4lal2w_swap",
        15_877.9,
        3.8783e-14,
        7.2510e-17,
        3.4901e-15,
        2.1193e-16,
    ),
    (
        "xor2_cnot",
        20_307.6,
        5.1161e-14,
        6.1074e-17,
        4.1175e-15,
        1.0589e-14,
    ),
    (
        "r4lal2w_toffoli",
        24_562.8,
        8.0633e-14,
        9.0016e-17,
        6.2516e-15,
        2.0881e-14,
    ),
    (
        "q2_fredkin",
        20_307.6,
        8.3033e-14,
        8.6672e-17,
        6.4874e-15,
        2.1082e-14,
    ),
    (
        "cuccaro_maj",
        24_562.8,
        1.1434e-13,
        1.3614e-16,
        7.0587e-15,
        4.5629e-14,
    ),
];

#[test]
fn real_engine1_round2_fredkin_and_live_ngspice_energies_signoff_with_fixed_clock_load() {
    let e2 = parse_em3d_resonator_json(ENGINE2_COIL_1MHZ_OPT1_JSON).expect("real engine2 coil");
    assert_eq!(e2.schema_version, ENGINE2_RESONATOR_SCHEMA);
    let coil = e2.entries[0].clone();

    let (e1_tt_lib, tt_fredkin) =
        lib_from_engine1_json(ENGINE1_ROUND2_FREDKIN_TT_JSON).expect("real round2_fredkin");
    assert_eq!(tt_fredkin.waveform, ClockWaveform::Sine);
    assert_eq!(tt_fredkin.scope, Engine1Scope::PerPhaseStage);
    assert!(e1_tt_lib.provenance.starts_with("[S] ENGINE1_JSON"));
    let single_stage_e = tt_fredkin.cells[0].e_adiab_j;
    let scaled_e = e1_tt_lib
        .table(R4lalCellKind::Fredkin, ProcessCorner::Tt)
        .unwrap()
        .samples[0]
        .e_adiab_j;
    assert!((scaled_e - 2.0 * single_stage_e).abs() < 1e-21);

    let (hybrid_lib, _) =
        lib_from_engine1_json_hybrid(ENGINE1_ROUND2_FREDKIN_TT_JSON).expect("hybrid engine1");
    assert!(
        hybrid_lib
            .provenance
            .starts_with("[I] HYBRID_ENGINE1_PLUS_ANALYTICAL_ESTIMATE")
    );

    let sine_tt = parse_engine1_char_json(&live_ngspice_corner_json(
        "TT",
        27.0,
        "sine",
        500.0e-9,
        LIVE_NGSPICE_SINE_FREDKIN_TT,
    ))
    .unwrap();
    let sine_ss = parse_engine1_char_json(&live_ngspice_corner_json(
        "SS",
        -40.0,
        "sine",
        500.0e-9,
        LIVE_NGSPICE_SINE_FREDKIN_SS,
    ))
    .unwrap();
    let sine_ff = parse_engine1_char_json(&live_ngspice_corner_json(
        "FF",
        125.0,
        "sine",
        500.0e-9,
        LIVE_NGSPICE_SINE_FREDKIN_FF,
    ))
    .unwrap();
    let sine_lib =
        lib_from_engine1_payloads(&[sine_tt, sine_ss, sine_ff]).expect("live ngspice sine lib");
    assert!(sine_lib.provenance.starts_with("[S] ENGINE1_JSON"));

    let fredkin_4stage = RevCircuit::from_gates(
        vec!["c".into(), "a".into(), "b".into()],
        1,
        vec![],
        0,
        vec![
            RevGate::Fredkin {
                control: 0,
                a: 1,
                b: 2,
            },
            RevGate::Fredkin {
                control: 1,
                a: 0,
                b: 2,
            },
            RevGate::Fredkin {
                control: 2,
                a: 0,
                b: 1,
            },
            RevGate::Fredkin {
                control: 0,
                a: 1,
                b: 2,
            },
        ],
    )
    .expect("4-stage fredkin");
    let fnet = lower_rev_circuit_r4lal(&fredkin_4stage, "fredkin_ring4").expect("lower fredkin");
    let rc_fredkin = fixed_clock_island_rc(&fnet, 512, 215.0e-12, Some(coil.clone()));
    let cfg_sine = AstaConfig::for_node_sine(TechNode::Gf180Mcu5Lm9k);
    let rep_fredkin = run_asta(&fnet, &sine_lib, &rc_fredkin, &cfg_sine).expect("fredkin asta");
    assert!(
        rep_fredkin.passed,
        "fredkin violations: {:?}",
        rep_fredkin.violations
    );
    assert!(rep_fredkin.resonant_q.cmos_advantage_x > 2.0);

    let p_tt = parse_engine1_char_json(&live_ngspice_corner_json(
        "TT",
        27.0,
        "trapezoid",
        250.0e-9,
        LIVE_NGSPICE_TRAP_TT,
    ))
    .unwrap();
    let p_ss = parse_engine1_char_json(&live_ngspice_corner_json(
        "SS",
        -40.0,
        "trapezoid",
        250.0e-9,
        LIVE_NGSPICE_TRAP_SS,
    ))
    .unwrap();
    let p_ff = parse_engine1_char_json(&live_ngspice_corner_json(
        "FF",
        125.0,
        "trapezoid",
        250.0e-9,
        LIVE_NGSPICE_TRAP_FF,
    ))
    .unwrap();
    let trap_lib = lib_from_engine1_payloads(&[p_tt, p_ss, p_ff]).expect("strict ngspice lib");

    let adder = synthesize_module(&ADDER.module().unwrap(), ADDER.width, &[]).unwrap();
    let adder_net = lower_rev_circuit_r4lal(&adder, ADDER.name).expect("adder4");
    let rc_adder = fixed_clock_island_rc(&adder_net, 128, 160.0e-12, Some(coil));
    let cfg_trap = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    let rep_adder = run_asta(&adder_net, &trap_lib, &rc_adder, &cfg_trap).expect("adder asta");
    assert!(
        rep_adder.passed,
        "adder violations: {:?}",
        rep_adder.violations
    );
    assert!(rep_adder.resonant_q.cmos_advantage_x > 1.2);

    let json = asta_to_json(&rep_adder);
    assert!(json.contains(ASTA_SCHEMA_VERSION));
    assert!(json.contains("\"passed\":true"));
    assert!(asta_to_markdown(&rep_adder).contains("PASS"));

    let lib = AdiabaticCharLib::gf180_r4lal_2w();
    assert!(lib.provenance.starts_with("[I] ANALYTICAL_ESTIMATE"));
    let tsv = char_lib_to_tsv(&lib);
    let parsed =
        char_lib_from_tsv(TechNode::Gf180Mcu5Lm9k, "[I] TSV_ROUNDTRIP", &tsv).expect("tsv");
    assert_eq!(parsed.tables.len(), lib.tables.len());
    let ff_125 = parsed
        .table(R4lalCellKind::Cnot, ProcessCorner::Ff)
        .unwrap()
        .evaluate(1.9, 125.0, 250.0e-9, 1.0e-6, 0.0, 0.0, false)
        .unwrap();
    let tt_125 = parsed
        .table(R4lalCellKind::Cnot, ProcessCorner::Tt)
        .unwrap()
        .evaluate(1.9, 125.0, 250.0e-9, 1.0e-6, 0.0, 0.0, false)
        .unwrap();
    let ss_125 = parsed
        .table(R4lalCellKind::Cnot, ProcessCorner::Ss)
        .unwrap()
        .evaluate(1.9, 125.0, 250.0e-9, 1.0e-6, 0.0, 0.0, false)
        .unwrap();
    assert!(ff_125.leakage_w > tt_125.leakage_w * 3.0);
    assert!(tt_125.leakage_w > ss_125.leakage_w * 3.0);
    assert_eq!(tt_125.e_load_j, 0.0);
}
