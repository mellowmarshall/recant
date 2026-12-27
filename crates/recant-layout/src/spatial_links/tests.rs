#![doc = "Routing, analytical extraction, tier validation, and meter tests for 4-link spatial interconnects."]

use super::benchmarks::{edition_2028_3d_stack, four_link_minimal};
use super::*;

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
}

#[test]
fn routes_all_four_link_classes_and_charges_meter() {
    let spec = edition_2028_3d_stack();
    let (res, spent) = recant_meter::measure(|| route_spatial_links(&spec));
    let assembly = res.unwrap();
    assert!(spent.get(recant_meter::Unit::Route) > 0);
    assert_eq!(assembly, route_spatial_links(&spec).unwrap());
    check_spatial_co_drc(&assembly).unwrap();
    assert_eq!(assembly.links().len(), 7);
    for kind in SpatialLinkType::ALL {
        assert!(assembly.links().iter().any(|l| l.spec.kind == kind));
    }
    let wdm_back = assembly
        .links()
        .iter()
        .find(|l| l.spec.name == "wdm_t0_backbone")
        .unwrap();
    let RoutedGeometry::OpticalWdm(g) = &wdm_back.geometry else {
        panic!("expected OpticalWdm");
    };
    assert_eq!(g.crossing_count, 1);
    assert_eq!(g.crossing_points_um, vec![(820.0, 680.0)]);
}

#[test]
fn analytical_hand_computed_parasitics_match_all_four_fabrics() {
    let spec = four_link_minimal();
    let r = spec.rules;
    let assembly = route_spatial_links(&spec).unwrap();

    let wire = &assembly.links()[0];
    let wire_r = 150.0 * (r.wire_sheet_r_ohm_per_sq / r.wire_width_um);
    let wire_c = 150.0 * r.wire_cap_ff_per_um;
    let wire_total_r = 2.0 * r.wire_via_r_ohm + wire_r;
    let wire_total_c = wire_c + r.wire_load_cap_ff;
    let wire_tau_ps = (r.wire_via_r_ohm * wire_total_c
        + wire_r * (0.5 * wire_c + r.wire_load_cap_ff)
        + r.wire_via_r_ohm * r.wire_load_cap_ff)
        * 1e-3;
    close(wire.parasitics.total_length_um, 150.0);
    close(wire.parasitics.r_total_ohm, wire_total_r);
    close(wire.parasitics.c_total_ff, wire_total_c);
    close(wire.parasitics.elmore_ps, wire_tau_ps);
    close(wire.parasitics.insertion_loss_db, 0.0);
    close(
        wire.parasitics.energy_pj_per_word,
        0.5 * wire_total_c * 1e-3 * r.wire_vdd_v * r.wire_vdd_v * 32.0,
    );

    let hb = &assembly.links()[1];
    let tsv_r = r.tier_thickness_um * r.hybrid_tsv_r_ohm_per_um;
    let tsv_c = r.tier_thickness_um * r.hybrid_tsv_c_ff_per_um;
    let hb_r = r.hybrid_bump_r_ohm + tsv_r;
    let hb_c = r.hybrid_bump_c_ff + tsv_c + r.hybrid_load_cap_ff;
    let hb_tau_ps = (r.hybrid_bump_r_ohm
        * (0.5 * r.hybrid_bump_c_ff + tsv_c + r.hybrid_load_cap_ff)
        + tsv_r * (0.5 * tsv_c + r.hybrid_load_cap_ff))
        * 1e-3;
    close(hb.parasitics.total_length_um, r.tier_thickness_um);
    close(hb.parasitics.r_total_ohm, hb_r);
    close(hb.parasitics.c_total_ff, hb_c);
    close(hb.parasitics.elmore_ps, hb_tau_ps);
    assert!(hb.parasitics.energy_pj_per_word < wire.parasitics.energy_pj_per_word);

    let serdes = &assembly.links()[2];
    let RoutedGeometry::SerDes(sg) = &serdes.geometry else {
        panic!("expected SerDes");
    };
    assert!(sg.max_intra_pair_skew_um <= r.serdes_max_skew_um);
    close(sg.len_um, 362.0);
    close(serdes.parasitics.total_length_um, 372.0);
    close(
        serdes.parasitics.insertion_loss_db,
        372.0 * 1e-3 * r.serdes_loss_db_per_mm,
    );
    close(
        serdes.parasitics.flight_latency_ps,
        serdes.parasitics.elmore_ps + 0.372 * r.serdes_propagation_ps_per_mm,
    );
    assert!(serdes.parasitics.flight_latency_ps > serdes.parasitics.elmore_ps);

    let wdm = &assembly.links()[3];
    let expected_loss = (900.0 * 1e-4) * r.wdm_loss_db_per_cm
        + 1.0 * r.wdm_bend_loss_db
        + 2.0 * r.wdm_coupler_loss_db;
    close(wdm.parasitics.total_length_um, 900.0);
    close(wdm.parasitics.insertion_loss_db, expected_loss);
    close(
        wdm.parasitics.flight_latency_ps,
        wdm.parasitics.elmore_ps + 0.9 * r.wdm_group_delay_ps_per_mm,
    );
}

#[test]
fn hybrid_bond_with_lateral_rdl_and_multi_tier_span() {
    let mut spec = four_link_minimal();
    spec.rules.tier_count = 3;
    spec.links[1].src = TierCoord::new(0, 140.0, 400.0);
    spec.links[1].dst = TierCoord::new(2, 180.0, 400.0);
    let assembly = route_spatial_links(&spec).unwrap();
    let hb = &assembly.links()[1];
    let RoutedGeometry::HybridBond(g) = &hb.geometry else {
        panic!("expected HybridBond");
    };
    assert_eq!((g.tier_low, g.tier_high, g.tier_span), (0, 2, 2));
    close(g.rdl_len_um, 40.0);
    close(hb.parasitics.total_length_um, 60.0);
}

#[test]
fn rejects_invalid_specs_and_tier_mismatches() {
    let must_fail = |edit: fn(&mut SpatialDieSpec)| {
        let mut spec = four_link_minimal();
        edit(&mut spec);
        assert!(route_spatial_links(&spec).is_err());
    };
    must_fail(|s| s.name = "   ".into());
    must_fail(|s| s.links.clear());
    must_fail(|s| s.links[1].name = s.links[0].name.clone());
    must_fail(|s| s.links[0].lanes = 0);
    must_fail(|s| s.links[0].word_bits = 0);
    must_fail(|s| s.rules.tier_count = 0);
    must_fail(|s| s.links[1].dst.tier = s.links[1].src.tier);
    must_fail(|s| s.links[0].dst.tier = 1);
    must_fail(|s| s.links[2].dst.tier = 1);
    must_fail(|s| s.links[3].dst.tier = 1);
    must_fail(|s| s.links[0].dst = s.links[0].src);
    must_fail(|s| s.links[2].dst = s.links[2].src);
    must_fail(|s| s.links[3].dst = s.links[3].src);
    must_fail(|s| s.links[0].dst.x_um = 5000.0);
    must_fail(|s| s.islands.push(s.islands[0].clone()));
    let mut same_tier_hb = four_link_minimal();
    same_tier_hb.links[1].dst.tier = same_tier_hb.links[1].src.tier;
    assert!(validate_spec(&same_tier_hb).is_err());
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -5.0] {
        let mut s = four_link_minimal();
        s.rules.die_width_um = bad;
        assert!(route_spatial_links(&s).is_err());
        let mut s = four_link_minimal();
        s.links[0].overrides.wire_width_um = Some(bad);
        assert!(route_spatial_links(&s).is_err());
        let mut s = four_link_minimal();
        s.links[1].overrides.bump_pitch_um = Some(bad);
        assert!(route_spatial_links(&s).is_err());
    }
}

#[test]
fn single_bump_pitch_and_complete_koz_must_fit() {
    let mut spec = four_link_minimal();
    let stack = &mut spec.links[1];
    stack.lanes = 1;
    stack.overrides.bump_pitch_um = Some(2.0);
    for diameter in [2.0, 5.0] {
        spec.links[1].overrides.tsv_diameter_um = Some(diameter);
        assert!(validate_spec(&spec).is_err());
        assert!(route_spatial_links(&spec).is_err());
    }
    spec.links[1].overrides.tsv_diameter_um = Some(1.0);
    spec.links[1].overrides.koz_um = Some(5.0);
    spec.links[1].src = TierCoord::new(0, 5.0, 5.0);
    spec.links[1].dst = TierCoord::new(1, 5.0, 5.0);
    assert!(matches!(
        route_spatial_links(&spec),
        Err(SpatialLinkError::Invalid(_))
    ));
    spec.links[1].src.x_um = 5.5;
    spec.links[1].src.y_um = 5.5;
    spec.links[1].dst.x_um = 5.5;
    spec.links[1].dst.y_um = 5.5;
    route_spatial_links(&spec).unwrap();
}

#[test]
fn stack_bounds_and_lateral_path_are_independently_rebuilt() {
    let mut spec = four_link_minimal();
    spec.links[1].lanes = 7;
    spec.links[1].src.x_um = 120.0;
    let assembly = route_spatial_links(&spec).unwrap();
    let reject = |change: fn(&mut HybridBondGeometry)| {
        let mut a = assembly.clone();
        let RoutedGeometry::HybridBond(g) = &mut a.links[1].geometry else {
            panic!()
        };
        change(g);
        assert!(check_spatial_co_drc(&a).is_err());
    };
    reject(|g| g.bump_centers_um.truncate(6));
    reject(|g| g.bump_centers_um[0].0 += 1.0);
    reject(|g| g.array_bbox_um.x0_um += 1.0);
    reject(|g| g.koz_bbox_um.y1_um += 0.5);
    reject(|g| g.koz_bbox_um.y0_um = -1.0);
    reject(|g| g.tsv_diameter_um = g.bump_pitch_um);
    reject(|g| g.rdl_points_um.reverse());
    reject(|g| {
        g.rdl_points_um.clear();
        g.rdl_len_um = 0.0;
    });
}

#[test]
fn reversal_and_nonadjacent_self_intersection_are_illegal() {
    let mut spec = four_link_minimal();
    spec.links[0].dst = TierCoord::new(0, 300.0, 250.0);
    spec.links[0].overrides.detour_y_um = Some(300.0);
    assert!(route_spatial_links(&spec).is_err());
    spec.links[0].overrides.detour_y_um = Some(200.0);
    route_spatial_links(&spec).unwrap();
    for points in [
        &[(20.0, 10.0), (20.0, 40.0), (20.0, 30.0)][..],
        &[
            (20.0, 20.0),
            (80.0, 20.0),
            (80.0, 50.0),
            (40.0, 50.0),
            (40.0, 10.0),
        ],
        &[
            (20.0, 20.0),
            (80.0, 20.0),
            (80.0, 50.0),
            (20.0, 50.0),
            (20.0, 20.0),
        ],
    ] {
        assert!(drc_pairwise::verify_manhattan_polyline(points, &spec.rules, "path").is_err());
    }
}

#[test]
fn audit_binds_geometry_to_specs_and_actual_crossing_coordinates() {
    let assembly = route_spatial_links(&edition_2028_3d_stack()).unwrap();
    let reject = |index: usize, change: fn(&mut RoutedSpatialLink)| {
        let mut a = assembly.clone();
        change(&mut a.links[index]);
        assert!(check_spatial_co_drc(&a).is_err());
    };
    for index in [0, 1, 2, 3, 4, 5, 6] {
        reject(index, |l| l.spec.src.y_um += 1.0);
        reject(index, |l| l.spec.dst.x_um -= 1.0);
    }
    reject(0, |l| l.spec.kind = SpatialLinkType::SerDes);
    reject(0, |l| {
        let RoutedGeometry::SyncWire(g) = &mut l.geometry else {
            panic!()
        };
        g.bus_width_um = g.wire_width_um;
    });
    reject(0, |l| {
        let RoutedGeometry::SyncWire(g) = &mut l.geometry else {
            panic!()
        };
        g.segments[0].end_um.0 -= 1.0;
    });
    reject(4, |l| {
        let RoutedGeometry::SerDes(g) = &mut l.geometry else {
            panic!()
        };
        g.lanes_geom[0].n_points_um.reverse();
    });
    reject(5, |l| {
        let RoutedGeometry::OpticalWdm(g) = &mut l.geometry else {
            panic!()
        };
        g.crossing_points_um[0].0 -= 1.0;
    });
}

#[test]
fn audit_rejects_stale_flight_energy_lengths_load_and_pi_networks() {
    let assembly = route_spatial_links(&four_link_minimal()).unwrap();
    for index in 0..assembly.links.len() {
        let reject = |change: fn(&mut LinkParasitics)| {
            let mut a = assembly.clone();
            change(&mut a.links[index].parasitics);
            assert!(check_spatial_co_drc(&a).is_err());
        };
        reject(|p| p.flight_latency_ps += 1.0);
        reject(|p| p.energy_pj_per_word *= 2.0);
        reject(|p| p.total_length_um += 1.0);
        reject(|p| p.load_cap_ff += 0.5);
        reject(|p| p.r_total_ohm = f64::NAN);
        reject(|p| p.pi_segments[0].r_ohm += 0.1);
        reject(|p| p.pi_segments[0].to = 2);
    }
}
