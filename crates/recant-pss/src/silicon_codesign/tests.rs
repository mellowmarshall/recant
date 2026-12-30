use super::*;
use crate::osc_screen::CornerKind;
use recant_em3d::{Family, Geometry, Performance, ReferencePlane};
use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::{AdiabaticCharLib, TechNode};
use recant_netlist::asta_report::asta_to_json;
use recant_netlist::asta_types::{
    AstaConfig, ClockPhaseRc, ExtractedRcNetwork, MimTrimBankSpec, NetRc,
};
use recant_netlist::r4lal_lower::lower_rc_source_r4lal;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

pub(super) fn build_real_netlist_asta_json_custom(
    freq_hz: Option<f64>,
    fixed_ramp_s: Option<f64>,
    vdd_v: Option<f64>,
    sustainer_frac: Option<f64>,
) -> String {
    let src =
        include_str!("../../../recant-netlist/kernels/transformer/bitlinear_ternary_schoolbook.rc");
    let (_, net) = lower_rc_source_r4lal("bitlinear_unit", src, 4, &[]).unwrap();
    let mut net_rc = BTreeMap::new();
    for wid in 0..net.wires.len() {
        net_rc.insert(
            wid,
            NetRc {
                r_wire_ohm: 12.0,
                c_wire_f: 2.5e-15,
                c_anti_f: 0.0,
            },
        );
    }
    let clock_phases = std::array::from_fn(|p| ClockPhaseRc {
        phase: p,
        r_clk_ohm: 2.0,
        c_clk_f: 1.5e-12,
        tau_elmore_s: 5.0e-12,
        c_anti_f: 0.0,
    });
    let rc = ExtractedRcNetwork {
        net_rc,
        clock_phases,
        mim_trim: Some(MimTrimBankSpec {
            bits: 10,
            step_cap_f: 2.0e-15,
            base_cap_f: 10.0e-15,
        }),
        gals_links: Vec::new(),
        resonator: None,
        array_copies: 1,
    };
    let lib = AdiabaticCharLib::gf180_r4lal_2w();
    let mut cfg = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    if let Some(f) = freq_hz {
        if let Some(tr) = fixed_ramp_s {
            cfg.freq_hz = f;
            cfg.t_ramp_s = tr;
            cfg.t_hold_s = tr;
            cfg.t_recover_s = tr;
        } else {
            let scale = cfg.freq_hz / f;
            cfg.freq_hz = f;
            cfg.t_ramp_s *= scale;
            cfg.t_hold_s *= scale;
            cfg.t_recover_s *= scale;
            cfg.min_hold_margin_s *= scale;
            cfg.min_recovery_margin_s *= scale;
        }
    }
    if let Some(v) = vdd_v {
        cfg.vdd_v = v;
    }
    if let Some(sf) = sustainer_frac {
        cfg.sustainer_overhead_frac = sf;
    }
    let rep = run_asta(&net, &lib, &rc, &cfg).unwrap();
    assert!(rep.passed, "{:?}", rep.violations);
    asta_to_json(&rep)
}

pub(super) fn build_real_netlist_asta_json() -> String {
    build_real_netlist_asta_json_custom(None, None, None, None)
}

pub(super) fn sync_resonant_q_for_test(asta: &mut AstaInput, v_ref_v: f64) {
    let rq = &mut asta.resonant_q;
    let cmos_ref = asta.node.cmos_ref_j_per_op();
    let sust_frac = if rq.tank_loss_j_per_op > 0.0 {
        rq.sustainer_overhead_j_per_op / rq.tank_loss_j_per_op
    } else {
        0.15
    };
    let tt_dyn = asta.corners[0].dynamic_energy_j_per_cycle;
    let worst_leak = asta
        .corners
        .iter()
        .map(|c| c.leakage_energy_j_per_cycle)
        .fold(0.0_f64, f64::max);
    let ops = ((tt_dyn + worst_leak) / (0.25 * cmos_ref)).ceil().max(64.0);
    let logic_op = (tt_dyn + worst_leak) / ops;
    let reactive_op = (PI / 2.0) * rq.total_tank_cap_f * v_ref_v * v_ref_v / ops;
    let tank_loss = reactive_op / 150.0;
    let sust_loss = tank_loss * sust_frac;
    let total_op = logic_op + tank_loss + sust_loss;
    rq.logic_energy_j_per_op = logic_op;
    rq.worst_corner_leakage_j_per_op = worst_leak / ops;
    rq.tank_loss_j_per_op = tank_loss;
    rq.sustainer_overhead_j_per_op = sust_loss;
    rq.total_energy_j_per_op = total_op;
    rq.q_breakeven = reactive_op * (1.0 + sust_frac) / (cmos_ref - logic_op);
    rq.cmos_advantage_x = cmos_ref / total_op;
}

pub(super) fn synthetic_perf(
    family: Family,
    f_hz: u64,
    l_h: f64,
    q_eff: f64,
    r_plane: f64,
) -> Performance {
    let w = TAU * f_hz as f64;
    let r_s = w * l_h / q_eff;
    Performance {
        design: Geometry {
            family,
            radius_m: 1.5e-3,
            width_m: 75e-6,
            thickness_m: 75e-6,
            pitch_m: 112.5e-6,
            turns: 8,
        },
        f_hz: f_hz as f64,
        l_h,
        r_dc_ohm: r_s * 0.4,
        r_ac_cu_ohm: (r_s - r_plane).max(0.0),
        r_plane_ohm: r_plane,
        r_ac_ohm: r_s,
        g_loss_s: 0.0,
        interturn_f: 0.0,
        shield_f: 0.0,
        terminals_f: 0.0,
        c_p_f: 0.0,
        f_srf_hz: 10.0 * f_hz as f64,
        q_winding: q_eff,
        q_eff,
        delta_t_k: 0.01,
        loss_w: 1e-5,
        theta_k_w: 100.0,
    }
}

#[test]
fn asta_parser_accepts_real_netlist_output_and_optional_fields() {
    let raw = build_real_netlist_asta_json();
    let parsed = parse_asta_json(&raw).unwrap();
    assert_eq!(parsed.name, "bitlinear_unit");
    assert_eq!(parsed.node, AstaNode::Gf180Mcu5Lm9k);
    assert_eq!(parsed.corners[0].corner, CornerKind::Tt);
    assert_eq!(parsed.corners[1].corner, CornerKind::Ss);
    assert_eq!(parsed.corners[2].corner, CornerKind::Ff);
    assert!(parsed.arithmetic.is_none());
    assert!(parsed.gals_cdc.is_empty());
    assert!((parsed.sustainer_overhead_frac() - 0.15).abs() < 1e-6);

    let mut v: Value = serde_json::from_str(&raw).unwrap();
    v.as_object_mut().unwrap().remove("gals_cdc");
    v["arithmetic"] = json!("exact_no_overflow");
    let no_gals = parse_asta_json(&v.to_string()).unwrap();
    assert_eq!(no_gals.arithmetic.as_deref(), Some("exact_no_overflow"));

    v["gals_cdc"] = json!([{
        "name": "island0_to_island1",
        "sync_slack_s": 1.2e-9,
        "required_fifo_depth": 4,
        "configured_fifo_depth": 8,
        "passed": true
    }]);
    let with_gals = parse_asta_json(&v.to_string()).unwrap();
    assert_eq!(with_gals.gals_cdc.len(), 1);
    assert_eq!(
        AstaNode::parse("gf22fdx").unwrap().ref_freq_hz(),
        50_000_000
    );
    assert_eq!(
        AstaNode::parse("asap7_7nm").unwrap().ref_freq_hz(),
        1_000_000_000
    );
    assert!(AstaNode::parse("sky130").is_err());
}

#[test]
fn asta_parser_rejects_duplicates_arrays_forgery_and_non_nominal_f_ref() {
    let raw = build_real_netlist_asta_json();
    let dup_root = raw.replacen("\"passed\":true", "\"passed\":false,\"passed\":true", 1);
    assert!(
        parse_asta_json(&dup_root)
            .unwrap_err()
            .contains("duplicate")
    );
    let dup_uni = raw.replacen(
        "\"passed\":true",
        "\"\\u0070assed\":false,\"passed\":true",
        1,
    );
    assert!(parse_asta_json(&dup_uni).unwrap_err().contains("duplicate"));
    assert!(parse_asta_json("[1,2,3]").unwrap_err().contains("array"));

    let base: Value = serde_json::from_str(&raw).unwrap();
    type Case = (&'static str, fn(&mut Value), &'static str);
    let cases: [Case; 24] = [
        ("unknown", |v| v["extra"] = json!(1), "unknown field"),
        (
            "schema",
            |v| v["schema"] = json!("recant.asta.v2"),
            "schema",
        ),
        (
            "passed_false",
            |v| v["passed"] = json!(false),
            "passed=false",
        ),
        (
            "violations_nonempty",
            |v| v["violations"] = json!([{"kind":"CapacitiveBalance","detail":"bad"}]),
            "violation",
        ),
        ("empty_name", |v| v["name"] = json!("  "), "name"),
        (
            "bad_node",
            |v| v["node"] = json!("unknown_pdk"),
            "unsupported",
        ),
        (
            "zero_cap",
            |v| v["balance"]["trimmed_cap_f"][1] = json!(0.0),
            "trimmed_cap_f",
        ),
        (
            "neg_dc",
            |v| v["balance"]["post_trim_delta_c_over_c"] = json!(-1e-4),
            "post_trim",
        ),
        (
            "neg_dyn",
            |v| v["corners"][0]["dynamic_energy_j_per_cycle"] = json!(-1e-15),
            "dynamic_energy",
        ),
        (
            "dup_corner",
            |v| v["corners"][2]["corner"] = json!("TT"),
            "duplicate",
        ),
        (
            "arr_bal",
            |v| v["balance"] = json!([0, 0, 0.01, 0, [0, 0, 0, 0], [1e-12, 1e-12, 1e-12, 1e-12]]),
            "array",
        ),
        (
            "arr_rq",
            |v| {
                v["resonant_q"] = json!([1e-11, 1e-14, 1e-15, 1e-14, 1e-15, 2e-14, 10.0, 5.0, null])
            },
            "array",
        ),
        (
            "arr_corner",
            |v| {
                v["corners"][0] = json!(["TT", 27.0, 1e-9, 0.01, 0.01, 1e-7, 1e-7, 0, 1e-12, 1e-14])
            },
            "array",
        ),
        (
            "arr_gals",
            |v| v["gals_cdc"] = json!([["l0", 1e-9, 4, 8, true]]),
            "array",
        ),
        (
            "gals_neg_slack",
            |v| v["gals_cdc"] = json!([{"name":"l0","sync_slack_s":-1e-9,"required_fifo_depth":4,"configured_fifo_depth":8,"passed":true}]),
            "gals_cdc",
        ),
        (
            "gals_fifo_short",
            |v| v["gals_cdc"] = json!([{"name":"l0","sync_slack_s":1e-9,"required_fifo_depth":8,"configured_fifo_depth":4,"passed":true}]),
            "gals_cdc",
        ),
        (
            "rc_over_012",
            |v| v["corners"][1]["worst_rc_to_tramp"] = json!(0.15),
            "0.12",
        ),
        (
            "neg_hold",
            |v| v["corners"][0]["worst_hold_slack_s"] = json!(-1e-12),
            "worst_hold_slack_s",
        ),
        (
            "neg_rec",
            |v| v["corners"][0]["worst_recovery_slack_s"] = json!(-1e-12),
            "worst_recovery_slack_s",
        ),
        (
            "forged_logic_1000x",
            |v| {
                let cur = v["resonant_q"]["logic_energy_j_per_op"].as_f64().unwrap();
                v["resonant_q"]["logic_energy_j_per_op"] = json!(cur / 1000.0);
            },
            "disagrees",
        ),
        (
            "forged_adv_100x",
            |v| {
                let cur = v["resonant_q"]["cmos_advantage_x"].as_f64().unwrap();
                v["resonant_q"]["cmos_advantage_x"] = json!(cur * 100.0);
            },
            "cmos_ref",
        ),
        (
            "forged_adv_2x",
            |v| {
                let cur = v["resonant_q"]["cmos_advantage_x"].as_f64().unwrap();
                v["resonant_q"]["cmos_advantage_x"] = json!(cur * 2.0);
            },
            "cmos_ref",
        ),
        (
            "rc_overshoot_12000005",
            |v| {
                v["corners"][1]["worst_rc_to_tramp"] = json!(0.120_000_05);
                v["corners"][1]["worst_tau_node_s"] = json!(0.120_000_05 * 250.0e-9);
            },
            "exceeds 0.12",
        ),
        (
            "forged_cap",
            |v| v["resonant_q"]["total_tank_cap_f"] = json!(1.0e-9),
            "total_tank_cap_f",
        ),
    ];
    for (label, mutate, needle) in cases {
        let mut copy = base.clone();
        mutate(&mut copy);
        let err = parse_asta_json(&copy.to_string()).unwrap_err();
        assert!(
            err.contains(needle),
            "{label}: expected {needle:?} in {err}"
        );
    }

    let asta_500k = parse_asta_json(&build_real_netlist_asta_json_custom(
        Some(500_000.0),
        None,
        None,
        None,
    ))
    .unwrap();
    let err_500k_as_1m = asta_validate::validate_ref_freq_hz(&asta_500k, 1_000_000).unwrap_err();
    assert!(err_500k_as_1m.contains("incompatible"), "{err_500k_as_1m}");
}

#[test]
fn first_principles_energies_sustainer_ff_worst_and_v_swing_guard() {
    let raw = build_real_netlist_asta_json();
    let asta = parse_asta_json(&raw).unwrap();
    let f_ref = asta.node.ref_freq_hz();
    let v_ref = asta.node.ref_vdd_v();
    let c1 = asta.c_macro_phase_f();
    let w_ref = TAU * f_ref as f64;

    for c in &asta.corners {
        let r_macro =
            derive_r_on_macro_ohm(c.dynamic_energy_j_per_cycle, f_ref, v_ref, c1).unwrap();
        let alpha = w_ref * r_macro * c1;
        let recon = (2.0 * PI * PI * f_ref as f64 * r_macro * c1 * c1 * v_ref * v_ref)
            / (1.0 + alpha * alpha);
        assert!((recon / c.dynamic_energy_j_per_cycle - 1.0).abs() < 1e-12);
    }
    assert_eq!(derive_r_on_macro_ohm(0.0, f_ref, v_ref, c1).unwrap(), 0.0);
    assert!(derive_r_on_macro_ohm(0.5 * PI * c1 * v_ref * v_ref, f_ref, v_ref, c1).is_err());

    let bad_v = SiliconCodesignInput::new(
        asta.clone(),
        f_ref,
        f_ref,
        OscFamily::Air,
        ReferencePlane::KeepOut,
        0.25,
        Some(1.5),
        "explicit_api",
    );
    let err_v = bad_v.resolved_v_swing_v().unwrap_err();
    assert!(
        err_v.contains("V_ref") && err_v.contains("differs"),
        "{err_v}"
    );

    let perf = synthetic_perf(Family::Air, f_ref, 50.0e-6, 150.0, 0.0);
    let input = SiliconCodesignInput::new(
        asta.clone(),
        f_ref,
        f_ref,
        OscFamily::Air,
        ReferencePlane::KeepOut,
        0.25,
        Some(v_ref),
        "explicit_api",
    );
    let rep = analyze_with_perf(&input, &perf).unwrap();
    assert!(rep.passed && rep.timing_passed && rep.coil_srf_pull_passed);
    assert!((rep.sustainer_overhead_frac - 0.15).abs() < 1e-6);
    assert!((rep.cmos_ref_per_macro_fj / (rep.useful_ops_inferred * 220.0) - 1.0).abs() < 1e-6);
    assert!(
        (rep.cmos_ref_per_macro_fj
            / rep.worst_corner_total_per_macro_fj
            / rep.cmos_advantage_recomputed_x
            - 1.0)
            .abs()
            < 1e-12
    );
    for (idx, corner) in rep.corners.iter().enumerate() {
        let asta_dyn_fj = asta.corners[idx].dynamic_energy_j_per_cycle * 1e15;
        let asta_leak_fj = asta.corners[idx].leakage_energy_j_per_cycle * 1e15;
        assert!((corner.e_macro_dynamic_fj / asta_dyn_fj - 1.0).abs() < 2e-3);
        if asta_leak_fj > 0.0 {
            assert!((corner.e_macro_leakage_fj / asta_leak_fj - 1.0).abs() < 2e-3);
        }
        assert!(
            (corner.e_sustainer_per_macro_fj / (corner.e_tank_per_macro_fj * 0.15) - 1.0).abs()
                < 1e-6
        );
        let sum = corner.e_macro_dynamic_fj
            + corner.e_macro_leakage_fj
            + corner.e_tank_per_macro_fj
            + corner.e_sustainer_per_macro_fj;
        assert!((sum / corner.e_total_per_macro_fj - 1.0).abs() < 1e-12);
    }

    let mut hot_ff = asta;
    hot_ff.corners[2].leakage_energy_j_per_cycle = 5.0e-12;
    sync_resonant_q_for_test(&mut hot_ff, v_ref);
    let hot_rep = analyze_with_perf(
        &SiliconCodesignInput::new(
            hot_ff,
            f_ref,
            f_ref,
            OscFamily::Air,
            ReferencePlane::KeepOut,
            0.25,
            None,
            "explicit_api",
        ),
        &perf,
    )
    .unwrap();
    assert_eq!(hot_rep.worst_energy_corner, CornerKind::Ff);
    assert!(hot_rep.corners[2].e_total_per_macro_fj > hot_rep.corners[0].e_total_per_macro_fj);
    assert_eq!(
        hot_rep.worst_corner_total_per_macro_fj,
        hot_rep.corners[2].e_total_per_macro_fj
    );
}
