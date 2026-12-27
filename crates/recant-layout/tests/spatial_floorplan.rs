#![doc = "Physical and replay checks for Edition 2028 spatial floorplans."]

use recant_layout::rules::Rules;
use recant_layout::spatial_floorplan::*;
use recant_layout::spatial_links::{
    SpatialLinkType, TierCoord, benchmarks::four_link_minimal, route_spatial_links,
};
use std::collections::BTreeMap;

fn design(name: &str) -> FloorplanSpec {
    canonical_suite().remove(name).unwrap()
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} vs {expected}");
}

#[test]
fn canonical_placements_are_legal_and_improve_the_physical_metrics() {
    let suite = run_suite().unwrap();
    assert_eq!(suite.len(), 5);
    let pitch = Rules::asap7().dbu.um();
    for (name, length, peak) in [
        ("linear_4", 300., 32),
        ("diamond_6", 1000., 96),
        ("mesh_3x3", 2200., 96),
        ("hybrid_3d_8", 1640., 160),
        ("hotspot_cluster_8", 1800., 128),
    ] {
        let s = &suite[name];
        for placement in [&s.baseline, &s.optimized] {
            verify_legal(&s.spec, placement).unwrap();
            assert_eq!(evaluate(&s.spec, &placement.origins).unwrap(), *placement);
            for island in &s.spec.islands {
                let p = placement.origins[&island.id];
                assert!(p.x_um >= 0. && p.x_um + island.width_um <= s.spec.die_width_um);
                assert!(p.y_um >= 0. && p.y_um + island.height_um <= s.spec.die_height_um);
                for v in [p.x_um, p.y_um] {
                    close(v / pitch, (v / pitch).round());
                }
            }
        }
        let (a, b) = (s.baseline.metrics, s.optimized.metrics);
        assert_eq!((a.wirelength_um, a.peak_tracks), (length, peak));
        assert!(s.optimized.total_cost <= s.baseline.total_cost);
        assert!(s.iterations <= MAX_ITERATIONS);
        if name != "linear_4" {
            assert!(b.wirelength_um < a.wirelength_um, "{name}");
            assert!(
                b.weighted_wirelength_um < a.weighted_wirelength_um,
                "{name}"
            );
            assert!(b.peak_tracks < a.peak_tracks, "{name}");
            assert!(b.overflow_tracks < a.overflow_tracks, "{name}");
            assert!(b.thermal_coupling < a.thermal_coupling, "{name}");
            assert!(b.capacitance_ff < a.capacitance_ff, "{name}");
            assert!(b.elmore_ps < a.elmore_ps, "{name}");
        }
    }
}

#[test]
fn replay_is_bit_exact_for_scores_coordinates_and_reports() {
    let one = run_suite().unwrap();
    let two = run_suite().unwrap();
    assert_eq!(one, two);
    for (name, s) in &one {
        let other = &two[name].optimized;
        assert_eq!(s.optimized.total_cost.to_bits(), other.total_cost.to_bits());
        for (id, p) in &s.optimized.origins {
            let q = other.origins[id];
            assert_eq!(p.x_um.to_bits(), q.x_um.to_bits());
            assert_eq!(p.y_um.to_bits(), q.y_um.to_bits());
        }
    }
    let report = render_report(&one).unwrap();
    assert_eq!(report, render_report(&two).unwrap());
    assert!(
        report
            .json
            .contains(r#""schema":"recant.layout.spatial_floorplan.v1""#)
    );
    assert!(report.json.contains(r#""provenance":"[I] UNCALIBRATED""#));
    assert!(
        report
            .json
            .contains(r#""wire_r_ohm_per_um":3.6,"wire_cap_ff_per_um":0.22"#)
    );
    assert!(report.json.contains(r#""link":"hybrid_bond""#));
    assert!(
        report
            .json
            .contains(r#""optimized":{"wirelength_um":600,"weighted_wirelength_um":19200"#)
    );
    assert!(
        report
            .markdown
            .contains("| diamond_6 | baseline | 1000 | 32000 | 96 | 448 |")
    );
    assert!(
        report
            .markdown
            .contains("| diamond_6 | optimized | 600 | 19200 | 32 | 0 |")
    );
}

#[test]
fn rc_matches_spatial_router_on_all_four_fabrics() {
    let mut physical = four_link_minimal();
    physical.links[0].dst.y_um += 40.;
    physical.links[1].dst.x_um += 40.;
    physical.links[2].dst.y_um = physical.links[2].src.y_um;
    let assembly = route_spatial_links(&physical).unwrap();
    for (route, factor) in assembly.links().iter().zip([1., 1.5, 0.5, 0.25]) {
        let mut s = design("linear_4");
        s.islands.truncate(2);
        s.nets.truncate(1);
        s.tiers = 2;
        s.die_width_um = physical.rules.die_width_um;
        s.die_height_um = physical.rules.die_height_um;
        let net = &mut s.nets[0];
        net.link = route.spec.kind;
        net.weight = 2.5;
        net.bus_width = route.spec.lanes as u16;
        let origin = |p: TierCoord| TierCoord::new(p.tier, p.x_um - 50., p.y_um - 50.);
        let origins = BTreeMap::from([
            (net.src.clone(), origin(route.spec.src)),
            (net.dst.clone(), origin(route.spec.dst)),
        ]);
        let m = evaluate(&s, &origins).unwrap().metrics;
        let rc = &route.parasitics;
        close(m.wirelength_um, rc.total_length_um);
        close(
            m.weighted_wirelength_um,
            rc.total_length_um * factor * route.spec.lanes as f64 * 2.5,
        );
        close(m.capacitance_ff, rc.c_total_ff * route.spec.lanes as f64);
        close(m.elmore_ps, rc.elmore_ps);
    }
}

#[test]
fn horizontal_vertical_and_cross_tier_channels_have_separate_capacity() {
    let mut s = design("linear_4");
    s.tiers = 2;
    s.tiles_per_axis = 2;
    s.die_width_um = 200.;
    s.die_height_um = 200.;
    s.track_capacity = 12;
    for net in &mut s.nets {
        net.bus_width = 16;
    }
    s.nets[1].link = SpatialLinkType::HybridBond;
    let origins = BTreeMap::from([
        ("island_0".into(), TierCoord::new(0, 0., 0.)),
        ("island_1".into(), TierCoord::new(0, 100., 100.)),
        ("island_2".into(), TierCoord::new(1, 0., 0.)),
        ("island_3".into(), TierCoord::new(1, 100., 100.)),
    ]);
    let p = evaluate(&s, &origins).unwrap();
    let m = p.metrics;
    assert_eq!((m.peak_tracks, m.overflow_tracks), (16, 24));
    close(m.wirelength_um, 610.);
    close(
        p.total_cost,
        m.weighted_wirelength_um + 2400. + 20. * m.thermal_coupling + m.elmore_ps,
    );
    let mut repeated = s.nets[0].clone();
    repeated.id = "second_bus".into();
    s.nets.push(repeated);
    let m = evaluate(&s, &origins).unwrap().metrics;
    assert_eq!((m.peak_tracks, m.overflow_tracks), (32, 56));
}

#[test]
fn thermal_coupling_includes_stack_distance_and_counts_each_pair_once() {
    let mut s = design("linear_4");
    s.islands.truncate(2);
    s.nets.truncate(1);
    s.islands[0].power_mw = 10.;
    s.islands[1].power_mw = 22.;
    close(
        optimize_floorplan(&s)
            .unwrap()
            .baseline
            .metrics
            .thermal_coupling,
        2.,
    );
    s.tiers = 2;
    s.nets[0].link = SpatialLinkType::HybridBond;
    let m = optimize_floorplan(&s).unwrap().baseline.metrics;
    close(m.thermal_coupling, 11.);
    close(m.wirelength_um, 10.);
    close(m.capacitance_ff, 32. * 9.);
    assert_eq!(m.peak_tracks, 0);
}

#[test]
fn exact_orders_include_balanced_tier_splits_and_resolve_ties_by_id() {
    let mut s = design("diamond_6");
    assert_eq!(optimize_floorplan(&s).unwrap().iterations, 720);
    s.nets.clear();
    s.tiers = 2;
    s.die_height_um = 100.;
    s.islands.reverse();
    for i in &mut s.islands {
        i.power_mw = 0.;
    }
    let result = optimize_floorplan(&s).unwrap();
    assert_eq!(result.iterations, 2520);
    for (i, p) in result.optimized.origins.values().enumerate() {
        assert_eq!(*p, TierCoord::new((i / 3) as u8, (i % 3) as f64 * 100., 0.));
    }
}

#[test]
fn seeded_search_respects_budget_and_can_move_unpinned_components() {
    let mut s = design("hotspot_cluster_8");
    s.tiers = 2;
    s.nets.truncate(4);
    s.islands[0].fixed_tier = Some(0);
    s.seed = 0;
    s.iterations = 1;
    let single = optimize_floorplan(&s).unwrap();
    assert_eq!(single.iterations, 1);
    assert_eq!(single.optimized, single.baseline);
    s.iterations = 1024;
    let result = optimize_floorplan(&s).unwrap();
    assert_eq!(result.iterations, s.iterations);
    assert!(result.optimized.total_cost < single.baseline.total_cost);
    assert!(result.optimized.origins.values().any(|p| p.tier == 1));
    assert_eq!(result.optimized.origins["island_0"].tier, 0);
    verify_legal(&s, &result.optimized).unwrap();
}

#[test]
fn grid_rounds_outward_and_packing_can_fill_a_gap_beside_a_tall_island() {
    let mut s = design("linear_4");
    s.islands.truncate(3);
    s.nets.truncate(2);
    s.die_width_um = 200.00025;
    s.die_height_um = 200.;
    s.islands[0].width_um = 100.00001;
    s.islands[0].height_um = 200.;
    let result = optimize_floorplan(&s).unwrap();
    let p = &result.baseline.origins;
    close(p["island_1"].x_um, 100.00025);
    close(p["island_2"].x_um, 100.00025);
    close(p["island_2"].y_um, 100.);
    s.die_width_um = 200.00024;
    assert_eq!(optimize_floorplan(&s), Err(FloorplanError::NoPacking));
}

fn rejected(edit: impl FnOnce(&mut FloorplanSpec)) -> FloorplanError {
    let mut s = design("linear_4");
    edit(&mut s);
    optimize_floorplan(&s).unwrap_err()
}

#[test]
fn rejects_nonphysical_and_nonfinite_inputs() {
    for bad in [0., -1., f64::NAN, f64::INFINITY, f64::MAX] {
        rejected(|s| s.die_width_um = bad);
        rejected(|s| s.die_height_um = bad);
        rejected(|s| s.islands[0].height_um = bad);
        rejected(|s| s.islands[0].width_um = bad);
        rejected(|s| s.nets[0].weight = bad);
    }
    rejected(|s| s.islands[0].power_mw = -0.1);
    rejected(|s| s.islands[0].power_mw = f64::NAN);
    rejected(|s| s.weights.thermal = -1.);
    rejected(|s| s.weights.delay = f64::INFINITY);
    assert_eq!(
        rejected(|s| s.islands[0].power_mw = f64::MAX),
        FloorplanError::NonFinite
    );
}

#[test]
fn rejects_missing_duplicate_and_invalid_connections() {
    rejected(|s| s.islands.clear());
    rejected(|s| s.islands[1].id.clear());
    rejected(|s| s.islands[1].id = s.islands[0].id.clone());
    rejected(|s| s.nets[1].id = s.nets[0].id.clone());
    rejected(|s| s.nets[0].src = "lost".into());
    rejected(|s| s.nets[0].dst = "lost".into());
    rejected(|s| s.nets[0].dst = s.nets[0].src.clone());
    rejected(|s| s.nets[0].bus_width = 0);
}

#[test]
fn rejects_infeasible_geometry_and_contradictory_fabrics() {
    let mut pinned = design("hybrid_3d_8");
    pinned.iterations = 1;
    let layout = optimize_floorplan(&pinned).unwrap();
    assert_eq!(layout.baseline.origins["island_4"].tier, 1);
    assert_eq!(
        rejected(|s| s.die_width_um = 399.),
        FloorplanError::NoPacking
    );
    rejected(|s| s.islands[0].fixed_tier = Some(1));
    rejected(|s| s.nets[0].link = SpatialLinkType::HybridBond);
    for (link, fixed) in [
        (SpatialLinkType::SyncWire, 1),
        (SpatialLinkType::HybridBond, 0),
    ] {
        let error = rejected(|s| {
            s.tiers = 2;
            s.nets[0].link = link;
            s.islands[0].fixed_tier = Some(0);
            s.islands[1].fixed_tier = Some(fixed);
        });
        assert_eq!(error, FloorplanError::TierConflict);
    }
    rejected(|s| {
        s.tiers = 2;
        s.nets[2].dst = s.islands[0].id.clone();
        s.nets[2].link = SpatialLinkType::HybridBond;
    });
}

#[test]
fn rejects_out_of_range_work_before_search() {
    assert_eq!(
        rejected(|s| s.islands.resize(MAX_ISLANDS + 1, s.islands[0].clone())),
        FloorplanError::Limit("islands")
    );
    assert_eq!(
        rejected(|s| s.nets.resize(MAX_NETS + 1, s.nets[0].clone())),
        FloorplanError::Limit("nets")
    );
    assert_eq!(
        rejected(|s| s.iterations = MAX_ITERATIONS + 1),
        FloorplanError::Limit("iterations")
    );
    rejected(|s| s.iterations = 0);
    rejected(|s| s.tiers = 0);
    rejected(|s| s.tiers = MAX_TIERS + 1);
    rejected(|s| s.tiles_per_axis = MAX_TILES + 1);
    rejected(|s| s.tiles_per_axis = 0);
    rejected(|s| s.track_capacity = 0);
}

#[test]
fn verifies_grid_bounds_identity_and_overlap_on_import() {
    let s = design("linear_4");
    let original = optimize_floorplan(&s).unwrap().baseline;
    let mut p = original.clone();
    for x in [99.99975, 0.] {
        p.origins.get_mut("island_1").unwrap().x_um = x;
        assert_eq!(verify_legal(&s, &p), Err(FloorplanError::Overlap));
    }
    for x in [-0.00025, f64::NAN, 100.000125, 300.00025] {
        p.origins.get_mut("island_1").unwrap().x_um = x;
        assert_eq!(verify_legal(&s, &p), Err(FloorplanError::InvalidPlacement));
    }
    p = original;
    p.origins.get_mut("island_0").unwrap().tier = 1;
    assert_eq!(verify_legal(&s, &p), Err(FloorplanError::TierConflict));
    let removed = p.origins.remove("island_0").unwrap();
    assert!(verify_legal(&s, &p).is_err());
    p.origins.insert("other".into(), removed);
    assert!(verify_legal(&s, &p).is_err());
}

#[test]
fn report_escapes_cells_and_validates_every_number() {
    let mut spec = design("linear_4");
    let name = "a|b\n\"<c>&";
    spec.islands[0].id = name.into();
    spec.nets[0].src = name.into();
    let result = optimize_floorplan(&spec).unwrap();
    let mut suite = BTreeMap::from([(name.to_string(), result.clone())]);
    let report = render_report(&suite).unwrap();
    assert_eq!(
        report.json.matches(r#"a|b\n\"\u003cc\u003e\u0026"#).count(),
        5
    );
    assert!(
        report
            .markdown
            .contains("a&#124;bU+000A&#34;&#60;c&#62;&#38;")
    );
    assert!(!report.markdown.contains(name));
    let entry = suite.get_mut(name).unwrap();
    entry.optimized.metrics.elmore_ps = f64::NAN;
    assert_eq!(render_report(&suite), Err(FloorplanError::Inconsistent));
    suite.insert(name.into(), result);
    suite.get_mut(name).unwrap().baseline.total_cost = f64::INFINITY;
    assert!(render_report(&suite).is_err());
    assert!(render_report(&BTreeMap::new()).is_err());
}

#[test]
fn report_rejects_a_cost_regression_or_bad_iteration_count() {
    let mut s = optimize_floorplan(&design("diamond_6")).unwrap();
    std::mem::swap(&mut s.baseline, &mut s.optimized);
    let mut suite = BTreeMap::from([("d".into(), s)]);
    assert_eq!(render_report(&suite), Err(FloorplanError::Inconsistent));
    let s = suite.get_mut("d").unwrap();
    std::mem::swap(&mut s.baseline, &mut s.optimized);
    s.iterations = MAX_ITERATIONS + 1;
    assert_eq!(render_report(&suite), Err(FloorplanError::Inconsistent));
}

#[test]
fn changing_thermal_weight_moves_hot_endpoints_apart() {
    let mut s = design("linear_4");
    s.nets.truncate(1);
    s.islands[2].power_mw = 0.;
    s.islands[3].power_mw = 0.;
    s.weights = FloorplanWeights {
        wirelength: 1.,
        congestion: 0.,
        thermal: 0.,
        delay: 0.,
    };
    let shortest = optimize_floorplan(&s).unwrap().optimized;
    close(shortest.total_cost, 3200.);
    s.weights.wirelength = 0.;
    s.weights.thermal = 1.;
    let coolest = optimize_floorplan(&s).unwrap().optimized;
    close(coolest.metrics.wirelength_um, 300.);
    close(coolest.total_cost, 400. / 310.);
    assert!(coolest.metrics.thermal_coupling < shortest.metrics.thermal_coupling);
}

#[test]
fn maximum_net_and_island_counts_do_not_truncate_track_demand() {
    let mut s = design("linear_4");
    s.die_width_um = 800.;
    s.die_height_um = 800.;
    s.tiles_per_axis = MAX_TILES;
    s.tiers = MAX_TIERS;
    s.iterations = 2;
    s.islands = (0..MAX_ISLANDS)
        .map(|i| IslandBox {
            id: format!("island_{i}"),
            ..s.islands[0].clone()
        })
        .collect();
    s.nets = (0..MAX_NETS)
        .map(|i| Net {
            id: format!("parallel_{i}"),
            bus_width: u16::MAX,
            dst: "island_63".into(),
            ..s.nets[0].clone()
        })
        .collect();
    let solution = optimize_floorplan(&s).unwrap();
    let m = solution.baseline.metrics;
    let peak = MAX_NETS as u32 * u32::from(u16::MAX);
    assert_eq!(m.peak_tracks, peak);
    assert_eq!(m.overflow_tracks, 56 * u64::from(peak - s.track_capacity));
    verify_legal(&s, &solution.optimized).unwrap();
}
