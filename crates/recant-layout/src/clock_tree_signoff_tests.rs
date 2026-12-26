//! Regression tests for non-square H-tree jog spacing, wide-wire root pads,
//! fail-closed DRC/signoff geometry completeness, intra-phase skew signoff,
//! and 1D band clearance validation.

use super::*;
use crate::drc_budget::DrcViolationKind;
use crate::rules::Rules;

#[test]
fn non_square_high_aspect_grids_pass_drc_and_signoff() {
    let r = Rules::asap7();
    let grids = [(2, 8), (8, 2), (4, 16), (16, 4), (2, 32), (32, 2)];
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        for (rows, cols) in grids {
            let spec = ClockTreeSpec::asap7_grid(
                format!("nonsq_{}_{rows}x{cols}", family.as_str()),
                family,
                rows,
                cols,
                3_200.0,
                3_200.0,
                40.0e-9,
                &r,
            );
            let bundle = synthesize_and_verify(&spec, &r).expect("synthesize non-square");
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
            for pm in &bundle.signoff.phases {
                assert_eq!(pm.intra_phase_skew_s, 0.0);
                assert_eq!(pm.leaf_delays_s.len(), rows * cols);
            }
        }
    }
}

#[test]
fn wide_clock_wires_pass_root_m4_pad_drc_and_signoff() {
    let r = Rules::asap7();
    let grids = [(1, 1), (2, 1), (4, 1), (4, 2), (4, 4)];
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        for wire_w_nm in [48.0, 80.0] {
            for (rows, cols) in grids {
                let mut spec = ClockTreeSpec::asap7_grid(
                    format!("wide_{}_{wire_w_nm:.0}_{rows}x{cols}", family.as_str()),
                    family,
                    rows,
                    cols,
                    3_600.0,
                    3_600.0,
                    15.0e-9,
                    &r,
                );
                spec.wire_width_nm = wire_w_nm;
                let bundle = synthesize_and_verify(&spec, &r).expect("wide wire bundle");
                assert_eq!(
                    bundle.signoff.status,
                    SignoffStatus::Pass,
                    "{} w={wire_w_nm} {rows}x{cols} failed: {:?} / {:?}",
                    family.as_str(),
                    bundle.signoff.failure_reasons,
                    bundle.signoff.drc_violations
                );
                assert!(bundle.signoff.drc_violations.is_empty());
            }
        }
    }
}

#[test]
fn stripped_geometry_vias_empty_phases_and_spec_mismatch_fail_closed() {
    let r = Rules::asap7();
    let spec = ClockTreeSpec::asap7_grid(
        "completeness",
        ClockFamily::Lal2,
        2,
        2,
        2_000.0,
        2_000.0,
        10.0e-9,
        &r,
    );
    let clean = route_clock_tree(&spec, &r).expect("route clean");
    assert!(verify_clock_tree(&clean, &spec, &r).unwrap().is_pass());

    let mut empty_phases = clean.clone();
    empty_phases.phases.clear();
    let empty_drc = check_clock_tree_drc(&empty_phases, &spec, &r);
    assert!(
        empty_drc
            .iter()
            .any(|v| v.rule == "CLK.EMPTY" && v.kind == DrcViolationKind::ShortOrOpen)
    );
    assert!(matches!(
        verify_clock_tree(&empty_phases, &spec, &r),
        Err(ClockTreeError::InvalidGeometry(_))
    ));

    let mut no_v4 = clean.clone();
    no_v4.phases[0].v4_rects.clear();
    let rep = verify_clock_tree(&no_v4, &spec, &r).expect("verify no v4");
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert_eq!(rep.phases[0].via_count, 0);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "V4.OPEN" && v.kind == DrcViolationKind::ShortOrOpen)
    );

    let mut drop_one_v4 = clean.clone();
    drop_one_v4.phases[1].v4_rects.pop();
    let rep = verify_clock_tree(&drop_one_v4, &spec, &r).expect("verify missing single v4");
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "V4.OPEN" && v.kind == DrcViolationKind::ShortOrOpen)
    );

    let mut no_m4 = clean.clone();
    no_m4.phases[0].m4_rects.clear();
    let rep = verify_clock_tree(&no_m4, &spec, &r).expect("verify no m4");
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "M4.OPEN" && v.kind == DrcViolationKind::ShortOrOpen)
    );

    let mut no_m5 = clean.clone();
    no_m5.phases[0].m5_rects.clear();
    let rep = verify_clock_tree(&no_m5, &spec, &r).expect("verify no m5");
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(
        rep.drc_violations
            .iter()
            .any(|v| v.rule == "M5.OPEN" && v.kind == DrcViolationKind::ShortOrOpen)
    );

    let mut bad_rows = clean.clone();
    bad_rows.rows = 4;
    assert!(
        check_clock_tree_drc(&bad_rows, &spec, &r)
            .iter()
            .any(|v| v.rule == "CLK.SPEC")
    );
    assert!(matches!(
        verify_clock_tree(&bad_rows, &spec, &r),
        Err(ClockTreeError::InvalidGeometry(_))
    ));

    let mut bad_cols = clean.clone();
    bad_cols.cols = 4;
    assert!(matches!(
        verify_clock_tree(&bad_cols, &spec, &r),
        Err(ClockTreeError::InvalidGeometry(_))
    ));

    let mut bad_family = clean.clone();
    bad_family.family = ClockFamily::S2lal;
    assert!(
        check_clock_tree_drc(&bad_family, &spec, &r)
            .iter()
            .any(|v| v.rule == "CLK.SPEC")
    );
    assert!(matches!(
        verify_clock_tree(&bad_family, &spec, &r),
        Err(ClockTreeError::InvalidGeometry(_))
    ));

    let mut missing_leaf = clean.clone();
    missing_leaf.phases[0].leaves.pop();
    assert!(
        check_clock_tree_drc(&missing_leaf, &spec, &r)
            .iter()
            .any(|v| v.rule == "CLK.OPEN")
    );
    assert!(matches!(
        verify_clock_tree(&missing_leaf, &spec, &r),
        Err(ClockTreeError::InvalidGeometry(_))
    ));
}

#[test]
fn asymmetric_intra_phase_load_imbalance_fails_skew_signoff() {
    let r = Rules::asap7();
    let mut spec = ClockTreeSpec::asap7_grid(
        "intra_skew",
        ClockFamily::Lal2,
        2,
        2,
        3_000.0,
        3_000.0,
        50.0e-9,
        &r,
    );
    spec.max_skew_s = 0.05e-12;
    let mut tree = route_clock_tree(&spec, &r).expect("route");
    for ph in &mut tree.phases {
        ph.leaves[0].cap_f *= 0.1;
        for leaf in &mut ph.leaves[1..] {
            leaf.cap_f *= 5.0;
        }
    }
    let rep = verify_clock_tree(&tree, &spec, &r).expect("verify intra-phase skew");
    assert!(rep.drc_violations.is_empty());
    let first_max = rep.phases[0].tau_elmore_s;
    for pm in &rep.phases {
        assert!((pm.tau_elmore_s - first_max).abs() < 1e-24);
        assert!(pm.intra_phase_skew_s > spec.max_skew_s);
    }
    assert_eq!(rep.status, SignoffStatus::Fail);
    assert!(rep.delta_tau_max_s > spec.max_skew_s);
    assert!(
        rep.failure_reasons
            .iter()
            .any(|msg| msg.contains("intra-phase skew"))
    );
}

#[test]
fn one_dimensional_tight_jog_bands_fail_geometry_validation() {
    let r = Rules::asap7();
    let cases = [
        (ClockFamily::Lal2, 1, 16, 2_400.0, 700.0),
        (ClockFamily::S2lal, 1, 8, 2_400.0, 1_100.0),
        (ClockFamily::S2lal, 1, 16, 2_400.0, 1_500.0),
        (ClockFamily::Lal2, 16, 1, 700.0, 2_400.0),
        (ClockFamily::S2lal, 8, 1, 1_100.0, 2_400.0),
    ];
    for (family, rows, cols, w_nm, h_nm) in cases {
        let spec = ClockTreeSpec::asap7_grid(
            format!("tight_{}_{rows}x{cols}", family.as_str()),
            family,
            rows,
            cols,
            w_nm,
            h_nm,
            10.0e-9,
            &r,
        );
        assert!(
            matches!(
                route_clock_tree(&spec, &r),
                Err(ClockTreeError::InvalidGeometry(_))
            ),
            "expected InvalidGeometry for {} {rows}x{cols} tile={w_nm}x{h_nm}",
            family.as_str()
        );
    }
}
