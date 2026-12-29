#![doc = "Regression tests for static ETG convex-hull geometry, fail-closed ATG bounds, fabric legality, 3D vertical ETG demand, and 2LAL Chain::check import."]

use std::collections::BTreeMap;

use recant_layout::etg_floorplan::*;
use recant_layout::spatial_floorplan::{self, FloorplanSpec, FloorplanWeights, IslandBox, Net};
use recant_layout::spatial_links::{SpatialLinkType, TierCoord};

fn close(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "actual={actual} expected={expected} tol={tol}"
    );
}

#[test]
fn andrews_monotone_chain_hull_and_etg_capacity_are_exact() {
    let pair = [Point2D::new(0.0, 0.0), Point2D::new(30.0, 40.0)];
    assert_eq!(convex_hull(&pair).unwrap().len(), 2);
    close(hull_perimeter(&pair).unwrap(), 100.0, 1e-9);
    close(etg_wire_capacity_bit_um(&pair, 16).unwrap(), 800.0, 1e-9);

    let square = [
        Point2D::new(0.0, 0.0),
        Point2D::new(100.0, 0.0),
        Point2D::new(100.0, 100.0),
        Point2D::new(0.0, 100.0),
        Point2D::new(50.0, 50.0),
        Point2D::new(25.0, 75.0),
        Point2D::new(100.0, 0.0),
    ];
    assert_eq!(convex_hull(&square).unwrap().len(), 4);
    close(hull_perimeter(&square).unwrap(), 400.0, 1e-9);
    close(etg_wire_capacity_bit_um(&square, 16).unwrap(), 3200.0, 1e-9);
    close(hpwl_bit_um(&square, 16).unwrap(), 3200.0, 1e-9);
    close(single_axis_span_bit_um(&square, 16).unwrap(), 1600.0, 1e-9);

    let collinear = [
        Point2D::new(0.0, 0.0),
        Point2D::new(30.0, 40.0),
        Point2D::new(60.0, 80.0),
    ];
    assert_eq!(convex_hull(&collinear).unwrap().len(), 2);
    close(hull_perimeter(&collinear).unwrap(), 200.0, 1e-9);

    let single = [Point2D::new(10.0, 20.0)];
    close(hull_perimeter(&single).unwrap(), 0.0, 1e-12);
    assert_eq!(
        convex_hull(&[Point2D::new(f64::NAN, 0.0)]),
        Err(EtgError::NonFinite)
    );
    assert_eq!(
        convex_hull(&[Point2D::new(f64::INFINITY, 0.0)]),
        Err(EtgError::NonFinite)
    );
    assert_eq!(
        etg_wire_capacity_bit_um(&[Point2D::new(-1e308, 0.0), Point2D::new(1e308, 0.0)], 16),
        Err(EtgError::NonFinite)
    );
    assert_eq!(
        etg_wire_capacity_bit_um(&square, 0),
        Err(EtgError::Invalid("bit_width"))
    );
}

#[test]
fn atg_gate_enforces_exact_boundaries_overflow_and_empty_fail_closed() {
    let alpha = QuantizationSpec {
        total_bits: 16,
        dropped_lsb_bits: 4.0,
    }
    .alpha()
    .unwrap();
    let beta = RnsModuli {
        full_moduli: vec![7, 11, 13, 17],
        retained_moduli: vec![7, 11, 13],
    }
    .beta()
    .unwrap();
    assert_eq!(
        RnsModuli {
            full_moduli: vec![6, 9, 11],
            retained_moduli: vec![6, 11],
        }
        .beta(),
        Err(EtgError::NonCoprimeModuli)
    );

    let etg = 0.5 * 400.0 * 16.0;
    let bound = (1.0 - alpha - beta) * etg;
    let tiny_deficit = evaluate_atg_gate(&AtgGateInput {
        net_id: "tiny_deficit".into(),
        terminal_count: 4,
        hull_perimeter_um: 400.0,
        bit_width: 16,
        alpha,
        beta,
        provisioned_capacity_bit_um: bound - 4.5e-13,
    })
    .unwrap();
    assert_eq!(tiny_deficit.verdict, AtgVerdict::WireBoundViolation);
    assert!(tiny_deficit.required_extra_bits >= 1);

    let near_one = evaluate_atg_gate(&AtgGateInput {
        net_id: "near_one_valid".into(),
        terminal_count: 4,
        hull_perimeter_um: 400.0,
        bit_width: 16,
        alpha: 0.5,
        beta: 0.5 - 5e-13,
        provisioned_capacity_bit_um: 1.0,
    })
    .unwrap();
    assert_eq!(near_one.verdict, AtgVerdict::Pass);

    let exact_one = evaluate_atg_gate(&AtgGateInput {
        net_id: "exact_one_collapse".into(),
        terminal_count: 4,
        hull_perimeter_um: 400.0,
        bit_width: 16,
        alpha: 0.6,
        beta: 0.4,
        provisioned_capacity_bit_um: etg,
    })
    .unwrap();
    assert_eq!(exact_one.verdict, AtgVerdict::InformationCollapse);

    let huge_perim = evaluate_atg_gate(&AtgGateInput {
        net_id: "huge_perim".into(),
        terminal_count: 3,
        hull_perimeter_um: f64::MAX / 2.0,
        bit_width: 16,
        alpha: 0.1,
        beta: 0.1,
        provisioned_capacity_bit_um: 100.0,
    });
    assert_eq!(huge_perim, Err(EtgError::NonFinite));

    assert_eq!(
        check_design_atg_gate(&[]),
        Err(EtgError::Invalid("empty_atg_inputs"))
    );

    let mut empty_graph = systolic_4x4_r4lal();
    empty_graph.hyperedges.clear();
    assert_eq!(
        analyze_packed_spec(&empty_graph),
        Err(EtgError::Invalid("empty_hyperedges"))
    );
}

#[test]
fn imported_one_track_design_preserves_exact_capacity_and_fails_atg() {
    let mut suite = spatial_floorplan::canonical_suite();
    let mut mesh = suite.remove("mesh_3x3").unwrap();
    mesh.track_capacity = 1;
    let lifted = from_spatial_floorplan_spec("mesh_1track", &mesh);
    assert_eq!(
        lifted.track_capacity, 1,
        "from_spatial_floorplan_spec must not silently inflate track_capacity"
    );
    let res = analyze_packed_spec(&lifted).unwrap();
    assert!(!res.atg_summary.all_pass);
    assert!(res.atg_summary.wire_violations > 0);
    assert!(res.evaluation.metrics.overflow_tracks > 0);
}

#[test]
fn vertical_3d_hybrid_bond_etg_demand_fails_one_track_limit() {
    let spec = HypergraphSpec {
        name: "stacked_vertical_hybrid_bond".into(),
        die_width_um: 100.0,
        die_height_um: 100.0,
        tiers: 2,
        tiles_per_axis: 4,
        track_capacity: 1,
        macros: vec![
            MacroNode {
                id: "m0".into(),
                width_um: 40.0,
                height_um: 40.0,
                fixed_tier: Some(0),
            },
            MacroNode {
                id: "m1".into(),
                width_um: 40.0,
                height_um: 40.0,
                fixed_tier: Some(1),
            },
        ],
        hyperedges: vec![Hyperedge {
            id: "hb_vertical".into(),
            terminals: vec!["m0".into(), "m1".into()],
            bit_width: 64,
            kind: HyperedgeKind::Datapath,
            link: SpatialLinkType::HybridBond,
        }],
        atg_quant: QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 2.0,
        },
        atg_rns: RnsModuli {
            full_moduli: vec![7, 11, 13, 17],
            retained_moduli: vec![7, 11, 13],
        },
    };
    let origins = BTreeMap::from([
        ("m0".into(), TierCoord::new(0, 0.0, 0.0)),
        ("m1".into(), TierCoord::new(1, 0.0, 0.0)),
    ]);
    let res = analyze_placement(&spec, &origins).unwrap();
    let net = &res.evaluation.nets[0];
    close(net.planar_perimeter_um, 0.0, 1e-12);
    assert!(net.vertical_span_um > 0.0);
    assert!(net.etg_bit_um > 0.0);
    assert_eq!(net.peak_channel_demand_tracks, 64);
    assert!(!res.atg_summary.all_pass);
    assert_eq!(res.atg_summary.wire_violations, 1);
    assert_eq!(
        res.atg_summary.reports[0].verdict,
        AtgVerdict::WireBoundViolation
    );
}

#[test]
fn placement_validation_enforces_fabric_legality_and_geometric_bounds() {
    let base_spec = |link: SpatialLinkType| HypergraphSpec {
        name: "fabric_check".into(),
        die_width_um: 200.0,
        die_height_um: 200.0,
        tiers: 2,
        tiles_per_axis: 4,
        track_capacity: 64,
        macros: vec![
            MacroNode {
                id: "a".into(),
                width_um: 40.0,
                height_um: 40.0,
                fixed_tier: None,
            },
            MacroNode {
                id: "b".into(),
                width_um: 40.0,
                height_um: 40.0,
                fixed_tier: None,
            },
        ],
        hyperedges: vec![Hyperedge {
            id: "link0".into(),
            terminals: vec!["a".into(), "b".into()],
            bit_width: 16,
            kind: HyperedgeKind::Datapath,
            link,
        }],
        atg_quant: QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 2.0,
        },
        atg_rns: RnsModuli {
            full_moduli: vec![7, 11, 13, 17],
            retained_moduli: vec![7, 11, 13],
        },
    };

    let same_tier = BTreeMap::from([
        ("a".into(), TierCoord::new(0, 0.0, 0.0)),
        ("b".into(), TierCoord::new(0, 60.0, 0.0)),
    ]);
    let cross_tier = BTreeMap::from([
        ("a".into(), TierCoord::new(0, 0.0, 0.0)),
        ("b".into(), TierCoord::new(1, 60.0, 0.0)),
    ]);
    let overlapping = BTreeMap::from([
        ("a".into(), TierCoord::new(0, 0.0, 0.0)),
        ("b".into(), TierCoord::new(0, 10.0, 0.0)),
    ]);

    assert_eq!(
        verify_placement(&base_spec(SpatialLinkType::HybridBond), &same_tier),
        Err(EtgError::TierConflict)
    );
    assert!(verify_placement(&base_spec(SpatialLinkType::HybridBond), &cross_tier).is_ok());

    let mut fanout_hb = base_spec(SpatialLinkType::HybridBond);
    fanout_hb.macros.push(MacroNode {
        id: "c".into(),
        width_um: 40.0,
        height_um: 40.0,
        fixed_tier: None,
    });
    fanout_hb.hyperedges[0].terminals = vec!["a".into(), "b".into(), "c".into()];
    let fanout_010 = BTreeMap::from([
        ("a".into(), TierCoord::new(0, 0.0, 0.0)),
        ("b".into(), TierCoord::new(1, 0.0, 0.0)),
        ("c".into(), TierCoord::new(0, 60.0, 0.0)),
    ]);
    assert_eq!(
        verify_placement(&fanout_hb, &fanout_010),
        Err(EtgError::TierConflict)
    );

    for planar in [
        SpatialLinkType::SyncWire,
        SpatialLinkType::SerDes,
        SpatialLinkType::OpticalWdm,
    ] {
        assert_eq!(
            verify_placement(&base_spec(planar), &cross_tier),
            Err(EtgError::FabricConflict("planar_link_cannot_cross_tiers"))
        );
        assert!(verify_placement(&base_spec(planar), &same_tier).is_ok());
    }

    assert_eq!(
        verify_placement(&base_spec(SpatialLinkType::SyncWire), &overlapping),
        Err(EtgError::Overlap)
    );

    for bad_w in [f64::NAN, f64::INFINITY, -10.0, 0.0] {
        let mut bad = base_spec(SpatialLinkType::SyncWire);
        bad.macros[0].width_um = bad_w;
        assert!(matches!(
            verify_placement(&bad, &same_tier),
            Err(EtgError::Invalid("coordinate" | "dimensions"))
        ));
    }
    let mut bad_die = base_spec(SpatialLinkType::SyncWire);
    bad_die.die_width_um = f64::NAN;
    assert_eq!(
        verify_placement(&bad_die, &same_tier),
        Err(EtgError::Invalid("coordinate"))
    );
    let bad_coord = BTreeMap::from([
        ("a".into(), TierCoord::new(0, f64::NAN, 0.0)),
        ("b".into(), TierCoord::new(0, 60.0, 0.0)),
    ]);
    assert_eq!(
        verify_placement(&base_spec(SpatialLinkType::SyncWire), &bad_coord),
        Err(EtgError::InvalidPlacement)
    );
}

#[test]
fn lal2_chain_import_enforces_chain_check_and_rejects_illegal_or_unknown_inputs() {
    assert_eq!(
        from_lal2_chain(
            "bad_unknown",
            "cycles 1\nstage s 1 buf missing_ m2_ 10\n",
            4
        ),
        Err(EtgError::Invalid("chain_check_failed"))
    );
    let illegal_timing = "\
cycles 1
driven a 0 10
driven b 3 10
stage bad 1 buf a b 10
";
    assert_eq!(
        from_lal2_chain("bad_timing", illegal_timing, 4),
        Err(EtgError::Invalid("chain_check_failed"))
    );
    assert_eq!(
        from_lal2_chain("zero_copies", BCAST_MUX4_CHAIN, 0),
        Err(EtgError::Invalid("chain_spec_args"))
    );

    for spec in [
        bcast_mux4_macro_graph().unwrap(),
        adder4_macro_graph().unwrap(),
        butterfly4_macro_graph().unwrap(),
    ] {
        let res = analyze_packed_spec(&spec).unwrap();
        assert!(res.k3_hyperedge_count >= 2);
        assert!(res.atg_summary.all_pass, "{} ATG failed", spec.name);
        assert!(res.evaluation.metrics.k3_etg_bit_um > 0.0);
    }
}

#[test]
fn canonical_suite_and_spatial_floorplan_integration_are_deterministic() {
    let suite = run_static_etg_suite().unwrap();
    assert_eq!(suite.len(), 7);
    let rep1 = render_static_etg_report(&suite);
    let rep2 = render_static_etg_report(&run_static_etg_suite().unwrap());
    assert_eq!(rep1, rep2);
    assert!(rep1.json.contains("recant.layout.etg_atg_static.v1"));
    println!("{}", rep1.markdown);

    let sys8 = suite
        .iter()
        .find(|r| r.name == "systolic_8x8_r4lal")
        .unwrap();
    close(sys8.evaluation.metrics.k3_etg_bit_um, 191_949.9, 0.2);
    assert!(sys8.atg_summary.all_pass);

    let h3d = suite.iter().find(|r| r.name == "hybrid_3d_8").unwrap();
    assert_eq!(h3d.evaluation.metrics.tier_counts, [4, 4]);
    assert_eq!(h3d.track_capacity, 32);
    assert!(
        !h3d.atg_summary.all_pass && h3d.atg_summary.wire_violations > 0,
        "unmodified hybrid_3d_8 (32 tracks vs 64-bit HybridBond) must fail ATG honestly"
    );

    let mut h3d_prov = hybrid_3d_8_hypergraph();
    h3d_prov.track_capacity = 288;
    let h3d_ok = analyze_packed_spec(&h3d_prov).unwrap();
    assert!(h3d_ok.atg_summary.all_pass);

    let mut ed2028 = spatial_floorplan::canonical_suite();
    for key in ["mesh_3x3", "hybrid_3d_8"] {
        let raw = ed2028.remove(key).unwrap();
        let solved = spatial_floorplan::optimize_floorplan(&raw).unwrap();
        let lifted = from_spatial_floorplan_spec(key, &raw);
        let eval = analyze_placement(&lifted, &solved.optimized.origins).unwrap();
        assert_eq!(eval.track_capacity, raw.track_capacity);
        assert!(eval.evaluation.metrics.total_etg_bit_um > 0.0);
    }
}

#[test]
fn surgical_regressions_parallel_nets_chain_simd_width_and_pinned_2color() {
    let make_fp = |tiers: u8, cap: u32, link: SpatialLinkType, width: u16| FloorplanSpec {
        die_width_um: 200.0,
        die_height_um: 200.0,
        tiers,
        tiles_per_axis: 4,
        track_capacity: cap,
        islands: vec![
            IslandBox {
                id: "i0".into(),
                width_um: 40.0,
                height_um: 40.0,
                power_mw: 10.0,
                fixed_tier: Some(0),
            },
            IslandBox {
                id: "i1".into(),
                width_um: 40.0,
                height_um: 40.0,
                power_mw: 10.0,
                fixed_tier: Some(tiers - 1),
            },
        ],
        nets: vec![
            Net {
                id: "p0".into(),
                src: "i0".into(),
                dst: "i1".into(),
                link,
                weight: 1.0,
                bus_width: width,
            },
            Net {
                id: "p1".into(),
                src: "i0".into(),
                dst: "i1".into(),
                link,
                weight: 1.0,
                bus_width: width,
            },
        ],
        weights: FloorplanWeights::default(),
        iterations: 16,
        seed: 1,
    };
    let zero_atg = |s: &mut HypergraphSpec| {
        s.atg_quant = QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 0.0,
        };
        s.atg_rns = RnsModuli {
            full_moduli: vec![7, 11],
            retained_moduli: vec![7, 11],
        };
    };

    let mut par =
        from_spatial_floorplan_spec("par_sync", &make_fp(1, 32, SpatialLinkType::SyncWire, 32));
    zero_atg(&mut par);
    assert_eq!(par.hyperedges.len(), 2);
    let par_res = analyze_packed_spec(&par).unwrap();
    assert_eq!(par_res.evaluation.metrics.peak_tracks, 64);
    assert!(!par_res.atg_summary.all_pass && par_res.atg_summary.wire_violations == 2);

    let mut hb =
        from_spatial_floorplan_spec("par_hb", &make_fp(2, 64, SpatialLinkType::HybridBond, 64));
    zero_atg(&mut hb);
    let stacked = BTreeMap::from([
        ("i0".into(), TierCoord::new(0, 0.0, 0.0)),
        ("i1".into(), TierCoord::new(1, 0.0, 0.0)),
    ]);
    let hb_res = analyze_placement(&hb, &stacked).unwrap();
    assert_eq!(hb_res.evaluation.metrics.peak_tracks, 128);
    assert!(!hb_res.atg_summary.all_pass && hb_res.atg_summary.wire_violations == 2);
    hb.track_capacity = 128;
    assert!(
        analyze_placement(&hb, &stacked)
            .unwrap()
            .atg_summary
            .all_pass
    );

    let b128 = from_lal2_chain("bcast_128", BCAST_MUX4_CHAIN, 128).unwrap();
    assert!(b128.hyperedges.iter().all(|h| h.bit_width == 128));
    let b128_res = analyze_packed_spec(&b128).unwrap();
    assert_eq!(b128_res.evaluation.metrics.peak_tracks, 1_024);
    assert!(!b128_res.atg_summary.all_pass && b128_res.atg_summary.wire_violations > 0);
    assert_eq!(
        from_lal2_chain("bcast_ovf", BCAST_MUX4_CHAIN, 65_537),
        Err(EtgError::Invalid("simd_copies_overflow"))
    );

    let mut pin4 = hybrid_3d_8_hypergraph();
    for m in &mut pin4.macros {
        m.fixed_tier = None;
    }
    pin4.macros[4].fixed_tier = Some(0);
    let origins = pack_legal_placement(&pin4).unwrap();
    assert_eq!(origins["island_4"].tier, 0);
    assert_eq!(origins["island_0"].tier, 1);
    assert!(analyze_placement(&pin4, &origins).is_ok());
}
