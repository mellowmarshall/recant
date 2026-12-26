//! Tier 1 tests for balanced 4-phase and 8-phase adiabatic H-tree clock routing,
//! upper-metal DRC verification, distributed-RC Elmore skew signoff, and SVG/JSON export.

use super::*;
use crate::drc_budget::DrcViolationKind;
use crate::macro_tile::{MacroTileSpec, assemble_macro_tile};
use crate::shapes::Rect;
use recant_spice::asap7::Flavor;

#[test]
fn balanced_four_and_eight_phase_htrees_pass_drc_and_zero_nominal_skew() {
    let r = Rules::asap7();
    let grids = [
        (1, 1),
        (1, 4),
        (1, 8),
        (8, 1),
        (2, 2),
        (2, 4),
        (4, 2),
        (2, 8),
        (8, 2),
        (2, 16),
        (16, 2),
        (4, 4),
        (4, 16),
        (16, 4),
        (8, 8),
    ];
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        for (rows, cols) in grids {
            let spec = ClockTreeSpec::asap7_grid(
                format!("htree_{}_{rows}x{cols}", family.as_str()),
                family,
                rows,
                cols,
                2_400.0,
                2_400.0,
                10.0e-9,
                &r,
            );
            let bundle = synthesize_and_verify(&spec, &r).expect("synthesize and verify");
            assert_eq!(bundle.tree.phases.len(), family.phase_count());
            assert_eq!(
                bundle.signoff.status,
                SignoffStatus::Pass,
                "{} {rows}x{cols} failed: {:?} / {:?}",
                family.as_str(),
                bundle.signoff.failure_reasons,
                bundle.signoff.drc_violations
            );
            assert!(bundle.signoff.drc_violations.is_empty());
            assert_eq!(bundle.signoff.delta_tau_max_s, 0.0);
            assert!(bundle.signoff.worst_tau_elmore_s > 0.0);
            assert!(bundle.signoff.worst_tau_elmore_s <= bundle.signoff.max_elmore_s);
            let first = &bundle.signoff.phases[0];
            for (idx, pm) in bundle.signoff.phases.iter().enumerate() {
                assert_eq!(pm.name, family.phase_names()[idx]);
                assert_eq!(pm.leaf_delays_s.len(), rows * cols);
                assert_eq!(pm.intra_phase_skew_s, 0.0);
                assert!((pm.total_wirelength_nm - first.total_wirelength_nm).abs() < 1e-9);
                assert!((pm.r_clk_ohm - first.r_clk_ohm).abs() < 1e-12);
                assert!((pm.c_clk_f - first.c_clk_f).abs() < 1e-24);
                assert!((pm.tau_elmore_s - first.tau_elmore_s).abs() < 1e-24);
            }
            let svg2 = render_clock_tree_svg(&bundle.tree, &bundle.signoff, &r).expect("svg2");
            let json2 = render_clock_tree_json(&bundle.tree, &bundle.signoff, &r).expect("json2");
            assert_eq!(bundle.svg, svg2);
            assert_eq!(bundle.json, json2);
        }
    }
}

#[test]
fn two_by_two_elmore_delay_matches_closed_form_pi_model() {
    let r = Rules::asap7();
    let mut spec = ClockTreeSpec::asap7_grid(
        "exact_2x2",
        ClockFamily::Lal2,
        2,
        2,
        2_000.0,
        2_000.0,
        10e-9,
        &r,
    );
    spec.leaf_cap_f = 12.0e-15;
    let tree = route_clock_tree(&spec, &r).expect("route 2x2");
    let signoff = verify_clock_tree(&tree, &spec, &r).expect("verify 2x2");
    assert!(signoff.is_pass());

    let w_um = spec.wire_width_nm * 1e-3;
    let l4_um = 1.0;
    let l5_um = 1.0;
    let r4 = spec.m4_r_sq_ohm * (l4_um / w_um);
    let r5 = spec.m5_r_sq_ohm * (l5_um / w_um);
    let c4 = l4_um * spec.m4_c_per_um_f;
    let c5 = l5_um * spec.m5_c_per_um_f;
    let c_leaf = spec.leaf_cap_f;
    let c_sub_m5 = 2.0 * (c5 + c_leaf);
    let c_total = 2.0 * (c4 + c_sub_m5);
    let expected_tau = spec.r_via_ohm * c_total
        + r4 * (0.5 * c4 + c_sub_m5)
        + spec.r_via_ohm * c_sub_m5
        + r5 * (0.5 * c5 + c_leaf);
    let expected_r_clk = 3.0 * spec.r_via_ohm + 2.0 * r4 + 4.0 * r5;
    let pm = &signoff.phases[0];
    assert!((pm.total_wirelength_um - 6.0).abs() < 1e-12);
    assert_eq!(pm.via_count, 3);
    assert!((pm.c_clk_f - c_total).abs() < 1e-24);
    assert!((pm.r_clk_ohm - expected_r_clk).abs() < 1e-9);
    assert!(
        (pm.tau_elmore_s - expected_tau).abs() < 1e-21,
        "got {}, expected {}",
        pm.tau_elmore_s,
        expected_tau
    );
}

#[test]
fn macro_tile_integration_routes_clean_four_and_eight_phase_trees() {
    let r = Rules::asap7();
    let buf_tile = assemble_macro_tile(
        &MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram),
        &r,
    )
    .expect("assemble buf tile");
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        let array_spec = ClockTreeSpec::from_macro_tile(&buf_tile, 4, 4, family, 10.0e-9, &r);
        let bundle = synthesize_and_verify(&array_spec, &r).expect("array htree");
        assert!(
            bundle.signoff.is_pass(),
            "{:?}",
            bundle.signoff.failure_reasons
        );
        assert_eq!(bundle.signoff.phases.len(), family.phase_count());
    }

    let slice_tile =
        assemble_macro_tile(&MacroTileSpec::reversible_logic_slice(4, Flavor::Sram), &r)
            .expect("assemble slice tile");
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        let single_spec =
            ClockTreeSpec::over_macro_tile(&slice_tile, family, 10.0e-9, &r).expect("over macro");
        let bundle = synthesize_and_verify(&single_spec, &r).expect("single macro htree");
        assert!(
            bundle.signoff.is_pass(),
            "{:?}",
            bundle.signoff.failure_reasons
        );
    }
}

#[test]
fn drc_verifier_catches_short_spacing_enclosure_and_bounds_faults() {
    let r = Rules::asap7();
    let spec = ClockTreeSpec::asap7_grid(
        "drc_faults",
        ClockFamily::Lal2,
        2,
        2,
        2_000.0,
        2_000.0,
        10e-9,
        &r,
    );
    let clean_tree = route_clock_tree(&spec, &r).expect("route");
    assert!(verify_clock_tree(&clean_tree, &spec, &r).unwrap().is_pass());

    let mut m4_short = clean_tree.clone();
    let first_m4 = m4_short.phases[0].m4_rects[0];
    m4_short.phases[1].m4_rects.push(Rect::new(
        first_m4.x0,
        first_m4.y1,
        first_m4.x1,
        first_m4.y1 + r.m4_w,
    ));
    let rep = verify_clock_tree(&m4_short, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "M4.SHORT" && v.kind == DrcViolationKind::ShortOrOpen)
    );

    let mut m5_short = clean_tree.clone();
    let first_m5 = m5_short.phases[0].m5_rects[1];
    m5_short.phases[1].m5_rects.push(Rect::new(
        first_m5.x1,
        first_m5.y0,
        first_m5.x1 + r.m5_w,
        first_m5.y1,
    ));
    let rep = verify_clock_tree(&m5_short, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "M5.SHORT" && v.kind == DrcViolationKind::ShortOrOpen)
    );

    let mut v4_short = clean_tree.clone();
    let first_v4 = v4_short.phases[0].v4_rects[0];
    v4_short.phases[1].v4_rects.push(first_v4);
    let rep = verify_clock_tree(&v4_short, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "V4.SHORT" && v.kind == DrcViolationKind::ShortOrOpen)
    );
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "V4.PHASE.SHORT")
    );

    let mut m4_space = clean_tree.clone();
    m4_space.phases[1].m4_rects.push(Rect::new(
        first_m4.x0,
        first_m4.y1 + r.m4_space - 2,
        first_m4.x1,
        first_m4.y1 + r.m4_space - 2 + r.m4_w,
    ));
    let rep = verify_clock_tree(&m4_space, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "M4.S.1" && v.kind == DrcViolationKind::MinSpacing)
    );

    let mut m5_space = clean_tree.clone();
    m5_space.phases[1].m5_rects.push(Rect::new(
        first_m5.x1 + r.m5_space - 2,
        first_m5.y0,
        first_m5.x1 + r.m5_space - 2 + r.m5_w,
        first_m5.y1,
    ));
    let rep = verify_clock_tree(&m5_space, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "M5.S.1" && v.kind == DrcViolationKind::MinSpacing)
    );

    let mut v4_space = clean_tree.clone();
    let v4_b = Rect::new(
        first_v4.x1 + r.v4_space - 2,
        first_v4.y0,
        first_v4.x1 + r.v4_space - 2 + r.v4_w,
        first_v4.y1,
    );
    v4_space.phases[0].v4_rects.push(v4_b);
    let rep = verify_clock_tree(&v4_space, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(rep.drc_violations.iter().any(|v| v.rule == "V4.S.1"));

    let mut oob = clean_tree.clone();
    oob.phases[0]
        .m4_rects
        .push(Rect::new(-40, 100, 200, 100 + r.m4_w));
    let rep = verify_clock_tree(&oob, &spec, &r).unwrap();
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(rep.drc_violations.iter().any(|v| v.rule == "M4.BOUNDS"));
}

#[test]
fn signoff_fails_closed_on_elmore_ramp_budget_and_inter_phase_skew() {
    let r = Rules::asap7();
    let mut fast_ramp = ClockTreeSpec::asap7_grid(
        "fast_ramp",
        ClockFamily::S2lal,
        4,
        4,
        4_000.0,
        4_000.0,
        1.0e-12,
        &r,
    );
    fast_ramp.leaf_cap_f = 50.0e-15;
    let tree = route_clock_tree(&fast_ramp, &r).expect("route");
    let rep = verify_clock_tree(&tree, &fast_ramp, &r).expect("verify");
    assert!(rep.drc_violations.is_empty());
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(rep.worst_tau_elmore_s > rep.max_elmore_s);
    assert!(
        rep.failure_reasons
            .iter()
            .any(|msg| msg.contains("ramp budget"))
    );

    let mut skew_spec = ClockTreeSpec::asap7_grid(
        "skew_check",
        ClockFamily::Lal2,
        2,
        2,
        3_000.0,
        3_000.0,
        50.0e-9,
        &r,
    );
    skew_spec.max_skew_s = 0.05e-12;
    let mut skewed_tree = route_clock_tree(&skew_spec, &r).expect("route");
    for leaf in &mut skewed_tree.phases[2].leaves {
        leaf.cap_f *= 4.0;
    }
    let skew_rep = verify_clock_tree(&skewed_tree, &skew_spec, &r).expect("verify skewed");
    assert!(skew_rep.drc_violations.is_empty());
    assert_eq!(skew_rep.status, SignoffStatus::Fail);
    assert!(skew_rep.delta_tau_max_s > skew_spec.max_skew_s);
    assert!(
        skew_rep
            .failure_reasons
            .iter()
            .any(|msg| msg.contains("inter-phase skew"))
    );
}

#[test]
fn spec_validation_fails_closed_on_invalid_params_and_grids() {
    let r = Rules::asap7();
    let base = ClockTreeSpec::asap7_grid(
        "valid",
        ClockFamily::Lal2,
        2,
        2,
        2_000.0,
        2_000.0,
        10e-9,
        &r,
    );
    assert!(base.validate(&r).is_ok());

    let mut bad_name = base.clone();
    bad_name.name = "  ".to_string();
    assert!(matches!(
        route_clock_tree(&bad_name, &r),
        Err(ClockTreeError::InvalidName(_))
    ));

    for (rows, cols) in [(0, 2), (2, 0), (3, 2), (2, 5), (64, 2)] {
        let mut g = base.clone();
        g.rows = rows;
        g.cols = cols;
        assert!(matches!(
            route_clock_tree(&g, &r),
            Err(ClockTreeError::InvalidGrid { .. })
        ));
    }

    let mutate_fns: [fn(&mut ClockTreeSpec); 10] = [
        |s| s.m4_r_sq_ohm = f64::NAN,
        |s| s.m5_r_sq_ohm = f64::INFINITY,
        |s| s.m4_c_per_um_f = 0.0,
        |s| s.m5_c_per_um_f = -1e-18,
        |s| s.r_via_ohm = -5.0,
        |s| s.wire_width_nm = 10.0,
        |s| s.wire_spacing_nm = 8.0,
        |s| s.leaf_cap_f = 0.0,
        |s| s.t_ramp_s = f64::NEG_INFINITY,
        |s| s.max_elmore_fraction = 1.5,
    ];
    for mutator in mutate_fns {
        let mut s = base.clone();
        mutator(&mut s);
        assert!(matches!(
            route_clock_tree(&s, &r),
            Err(ClockTreeError::InvalidParameter { .. })
        ));
    }

    let mut cramped = base.clone();
    cramped.family = ClockFamily::S2lal;
    cramped.tile_width_nm = 300.0;
    cramped.tile_height_nm = 300.0;
    assert!(matches!(
        route_clock_tree(&cramped, &r),
        Err(ClockTreeError::InvalidGeometry(_))
    ));
}

#[test]
fn svg_and_json_escape_special_chars_and_reject_non_finite_metrics() {
    let r = Rules::asap7();
    let spec = ClockTreeSpec::asap7_grid(
        "clk_<4ph>&\"'test",
        ClockFamily::Lal2,
        2,
        2,
        2_000.0,
        2_000.0,
        10.0e-9,
        &r,
    );
    let bundle = synthesize_and_verify(&spec, &r).expect("bundle");
    assert_eq!(bundle.signoff.delay_model, CLOCK_TREE_DELAY_MODEL);
    assert_eq!(bundle.signoff.provenance, CLOCK_TREE_PROVENANCE);
    assert!(bundle.svg.contains("data-view=\"clock-htree\""));
    assert!(bundle.svg.contains("data-provenance=\"uncalibrated\""));
    assert!(
        bundle
            .svg
            .contains("data-delay-model=\"analytical_elmore_pi\"")
    );
    assert!(bundle.svg.contains("[I] UNCALIBRATED"));
    assert!(bundle.svg.contains("Analytical Elmore pi-model"));
    assert!(bundle.svg.contains("clk_&lt;4ph&gt;&amp;&quot;&#39;test"));
    for ph in ClockFamily::Lal2.phase_names() {
        assert!(bundle.svg.contains(&format!("data-phase=\"{ph}\"")));
    }
    assert!(bundle.json.contains("\"schema_version\":\"1.0.0\""));
    assert!(
        bundle
            .json
            .contains("\"delay_model\":\"analytical_elmore_pi\"")
    );
    assert!(bundle.json.contains("\"provenance\":\"[I] UNCALIBRATED\""));
    assert!(bundle.json.contains("\"status\":\"pass\""));
    assert!(bundle.json.contains("\\u003c4ph\\u003e\\u0026"));

    let mut nan_signoff = bundle.signoff.clone();
    nan_signoff.worst_tau_elmore_s = f64::NAN;
    assert!(render_clock_tree_svg(&bundle.tree, &nan_signoff, &r).is_err());
    assert!(render_clock_tree_json(&bundle.tree, &nan_signoff, &r).is_err());
}
