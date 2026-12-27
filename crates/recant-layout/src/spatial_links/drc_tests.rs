#![doc = "Independent negative Co-DRC refusal witness tests across all four interconnect domains."]

use super::benchmarks::four_link_minimal;
use super::*;

fn expect_violation(err: SpatialLinkError, rule_id: &str) -> CoDrcViolation {
    let SpatialLinkError::Violations(items) = err else {
        panic!("expected Co-DRC violations for {rule_id}, got {err:?}");
    };
    let found = items
        .into_iter()
        .find(|v| v.rule_id == rule_id)
        .unwrap_or_else(|| panic!("expected rule {rule_id}"));
    assert!(!found.link_name.is_empty());
    assert!(!found.detail.is_empty());
    assert!(found.x_um.is_finite() && found.y_um.is_finite());
    found
}

#[test]
fn catches_hybrid_bond_pitch_and_tsv_koz_violations() {
    let mut pitch_bad = four_link_minimal();
    pitch_bad.links[1].overrides.bump_pitch_um = Some(1.5);
    let v = expect_violation(route_spatial_links(&pitch_bad).unwrap_err(), "HYBRID.PITCH");
    assert_eq!(v.link_name, "hb_0");
    assert!(v.actual < v.required);

    let mut island_koz_bad = four_link_minimal();
    island_koz_bad.links[1].src = TierCoord::new(0, 160.0, 246.0);
    island_koz_bad.links[1].dst = TierCoord::new(1, 160.0, 246.0);
    let v = expect_violation(
        route_spatial_links(&island_koz_bad).unwrap_err(),
        "HYBRID.TSV.KOZ.ISLAND",
    );
    assert_eq!(v.link_name, "hb_0");
    assert!(v.actual < v.required);

    let mut wdm_koz_bad = four_link_minimal();
    wdm_koz_bad.links[1].src = TierCoord::new(0, 300.0, 646.0);
    wdm_koz_bad.links[1].dst = TierCoord::new(1, 300.0, 646.0);
    let v = expect_violation(
        route_spatial_links(&wdm_koz_bad).unwrap_err(),
        "HYBRID.TSV.KOZ.WDM",
    );
    assert_eq!(v.link_name, "hb_0");
    assert!(v.actual < v.required);
}

#[test]
fn catches_serdes_skew_and_shield_clearance_violations() {
    let mut skew_bad = four_link_minimal();
    skew_bad.links[2].overrides.pair_skew_offset_um = Some(3.5);
    let v = expect_violation(route_spatial_links(&skew_bad).unwrap_err(), "SERDES.SKEW");
    assert_eq!(v.link_name, "serdes_0");
    assert!(v.actual > v.required);

    let mut shield_bad = four_link_minimal();
    shield_bad.links[2].overrides.shield_spacing_um = Some(2.0);
    let v = expect_violation(
        route_spatial_links(&shield_bad).unwrap_err(),
        "SERDES.SHIELD",
    );
    assert_eq!(v.link_name, "serdes_0");
    assert!(v.actual < v.required);

    let mut pair_close = four_link_minimal();
    pair_close.links.push(SpatialLinkSpec {
        name: "serdes_1".into(),
        kind: SpatialLinkType::SerDes,
        src: TierCoord::new(0, 600.0, 141.0),
        dst: TierCoord::new(0, 900.0, 201.0),
        lanes: 1,
        word_bits: 64,
        overrides: LinkOverride::default(),
    });
    let v = expect_violation(
        route_spatial_links(&pair_close).unwrap_err(),
        "SERDES.SHIELD",
    );
    assert!(v.actual < v.required);
}

#[test]
fn catches_sync_wire_elmore_and_clearance_violations() {
    let mut elmore_bad = four_link_minimal();
    elmore_bad.links[0].src = TierCoord::new(0, 50.0, 500.0);
    elmore_bad.links[0].dst = TierCoord::new(0, 1150.0, 500.0);
    let v = expect_violation(route_spatial_links(&elmore_bad).unwrap_err(), "WIRE.ELMORE");
    assert_eq!(v.link_name, "sync_0");
    assert!(v.actual > v.required);

    let mut spacing_bad = four_link_minimal();
    spacing_bad.links.push(SpatialLinkSpec {
        name: "sync_1".into(),
        kind: SpatialLinkType::SyncWire,
        src: TierCoord::new(0, 300.0, 151.0),
        dst: TierCoord::new(0, 450.0, 151.0),
        lanes: 4,
        word_bits: 32,
        overrides: LinkOverride::default(),
    });
    let v = expect_violation(
        route_spatial_links(&spacing_bad).unwrap_err(),
        "WIRE.CLEARANCE",
    );
    assert!(v.actual < v.required);
}

#[test]
fn catches_optical_wdm_bend_radius_spacing_and_metal_keepout() {
    let mut bend_bad = four_link_minimal();
    bend_bad.links[3].overrides.bend_radius_um = Some(6.0);
    let v = expect_violation(
        route_spatial_links(&bend_bad).unwrap_err(),
        "WDM.BEND.RADIUS",
    );
    assert_eq!(v.link_name, "wdm_0");
    assert!(v.actual < v.required);

    let mut metal_close = four_link_minimal();
    metal_close.links[0].src = TierCoord::new(0, 300.0, 642.0);
    metal_close.links[0].dst = TierCoord::new(0, 450.0, 642.0);
    let v = expect_violation(
        route_spatial_links(&metal_close).unwrap_err(),
        "WDM.METAL.KEEPOUT",
    );
    assert_eq!(v.link_name, "wdm_0");
    assert!(v.actual < v.required);

    let mut parallel_wdm = four_link_minimal();
    parallel_wdm.links.push(SpatialLinkSpec {
        name: "wdm_1".into(),
        kind: SpatialLinkType::OpticalWdm,
        src: TierCoord::new(0, 120.0, 653.0),
        dst: TierCoord::new(0, 920.0, 653.0),
        lanes: 4,
        word_bits: 64,
        overrides: LinkOverride::default(),
    });
    let v = expect_violation(
        route_spatial_links(&parallel_wdm).unwrap_err(),
        "WDM.SPACING",
    );
    assert!(v.actual < v.required);
}

#[test]
fn independent_audit_rejects_tampered_assembly() {
    let mut assembly = route_spatial_links(&four_link_minimal()).unwrap();
    assembly.links[0].parasitics.elmore_ps = 0.001;
    assert!(check_spatial_co_drc(&assembly).is_err());

    let mut assembly = route_spatial_links(&four_link_minimal()).unwrap();
    assembly.links[1].spec.dst.tier = assembly.links[1].spec.src.tier;
    assert!(check_spatial_co_drc(&assembly).is_err());

    let mut assembly = route_spatial_links(&benchmarks::edition_2028_3d_stack()).unwrap();
    if let RoutedGeometry::OpticalWdm(g) = &mut assembly.links[5].geometry {
        g.crossing_count = 0;
    }
    assert!(check_spatial_co_drc(&assembly).is_err());
}

fn channel(kind: SpatialLinkType, src: (f64, f64), dst: (f64, f64)) -> SpatialLinkSpec {
    SpatialLinkSpec {
        name: kind.as_str().into(),
        kind,
        src: TierCoord::new(0, src.0, src.1),
        dst: TierCoord::new(u8::from(kind.is_vertical_3d()), dst.0, dst.1),
        lanes: 1,
        word_bits: 32,
        overrides: LinkOverride::default(),
    }
}

fn two_channels(a: SpatialLinkSpec, mut b: SpatialLinkSpec) -> SpatialDieSpec {
    let mut spec = four_link_minimal();
    b.name.push_str("_other");
    spec.links = vec![a, b];
    spec.islands.clear();
    spec
}

fn collision(a: SpatialLinkSpec, b: SpatialLinkSpec, rule: &str) -> CoDrcViolation {
    let mut spec = two_channels(a, b);
    let hit = expect_violation(route_spatial_links(&spec).unwrap_err(), rule);
    spec.links.reverse();
    expect_violation(route_spatial_links(&spec).unwrap_err(), rule);
    hit
}

#[test]
fn metal_clearance_uses_both_bus_edges_and_serdes_width() {
    use SpatialLinkType::*;
    let mut bus = channel(SyncWire, (300.0, 400.0), (450.0, 400.0));
    bus.lanes = 16;
    let mut next = bus.clone();
    next.src.y_um += 2.5;
    next.dst.y_um += 2.5;
    let hit = collision(bus.clone(), next.clone(), "WIRE.CLEARANCE");
    assert!((hit.actual + 29.42).abs() < 1e-9);
    next.src.y_um = 433.92;
    next.dst.y_um = 433.92;
    route_spatial_links(&two_channels(bus.clone(), next)).unwrap();
    let sd = channel(SerDes, (350.0, 320.0), (350.0, 460.0));
    collision(bus.clone(), sd, "WIRE.CLEARANCE");
    let guide = channel(OpticalWdm, (300.0, 416.0), (600.0, 416.0));
    let hit = collision(bus.clone(), guide.clone(), "WDM.METAL.KEEPOUT");
    assert!((hit.actual - 0.04).abs() < 1e-9);
    collision(bus, guide, "WDM.MRR.KEEPOUT");
    let sd = channel(SerDes, (300.0, 400.0), (450.0, 400.0));
    let guide = channel(OpticalWdm, (300.0, 416.03), (600.0, 416.03));
    collision(sd, guide, "WDM.METAL.KEEPOUT");
}

#[test]
fn metal_cannot_cross_spanned_tsv_arrays_or_lateral_redistribution() {
    use SpatialLinkType::*;
    let stack = channel(HybridBond, (400.0, 400.0), (400.0, 400.0));
    let lateral = channel(HybridBond, (390.0, 350.0), (390.0, 450.0));
    for kind in [SyncWire, SerDes, HybridBond] {
        let metal = channel(kind, (300.0, 400.0), (500.0, 400.0));
        collision(metal.clone(), stack.clone(), "HYBRID.TSV.KOZ.METAL");
        collision(metal, lateral.clone(), "WIRE.CLEARANCE");
    }
    let mut wire = channel(SyncWire, (300.0, 400.0), (500.0, 400.0));
    wire.src.tier = 1;
    wire.dst.tier = 1;
    route_spatial_links(&two_channels(wire.clone(), lateral.clone())).unwrap();
    let mut spec = two_channels(wire, stack);
    spec.rules.tier_count = 3;
    spec.links[1].dst.tier = 2;
    let hit = expect_violation(
        route_spatial_links(&spec).unwrap_err(),
        "HYBRID.TSV.KOZ.METAL",
    );
    assert_eq!(hit.tier, 1);
    let guide = channel(OpticalWdm, (300.0, 400.0), (500.0, 400.0));
    collision(lateral, guide, "WDM.METAL.KEEPOUT");
}

#[test]
fn waveguide_and_mrr_keepouts_exceed_tsv_koz_and_protect_active_islands() {
    use SpatialLinkType::*;
    let mut guide = channel(OpticalWdm, (300.0, 400.0), (500.0, 400.0));
    guide.src.tier = 1;
    guide.dst.tier = 1;
    for (x, rule) in [(400.0, "WDM.METAL.KEEPOUT"), (300.0, "WDM.MRR.KEEPOUT")] {
        let array = channel(HybridBond, (x, 405.6), (x, 405.6));
        let hit = collision(array, guide.clone(), rule);
        assert!((hit.actual - 5.1).abs() < 1e-9);
        assert_eq!(hit.tier, 1);
    }
    let mut spec = four_link_minimal();
    spec.links = vec![guide];
    for (x, rule) in [(400.0, "WDM.ISLAND.KEEPOUT"), (300.0, "WDM.MRR.KEEPOUT")] {
        spec.islands[1].bounds = KeepoutBox::new(1, x, 410.0, x + 10.0, 430.0);
        expect_violation(route_spatial_links(&spec).unwrap_err(), rule);
        spec.islands[1].bounds.tier = 0;
        route_spatial_links(&spec).unwrap();
    }
}

#[test]
fn optical_t_junction_bend_and_mrr_collisions_are_refused() {
    use SpatialLinkType::OpticalWdm;
    let guide = channel(OpticalWdm, (200.0, 400.0), (600.0, 400.0));
    let tee = channel(OpticalWdm, (400.0, 400.01), (400.0, 500.0));
    let hit = collision(guide.clone(), tee, "WDM.CROSSING.CORNER");
    assert!((hit.actual - 0.01).abs() < 1e-9);
    let mut bent = channel(OpticalWdm, (300.0, 300.0), (400.0, 550.0));
    bent.overrides.detour_y_um = Some(395.0);
    let hit = collision(guide.clone(), bent.clone(), "WDM.CROSSING.BEND");
    assert_eq!(hit.actual, 5.0);
    bent.overrides.detour_y_um = Some(390.0);
    route_spatial_links(&two_channels(guide.clone(), bent)).unwrap();
    let near_mrr = channel(OpticalWdm, (200.1, 250.0), (200.1, 550.0));
    collision(guide.clone(), near_mrr, "WDM.CROSSING.MRR");
    let parallel = channel(OpticalWdm, (200.0, 420.0), (400.0, 420.0));
    let hit = collision(guide.clone(), parallel, "WDM.MRR.KEEPOUT");
    assert_eq!((hit.actual, hit.required), (20.0, 30.0));
    let near_mid = channel(OpticalWdm, (400.0, 410.0), (400.0, 500.0));
    collision(guide, near_mid, "WDM.MRR.KEEPOUT");
}

#[test]
fn clockwise_pair_jogs_outward_and_a_short_fails_even_with_equal_lengths() {
    let mut spec = four_link_minimal();
    spec.links = vec![channel(
        SpatialLinkType::SerDes,
        (740.0, 240.0),
        (880.0, 180.0),
    )];
    spec.rules.serdes_lane_pitch_um = 5.0;
    spec.rules.serdes_shield_spacing_um = 4.0;
    let mut assembly = route_spatial_links(&spec).unwrap();
    let RoutedGeometry::SerDes(g) = &mut assembly.links[0].geometry else {
        panic!()
    };
    let lane = &mut g.lanes_geom[0];
    assert_eq!(lane.skew_um, 0.0);
    assert_eq!(lane.p_points_um[0].1, 240.75);
    assert_eq!(lane.n_points_um[2].1, 237.75);
    for p in lane.p_points_um.windows(2) {
        for n in lane.n_points_um.windows(2) {
            assert!(drc_pairwise::ortho_seg_distance(p[0], p[1], n[0], n[1]).0 >= 1.5);
        }
    }
    for point in &mut lane.n_points_um[2..=3] {
        point.1 = 240.75;
    }
    let hit = expect_violation(
        check_spatial_co_drc(&assembly).unwrap_err(),
        "SERDES.PAIR.CLEARANCE",
    );
    assert_eq!(hit.actual, 0.0);
}

#[test]
fn stricter_shield_override_is_reserved_and_checked() {
    let mut spec = four_link_minimal();
    spec.links[2].overrides.shield_spacing_um = Some(12.0);
    let mut assembly = route_spatial_links(&spec).unwrap();
    let link = &mut assembly.links[2];
    let RoutedGeometry::SerDes(g) = &mut link.geometry else {
        panic!()
    };
    assert!(g.lane_pitch_um >= 15.62);
    g.shield_spacing_um = 14.0;
    link.spec.overrides.shield_spacing_um = Some(14.0);
    let hit = expect_violation(
        check_spatial_co_drc(&assembly).unwrap_err(),
        "SERDES.SHIELD",
    );
    assert_eq!(hit.required, 14.0);
    assert!(hit.actual >= 12.0);
}

#[test]
fn short_optical_axes_have_room_for_both_fillet_tangents() {
    for (x, y) in [
        (302.0, 450.0),
        (500.0, 402.0),
        (302.0, 402.0),
        (1188.0, 310.0),
    ] {
        let mut spec = four_link_minimal();
        let sx = if x > 1100.0 { 1190.0 } else { 300.0 };
        spec.links = vec![channel(SpatialLinkType::OpticalWdm, (sx, 400.0), (x, y))];
        let a = route_spatial_links(&spec).unwrap();
        let RoutedGeometry::OpticalWdm(g) = &a.links[0].geometry else {
            panic!()
        };
        assert!(
            g.points_um
                .windows(2)
                .all(|w| geometry::polyline_length(w) >= 20.0)
        );
    }
}
