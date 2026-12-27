#![doc = "Integration checks for both schedules on a shared two-tier placement."]

use recant_layout::full_die_3d::benchmarks::*;
use recant_layout::full_die_3d::*;
use recant_layout::spatial_links::{RoutedGeometry, SpatialLinkError, SpatialLinkType};
use std::collections::BTreeSet;

#[test]
fn canonical_stacks() {
    let mut names = BTreeSet::new();
    for (spec, count) in canonical().into_iter().zip([2, 4, 4]) {
        let (result, spent) = recant_meter::measure(|| assemble_full_die_3d(&spec));
        assert!(spent.get(recant_meter::Unit::Route) > 0);
        let die = result.unwrap();
        check_co_drc(&die).unwrap();
        let links = die.spatial().links();
        assert_eq!(links.len(), 8);
        let mut domains = BTreeSet::new();
        for (t, plane) in die.tiers().iter().enumerate() {
            for kind in SpatialLinkType::ALL {
                assert!(links.iter().any(|l| l.spec.kind == kind
                    && (l.spec.src.tier == t as u8 || l.spec.dst.tier == t as u8)));
            }
            assert_eq!(plane.clocks().len(), count);
            for (site, clock) in plane.floorplan().islands.iter().zip(plane.clocks()) {
                let name = site.spec.name.as_str();
                domains.insert(name);
                assert_eq!(
                    clock.phases.len(),
                    if matches!(name, "s2lal" | "rtwo") {
                        8
                    } else {
                        4
                    }
                );
                let a = clock.extraction(Schedule::Unbalanced);
                let b = clock.extraction(Schedule::PhaseBalanced);
                assert!(a.timing.is_pass() && b.timing.is_pass());
                assert!(b.skew_ps < a.skew_ps && b.worst_elmore_ps < a.worst_elmore_ps);
                assert!((a.variance_ff2 - 10.).abs() < 1e-10);
                assert_eq!(b.variance_ff2, 0.);
                assert_eq!(b.skew_ps, 0.);
            }
        }
        assert_eq!(
            domains,
            BTreeSet::from(["2lal", "optical", "rtwo", "s2lal"])
        );
        for link in links {
            if let RoutedGeometry::HybridBond(g) = &link.geometry {
                assert_eq!((g.tier_low, g.tier_high), (0, 1));
                assert_eq!(g.bump_centers_um.len(), link.spec.lanes);
                assert!(g.rdl_len_um > 0.);
            }
        }
        for schedule in Schedule::BOTH {
            let deck = die.spice(schedule);
            let parsed = validate_spice_deck(&die, schedule, &deck).unwrap();
            assert_eq!(parsed.len(), count * 2 + links.len());
            for sub in parsed {
                assert!(names.insert(sub.name.to_ascii_lowercase()));
                assert!(sub.r_ohm > 0. && sub.c_ff > 0. && sub.elmore_ps > 0.);
            }
        }
    }
    assert_eq!(names.len(), 88);
}

fn violations(spec: &FullDie3dSpec) -> Vec<recant_layout::spatial_links::CoDrcViolation> {
    match assemble_full_die_3d(spec) {
        Err(SpatialLinkError::Violations(v)) => v,
        Err(e) => panic!("missing clearance witness: {e}"),
        Ok(_) => panic!("exported an invalid stack"),
    }
}

#[test]
fn tsv_box_checked_on_both_planes_and_rdl_only_at_source() {
    let mut spec = ed2028_hetero_3d_2island();
    let hb = &mut spec.links[2];
    hb.dst.dx_um = 163.;
    hb.dst.dy_um = 162.;
    let hits = violations(&spec);
    for tier in [0, 1] {
        assert!(
            hits.iter()
                .any(|v| v.tier == tier && v.rule_id == "CLOCK.TSV.KEEPOUT"),
            "{hits:?}"
        );
    }
    assert!(hits.iter().any(|v| v.rule_id == "HYBRID.TSV.KOZ.ISLAND"));
    let mut spec = ed2028_hetero_3d_2island();
    spec.links[2].src.dx_um = 100.;
    spec.links[2].src.dy_um = 100.;
    let hits = violations(&spec);
    let rdl: Vec<_> = hits
        .iter()
        .filter(|v| v.rule_id == "CLOCK.WIRE.CLEARANCE")
        .collect();
    assert!(!rdl.is_empty());
    assert!(
        rdl.iter()
            .all(|v| v.tier == 0 && v.link_name == "t0_HybridBond")
    );
}

#[test]
fn wire_checks_real_edges_and_guard_ring() {
    let mut spec = ed2028_hetero_3d_2island();
    let die = assemble_full_die_3d(&spec).unwrap();
    let clock = &die.tiers()[0].clocks()[0];
    let edge = clock
        .phases
        .iter()
        .flat_map(|p| &p.metal)
        .filter(|m| m.bounds.y0 <= 230. && m.bounds.y1 >= 230.)
        .map(|m| m.bounds.x1)
        .fold(0., f64::max);
    let RoutedGeometry::SyncWire(g) = &die.spatial().links()[0].geometry else {
        panic!()
    };
    let x = edge - 160. + 0.5 * g.bus_width_um + spec.rules.wire_min_spacing_um;
    for (offset, fail) in [(-0.001, true), (0.001, false)] {
        spec.links[0].src.dx_um = x + offset;
        let hits = violations(&spec);
        assert!(hits.iter().any(|v| v.rule_id == "CLOCK.GUARD.CLEARANCE"));
        let wire = hits.iter().find(|v| v.rule_id == "CLOCK.WIRE.CLEARANCE");
        assert_eq!(wire.is_some(), fail, "{hits:?}");
        if let Some(v) = wire {
            assert_eq!(v.tier, 0);
            assert_eq!(v.link_name, "t0_SyncWire");
            assert!((v.actual - 1.999).abs() < 1e-9);
        }
    }
}

#[test]
fn serdes_outer_negative_leg_and_shield() {
    let mut spec = ed2028_hetero_3d_2island();
    let die = assemble_full_die_3d(&spec).unwrap();
    let top = die.tiers()[1].clocks()[0]
        .phases
        .iter()
        .flat_map(|p| &p.metal)
        .map(|m| m.bounds.y1)
        .fold(0., f64::max);
    let link = &mut spec.links[5];
    link.src.dx_um = 100.;
    link.src.dy_um = top - 160. + 6. + 0.06 + 3.99;
    link.dst.dy_um = link.src.dy_um;
    let hits = violations(&spec);
    assert!(
        hits.iter().any(|v| v.rule_id == "CLOCK.WIRE.CLEARANCE"
            && v.tier == 1
            && v.link_name == "t1_SerDes"
            && (v.actual - 3.99).abs() < 1e-9),
        "{hits:?}"
    );
}

#[test]
fn wdm_interior_and_endpoint_halo() {
    let mut spec = ed2028_hetero_3d_2island();
    let guide = &mut spec.links[3];
    guide.src.dx_um = -60.;
    guide.src.dy_um = 100.;
    guide.dst.dy_um = 100.;
    guide.overrides.detour_y_um = None;
    let hits = violations(&spec);
    assert!(hits.iter().any(|v| v.rule_id == "WDM.ISLAND.KEEPOUT"));
    assert!(
        hits.iter()
            .any(|v| v.rule_id == "CLOCK.WDM.KEEPOUT" && v.actual == 0. && v.tier == 0)
    );
    let mut spec = ed2028_hetero_3d_2island();
    spec.rules.wdm_metal_keepout_um = 1.;
    spec.rules.wdm_mrr_keepout_um = 2.;
    let guide = &mut spec.links[7];
    guide.src.dx_um = 150.;
    guide.src.dy_um = 164.;
    let hits = violations(&spec);
    assert!(
        hits.iter().any(|v| v.rule_id == "CLOCK.WDM.KEEPOUT"
            && v.tier == 1
            && v.required == 15.
            && v.actual > 13.
            && v.actual < 15.),
        "{hits:?}"
    );
}

#[test]
fn spatial_rules_and_missing_inputs_fail_closed() {
    let mut spec = ed2028_hetero_3d_2island();
    spec.rules.wire_max_elmore_ps = 0.01;
    assert!(violations(&spec).iter().any(|v| v.rule_id == "WIRE.ELMORE"));
    let mut spec = ed2028_hetero_3d_2island();
    spec.links[0].src.island = "unknown".into();
    assert!(assemble_full_die_3d(&spec).is_err());
    spec.links.remove(0);
    assert!(assemble_full_die_3d(&spec).is_err());
    let mut spec = ed2028_hetero_3d_2island();
    spec.links[2].dst.dx_um = f64::NAN;
    assert!(assemble_full_die_3d(&spec).is_err());
}

#[test]
fn clipped_metal_and_invalid_balance_fail_closed() {
    let mut spec = ed2028_hetero_3d_2island();
    spec.rules.die_width_um = 640.;
    assert_eq!(violations(&spec)[0].rule_id, "CLOCK.DIE.BOUNDS");
    for shift in [false, true] {
        let mut spec = ed2028_fft_3d_4island();
        let profile = spec.tiers[1].profiles.get_mut("rtwo").unwrap();
        if shift {
            profile.phase_balanced_ff.fill(3.);
        } else {
            profile.phase_balanced_ff[0] += 0.25;
            profile.phase_balanced_ff[1] -= 0.25;
        }
        let hits = violations(&spec);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, "CLOCK.SKEW.IMPROVEMENT");
        assert_eq!(hits[0].tier, 1);
    }
}

#[path = "../src/report_validate.rs"]
mod report_validate;
#[path = "../src/report_validate_xml.rs"]
mod report_validate_xml;

#[path = "full_die_3d/exports.rs"]
mod exports;
