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
use tempfile::tempdir;

fn build_real_netlist_asta_json() -> String {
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
    let cfg = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    let rep = run_asta(&net, &lib, &rc, &cfg).unwrap();
    assert!(rep.passed, "{:?}", rep.violations);
    asta_to_json(&rep)
}

fn synthetic_perf(family: Family, f_hz: u64, l_h: f64, q_eff: f64, r_plane: f64) -> Performance {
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

    let mut v: Value = serde_json::from_str(&raw).unwrap();
    v.as_object_mut().unwrap().remove("gals_cdc");
    v["arithmetic"] = json!("exact_no_overflow");
    let no_gals = parse_asta_json(&v.to_string()).unwrap();
    assert_eq!(no_gals.arithmetic.as_deref(), Some("exact_no_overflow"));
    assert!(no_gals.gals_cdc.is_empty());

    v["gals_cdc"] = json!([{
        "name": "island0_to_island1",
        "sync_slack_s": 1.2e-9,
        "required_fifo_depth": 4,
        "configured_fifo_depth": 8,
        "passed": true
    }]);
    let with_gals = parse_asta_json(&v.to_string()).unwrap();
    assert_eq!(with_gals.gals_cdc.len(), 1);
    assert_eq!(with_gals.gals_cdc[0].name, "island0_to_island1");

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
fn asta_parser_rejects_duplicates_arrays_unknown_and_invalid_physics() {
    let raw = build_real_netlist_asta_json();

    let dup_root = raw.replacen("\"passed\":true", "\"passed\":false,\"passed\":true", 1);
    assert!(
        parse_asta_json(&dup_root)
            .unwrap_err()
            .contains("duplicate")
    );

    let dup_unicode = raw.replacen(
        "\"passed\":true",
        "\"\\u0070assed\":false,\"passed\":true",
        1,
    );
    assert!(
        parse_asta_json(&dup_unicode)
            .unwrap_err()
            .contains("duplicate")
    );

    let dup_balance = raw.replacen(
        "\"raw_delta_c_over_c\":",
        "\"raw_delta_c_over_c\":0.0,\"raw_delta_c_over_c\":",
        1,
    );
    assert!(
        parse_asta_json(&dup_balance)
            .unwrap_err()
            .contains("duplicate")
    );

    let base: Value = serde_json::from_str(&raw).unwrap();

    let mut unknown = base.clone();
    unknown["extra"] = json!(1);
    assert!(
        parse_asta_json(&unknown.to_string())
            .unwrap_err()
            .contains("unknown field")
    );

    let mut bad_schema = base.clone();
    bad_schema["schema"] = json!("recant.asta.v2");
    assert!(
        parse_asta_json(&bad_schema.to_string())
            .unwrap_err()
            .contains("schema")
    );

    let mut failed = base.clone();
    failed["passed"] = json!(false);
    assert!(
        parse_asta_json(&failed.to_string())
            .unwrap_err()
            .contains("passed=false")
    );

    let mut empty_name = base.clone();
    empty_name["name"] = json!("   ");
    assert!(
        parse_asta_json(&empty_name.to_string())
            .unwrap_err()
            .contains("name")
    );

    let mut bad_node = base.clone();
    bad_node["node"] = json!("unknown_pdkn");
    assert!(
        parse_asta_json(&bad_node.to_string())
            .unwrap_err()
            .contains("unsupported")
    );

    let mut bad_cap = base.clone();
    bad_cap["balance"]["trimmed_cap_f"][1] = json!(0.0);
    assert!(parse_asta_json(&bad_cap.to_string()).is_err());

    let mut neg_dc = base.clone();
    neg_dc["balance"]["post_trim_delta_c_over_c"] = json!(-1e-4);
    assert!(parse_asta_json(&neg_dc.to_string()).is_err());

    let mut neg_mod = base.clone();
    neg_mod["balance"]["data_modulation_frac"] = json!(-0.01);
    assert!(parse_asta_json(&neg_mod.to_string()).is_err());

    let mut neg_dyn = base.clone();
    neg_dyn["corners"][0]["dynamic_energy_j_per_cycle"] = json!(-1e-15);
    assert!(parse_asta_json(&neg_dyn.to_string()).is_err());

    let mut neg_leak = base.clone();
    neg_leak["corners"][2]["leakage_energy_j_per_cycle"] = json!(-1e-15);
    assert!(parse_asta_json(&neg_leak.to_string()).is_err());

    let mut dup_corner = base.clone();
    dup_corner["corners"][2]["corner"] = json!("TT");
    assert!(
        parse_asta_json(&dup_corner.to_string())
            .unwrap_err()
            .contains("duplicate")
    );

    let mut missing_corner = base.clone();
    missing_corner["corners"].as_array_mut().unwrap().pop();
    assert!(
        parse_asta_json(&missing_corner.to_string())
            .unwrap_err()
            .contains("missing")
    );

    assert!(parse_asta_json("[1,2,3]").unwrap_err().contains("array"));

    let mut arr_bal = base.clone();
    arr_bal["balance"] = json!([
        0.0,
        0.0,
        0.01,
        0.0,
        [0, 0, 0, 0],
        [1e-12, 1e-12, 1e-12, 1e-12]
    ]);
    assert!(
        parse_asta_json(&arr_bal.to_string())
            .unwrap_err()
            .contains("array")
    );

    let mut arr_rq = base.clone();
    arr_rq["resonant_q"] = json!([1e-11, 1e-14, 1e-15, 1e-14, 1e-15, 2e-14, 10.0, 5.0, null]);
    assert!(
        parse_asta_json(&arr_rq.to_string())
            .unwrap_err()
            .contains("array")
    );

    let mut arr_corner = base.clone();
    arr_corner["corners"][0] = json!(["TT", 27.0, 1e-9, 0.01, 0.01, 1e-7, 1e-7, 0, 1e-12, 1e-14]);
    assert!(
        parse_asta_json(&arr_corner.to_string())
            .unwrap_err()
            .contains("array")
    );

    let mut arr_gals = base.clone();
    arr_gals["gals_cdc"] = json!([["l0", 1e-9, 4, 8, true]]);
    assert!(
        parse_asta_json(&arr_gals.to_string())
            .unwrap_err()
            .contains("array")
    );

    let mut fail_gals = base;
    fail_gals["gals_cdc"] = json!([{
        "name": "bad_cdc",
        "sync_slack_s": -1e-9,
        "required_fifo_depth": 8,
        "configured_fifo_depth": 4,
        "passed": false
    }]);
    assert!(
        parse_asta_json(&fail_gals.to_string())
            .unwrap_err()
            .contains("failed signoff")
    );
}

#[test]
fn first_principles_derivation_reproduces_asta_energies_at_f_ref_and_v_ref() {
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
        let reconstructed = (2.0 * PI * PI * f_ref as f64 * r_macro * c1 * c1 * v_ref * v_ref)
            / (1.0 + alpha * alpha);
        let rel = (reconstructed / c.dynamic_energy_j_per_cycle - 1.0).abs();
        assert!(rel < 1e-12, "corner {:?} rel={rel}", c.corner);
    }

    assert_eq!(derive_r_on_macro_ohm(0.0, f_ref, v_ref, c1).unwrap(), 0.0);
    let too_high = 0.5 * PI * c1 * v_ref * v_ref;
    assert!(derive_r_on_macro_ohm(too_high, f_ref, v_ref, c1).is_err());

    let perf = synthetic_perf(Family::Air, f_ref, 50.0e-6, 150.0, 0.0);
    let input = SiliconCodesignInput {
        asta: asta.clone(),
        f_target_hz: f_ref,
        family: OscFamily::Air,
        plane: ReferencePlane::KeepOut,
        gm_start_tt_s: 0.25,
        v_swing_v: None,
        gm_source: "explicit_api".into(),
    };
    let rep = analyze_with_perf(&input, &perf).unwrap();
    assert!(rep.passed);
    for (idx, corner) in rep.corners.iter().enumerate() {
        let asta_dyn_fj = asta.corners[idx].dynamic_energy_j_per_cycle * 1e15;
        let asta_leak_fj = asta.corners[idx].leakage_energy_j_per_cycle * 1e15;
        assert!(
            (corner.e_macro_dynamic_fj / asta_dyn_fj - 1.0).abs() < 2e-3,
            "dyn mismatch: {} vs {}",
            corner.e_macro_dynamic_fj,
            asta_dyn_fj
        );
        if asta_leak_fj > 0.0 {
            assert!(
                (corner.e_macro_leakage_fj / asta_leak_fj - 1.0).abs() < 2e-3,
                "leak mismatch: {} vs {}",
                corner.e_macro_leakage_fj,
                asta_leak_fj
            );
        }
    }
}

#[test]
fn array_sizing_ulp_guard_phase_lock_and_recomputed_cmos_advantage() {
    assert!(
        size_macro_array(1.0e-12, 2.0e-12)
            .unwrap_err()
            .contains("N_macros=0")
    );
    let c_macro = 1.0_f64 / 3.0_f64 * 1e-12;
    let c_res = (3.0 * c_macro).next_down();
    let n = size_macro_array(c_res, c_macro).unwrap();
    assert!(c_res - (n as f64) * c_macro >= 0.0);

    let raw = build_real_netlist_asta_json();
    let mut asta = parse_asta_json(&raw).unwrap();
    let q_eff = 200.0;
    asta.balance.post_trim_delta_c_over_c = 2.0 / q_eff;
    asta.balance.data_modulation_frac = 0.6 * (2.0 / q_eff);
    let perf_hi_q = synthetic_perf(Family::Air, 1_000_000, 50.0e-6, q_eff, 0.0);
    let input_eq = SiliconCodesignInput {
        asta: asta.clone(),
        f_target_hz: 1_000_000,
        family: OscFamily::Air,
        plane: ReferencePlane::KeepOut,
        gm_start_tt_s: 0.25,
        v_swing_v: None,
        gm_source: "explicit_api".into(),
    };
    let rep_eq = analyze_with_perf(&input_eq, &perf_hi_q).unwrap();
    assert!(!rep_eq.lock_passed);
    assert!(!rep_eq.passed);
    assert_eq!(rep_eq.lock_margin_unloaded, 0.0);
    assert!(rep_eq.lock_margin_loaded > rep_eq.lock_margin_unloaded);
    assert!(rep_eq.data_modulation_warning);
    assert!(!rep_eq.warnings.is_empty());

    let mut asta_ok = asta;
    asta_ok.balance.post_trim_delta_c_over_c = 0.5 * (2.0 / q_eff);
    let perf_solid = synthetic_perf(Family::Air, 1_000_000, 50.0e-6, 40.0, 2.5);
    let in_keep = SiliconCodesignInput {
        asta: asta_ok.clone(),
        f_target_hz: 1_000_000,
        family: OscFamily::Air,
        plane: ReferencePlane::KeepOut,
        gm_start_tt_s: 0.5,
        v_swing_v: None,
        gm_source: "explicit_api".into(),
    };
    let in_solid = SiliconCodesignInput {
        plane: ReferencePlane::SolidCopper {
            height_m: 1.6e-3,
            thickness_m: 35e-6,
        },
        ..in_keep.clone()
    };
    let rep_keep = analyze_with_perf(&in_keep, &perf_hi_q).unwrap();
    let rep_solid = analyze_with_perf(&in_solid, &perf_solid).unwrap();
    assert!(rep_keep.passed && rep_solid.passed);
    assert!(rep_keep.coil.r_plane_ohm == 0.0 && rep_solid.coil.r_plane_ohm > 0.0);
    assert!(rep_keep.corners[0].e_tank_per_macro_fj < rep_solid.corners[0].e_tank_per_macro_fj);
    assert!(rep_keep.cmos_advantage_recomputed_x > rep_solid.cmos_advantage_recomputed_x);
    assert!(
        (rep_keep.cmos_ref_per_macro_fj
            / rep_keep.worst_corner_total_per_macro_fj
            / rep_keep.cmos_advantage_recomputed_x
            - 1.0)
            .abs()
            < 1e-12
    );

    let work = tempdir().unwrap();
    let mut blocked_lock = input_eq;
    blocked_lock.asta.balance.post_trim_delta_c_over_c = 0.05;
    let err = screen(&blocked_lock, work.path(), None).unwrap_err();
    assert!(err.contains("phase-lock gate failed closed"), "{err}");
}
