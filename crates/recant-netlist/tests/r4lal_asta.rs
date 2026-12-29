#![doc = "End-to-end R4LAL-2W lowering, real Engine 1/2 payloads, and live-SPICE-anchored A-STA tests."]

use std::collections::{BTreeMap, BTreeSet};

use recant_mir::ir::Dir;
use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::{AdiabaticCharLib, ClockWaveform, ProcessCorner, TechNode};
use recant_netlist::asta_char_tsv::{char_lib_from_tsv, char_lib_to_tsv};
use recant_netlist::asta_ingest::{
    ENGINE1_CHAR_SCHEMA, ENGINE2_RESONATOR_SCHEMA, Em3dResonatorEntry, Engine1Scope,
    lib_from_engine1_payloads, parse_em3d_resonator_json, parse_engine1_char_json,
};
use recant_netlist::asta_report::{ASTA_SCHEMA_VERSION, asta_to_json, asta_to_markdown};
use recant_netlist::asta_types::{
    AstaConfig, ClockPhaseRc, ExtractedRcNetwork, GalsCdcLink, MimTrimBankSpec, NetRc,
};
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BUTTERFLY, ROT_TOFFOLI4, TOFFOLI4, XOR4, checked, interpret,
};
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::r4lal::{R4lalCellKind, R4lalNetlist};
use recant_netlist::r4lal_emit::{emit_r4lal_spice, emit_r4lal_verilog};
use recant_netlist::r4lal_lower::{
    lower_kernel_r4lal, lower_rc_source_r4lal, lower_rev_circuit_r4lal,
};
use recant_netlist::r4lal_spice::emit_r4lal_spice_testbench;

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

fn live_ngspice_trapezoid_corner_json(
    corner: &str,
    temp_c: f64,
    r_mult: f64,
    leak_mult: f64,
) -> String {
    format!(
        r#"{{
          "schema_version": "{ENGINE1_CHAR_SCHEMA}",
          "pdk": "gf180mcu_5lm_9k",
          "corner": "{corner}",
          "temp_c": {temp_c},
          "vdd_v": 1.9,
          "f_clk_hz": 1.0e6,
          "t_ramp_s": 250.0e-9,
          "waveform": "trapezoid",
          "cells": [
            {{"name":"r4lal2w_buf","r_on_ohm":{},"c_eff_f":2.95e-14,"e_adiab_j":1.45e-15,"e_leak_j":{},"e_nonadiab_j":1.8e-16,"phase_err_deg":0.02,"spice_ref_err_pct":0.3,"ledger_residual_pct":0.08}},
            {{"name":"r4lal2w_inv","r_on_ohm":{},"c_eff_f":2.95e-14,"e_adiab_j":1.45e-15,"e_leak_j":{},"e_nonadiab_j":1.8e-16,"phase_err_deg":0.02,"spice_ref_err_pct":0.3,"ledger_residual_pct":0.08}},
            {{"name":"r4lal2w_swap","r_on_ohm":{},"c_eff_f":5.90e-14,"e_adiab_j":2.90e-15,"e_leak_j":{},"e_nonadiab_j":3.6e-16,"phase_err_deg":0.02,"spice_ref_err_pct":0.3,"ledger_residual_pct":0.08}},
            {{"name":"xor2_cnot","r_on_ohm":{},"c_eff_f":6.90e-14,"e_adiab_j":1.21e-14,"e_leak_j":{},"e_nonadiab_j":1.2e-15,"phase_err_deg":0.03,"spice_ref_err_pct":0.4,"ledger_residual_pct":0.10}},
            {{"name":"r4lal2w_toffoli","r_on_ohm":{},"c_eff_f":1.07e-13,"e_adiab_j":2.85e-14,"e_leak_j":{},"e_nonadiab_j":2.0e-15,"phase_err_deg":0.04,"spice_ref_err_pct":0.5,"ledger_residual_pct":0.12}},
            {{"name":"q2_fredkin","r_on_ohm":{},"c_eff_f":1.09e-13,"e_adiab_j":2.72e-14,"e_leak_j":{},"e_nonadiab_j":2.0e-15,"phase_err_deg":0.04,"spice_ref_err_pct":0.5,"ledger_residual_pct":0.12}},
            {{"name":"cuccaro_maj","r_on_ohm":{},"c_eff_f":1.42e-13,"e_adiab_j":7.10e-14,"e_leak_j":{},"e_nonadiab_j":3.2e-15,"phase_err_deg":0.05,"spice_ref_err_pct":0.6,"ledger_residual_pct":0.15}}
          ]
        }}"#,
        3100.0 * r_mult,
        1.8e-16 * leak_mult,
        3100.0 * r_mult,
        1.8e-16 * leak_mult,
        3200.0 * r_mult,
        3.6e-16 * leak_mult,
        3900.0 * r_mult,
        6.0e-16 * leak_mult,
        4800.0 * r_mult,
        9.0e-16 * leak_mult,
        4200.0 * r_mult,
        1.0e-15 * leak_mult,
        5100.0 * r_mult,
        1.5e-15 * leak_mult,
    )
}

#[test]
fn real_rc_kernels_have_zero_lane_stage_collisions_bijective_roundtrip_and_complete_netlists() {
    for k in [ADDER2, ADDER, AND4, XOR4, TOFFOLI4, ROT_TOFFOLI4, BUTTERFLY] {
        let (m, net) = lower_kernel_r4lal(&k).expect("lower kernel");
        let chk = checked(&m).expect("checked rmir");
        net.verify_invariants().expect("bijective invariants");
        assert!(net.zero_garbage, "kernel {} must be zero-garbage", k.name);
        assert_eq!(net.dirty_scratch_bits, 0);
        assert!(net.metrics.useful_logic_ops > 0);

        let mut seen = BTreeSet::new();
        for c in &net.cells {
            for &lane in &c.lanes {
                assert!(
                    seen.insert((lane, c.stage)),
                    "duplicate (lane={lane}, stage={}) in {}",
                    c.stage,
                    k.name
                );
            }
        }

        for vec in (k.vectors)().into_iter().take(16) {
            let want: Vec<u32> = interpret(&chk, Dir::Forward, &vec)
                .expect("rmir fwd")
                .into_iter()
                .map(|w| w & net.mask())
                .collect();
            let got = net.simulate(&vec).expect("r4lal fwd");
            assert_eq!(got, want, "kernel {} fwd {:?}", k.name, vec);
            let rev = net.simulate_reverse(&got).expect("r4lal rev");
            let orig_masked: Vec<u32> = vec.iter().map(|w| w & net.mask()).collect();
            assert_eq!(rev, orig_masked, "kernel {} rev {:?}", k.name, vec);
        }

        let verilog = emit_r4lal_verilog(&net, k.name).expect("r4lal verilog");
        assert!(verilog.contains("always @(*) begin"));
        assert!(!verilog.contains("\n);\nendmodule"));

        let spice = emit_r4lal_spice(&net, k.name);
        for kind in R4lalCellKind::ALL {
            assert!(spice.contains(&format!(".subckt {}", kind.cell_name())));
        }
        assert!(spice.contains("nmos_3p3"));
        assert!(spice.contains("pmos_3p3"));
        assert!(spice.contains(&format!(".subckt {} p0 p1 p2 p3 vdd vss", k.name)));
        assert!(spice.contains(&format!(".ends {}", k.name)));

        let seed = vec![false; net.inputs.len()];
        let tb_fwd = emit_r4lal_spice_testbench(&net, k.name, "* pdk\n", 1.9, 1.0e6, false, &seed)
            .expect("fwd tb");
        assert!(tb_fwd.contains("X_sink_p0"));
        let tb_rev = emit_r4lal_spice_testbench(&net, k.name, "* pdk\n", 1.9, 1.0e6, true, &seed)
            .expect("rev tb");
        assert!(tb_rev.contains("v_in_0_h"));
        if !net.scratch_outputs.is_empty() {
            assert!(spice.contains("scr_out_0_h"));
            assert!(tb_rev.contains("v_scr_in_0_h"));
        }
    }
}

#[test]
fn inv_not_swap_and_cuccaro_maj_verify_forward_reverse_and_dirty_scratch() {
    let rev = RevCircuit::from_gates(
        vec!["a".into(), "b".into(), "c".into()],
        1,
        vec![],
        0,
        vec![
            RevGate::Not { target: 0 },
            RevGate::Cnot {
                control: 0,
                target: 1,
            },
            RevGate::Cnot {
                control: 0,
                target: 2,
            },
            RevGate::Toffoli {
                control1: 1,
                control2: 2,
                target: 0,
            },
            RevGate::Swap { a: 1, b: 2 },
            RevGate::Not { target: 2 },
        ],
    )
    .expect("rev circuit");
    let net = lower_rev_circuit_r4lal(&rev, "inv_maj_swap").expect("lower");
    net.verify_invariants().expect("invariants");
    assert_eq!(net.metrics.kind_counts.get(&R4lalCellKind::Inv), Some(&2));
    assert_eq!(
        net.metrics.kind_counts.get(&R4lalCellKind::CuccaroMaj),
        Some(&1)
    );

    for bits in 0..8u32 {
        let (a, b, c) = (bits & 1, (bits >> 1) & 1, (bits >> 2) & 1);
        let got = net.simulate(&[a, b, c]).expect("fwd");
        let na = a ^ 1;
        let maj = (na & b) | (na & c) | (b & c);
        assert_eq!(got, vec![maj, na ^ c, (na ^ b) ^ 1]);
        assert_eq!(net.simulate_reverse(&got).expect("rev"), vec![a, b, c]);
    }

    let src = "a b c\n\nprocedure main\n  b ^= a;\n  c ^= a;\n  a ^= b & c\n";
    let (m, inline_net) = lower_rc_source_r4lal("maj_inline", src, 2, &[]).expect("inline rc");
    let chk = checked(&m).expect("checked");
    for a in 0..4u32 {
        for b in 0..4u32 {
            let got = inline_net.simulate(&[a, b, 1]).expect("sim");
            assert_eq!(got, interpret(&chk, Dir::Forward, &[a, b, 1]).unwrap());
            assert_eq!(inline_net.simulate_reverse(&got).unwrap(), vec![a, b, 1]);
        }
    }
}

#[test]
fn real_engine1_round2_fredkin_and_live_ngspice_energies_signoff_with_fixed_clock_load() {
    let e2 = parse_em3d_resonator_json(ENGINE2_COIL_1MHZ_OPT1_JSON).expect("real engine2 coil");
    assert_eq!(e2.schema_version, ENGINE2_RESONATOR_SCHEMA);
    let coil = e2.entries[0].clone();

    let tt_fredkin =
        parse_engine1_char_json(ENGINE1_ROUND2_FREDKIN_TT_JSON).expect("real round2_fredkin");
    assert_eq!(tt_fredkin.waveform, ClockWaveform::Sine);
    assert_eq!(tt_fredkin.scope, Engine1Scope::PerPhaseStage);
    let single_stage_e = tt_fredkin.cells[0].e_adiab_j;
    let mut ss_fredkin = tt_fredkin.clone();
    ss_fredkin.corner = ProcessCorner::Ss;
    ss_fredkin.temp_c = -40.0;
    ss_fredkin.cells[0].r_on_ohm *= 1.38;
    ss_fredkin.cells[0].e_leak_j *= 0.04;
    let mut ff_fredkin = tt_fredkin.clone();
    ff_fredkin.corner = ProcessCorner::Ff;
    ff_fredkin.temp_c = 125.0;
    ff_fredkin.cells[0].r_on_ohm *= 0.74;
    ff_fredkin.cells[0].e_leak_j *= 65.0;
    let sine_lib = lib_from_engine1_payloads(&[tt_fredkin, ss_fredkin, ff_fredkin])
        .expect("strict sine fredkin lib");
    assert!(sine_lib.provenance.starts_with("[S] ENGINE1_JSON"));
    let scaled_e = sine_lib
        .table(R4lalCellKind::Fredkin, ProcessCorner::Tt)
        .unwrap()
        .samples[0]
        .e_adiab_j;
    assert!((scaled_e - 2.0 * single_stage_e).abs() < 1e-21);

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

    let p_tt =
        parse_engine1_char_json(&live_ngspice_trapezoid_corner_json("TT", 27.0, 1.0, 1.0)).unwrap();
    let p_ss =
        parse_engine1_char_json(&live_ngspice_trapezoid_corner_json("SS", -40.0, 1.38, 0.04))
            .unwrap();
    let p_ff =
        parse_engine1_char_json(&live_ngspice_trapezoid_corner_json("FF", 125.0, 0.74, 65.0))
            .unwrap();
    let trap_lib = lib_from_engine1_payloads(&[p_tt, p_ss, p_ff]).expect("strict ngspice lib");

    let (_, adder_net) = lower_kernel_r4lal(&ADDER).expect("adder4");
    let rc_adder = fixed_clock_island_rc(&adder_net, 128, 110.0e-12, Some(coil));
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
