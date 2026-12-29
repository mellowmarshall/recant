#![doc = "Adversarial unit and integration tests for v2 spatial_floorplan: 2D FM, i128 HPWL refinement, 3D legality, determinism, and static ETG/ATG composition."]

use recant_layout::etg_floorplan::{
    EtgError, Hyperedge, HyperedgeKind, HypergraphSpec, MacroNode, QuantizationSpec, RnsModuli,
    adder4_macro_graph, analyze_placement, bcast_mux4_macro_graph, butterfly4_macro_graph,
    from_spatial_floorplan_spec, hybrid_3d_8_hypergraph, static_etg_benchmark_suite,
    systolic_4x4_r4lal, verify_placement,
};
use recant_layout::spatial_floorplan::{
    FloorplanError, FmConfig, FmGraph, FmHpwlConfig, FmHyperedge, analyze_with_etg_gate,
    bipartition_fm, canonical_suite, optimize_floorplan, optimize_floorplan_analyzed,
    optimize_floorplan_verified, optimize_hypergraph, verify_legal, verify_with_etg_gate,
};
use recant_layout::spatial_links::SpatialLinkType;

fn interleaved_two_cliques(n: usize, unequal_areas: bool) -> FmGraph {
    assert!(n >= 4 && n.is_multiple_of(2));
    let mut edges = Vec::new();
    for parity in 0..2 {
        let clique: Vec<usize> = (0..n).filter(|i| i % 2 == parity).collect();
        for a in 0..clique.len() {
            for b in (a + 1)..clique.len() {
                edges.push(FmHyperedge {
                    nodes: vec![clique[a], clique[b]],
                    weight: 10,
                    fixed0: false,
                    fixed1: false,
                });
            }
        }
        if clique.len() >= 3 {
            edges.push(FmHyperedge {
                nodes: clique,
                weight: 25,
                fixed0: false,
                fixed1: false,
            });
        }
    }
    let node_areas = (0..n)
        .map(|i| {
            if unequal_areas {
                (i as i128 % 3) + 1
            } else {
                10
            }
        })
        .collect();
    FmGraph {
        node_areas,
        node_tiers: vec![0; n],
        edges,
    }
}

#[test]
fn fm_makes_nonzero_improving_moves_on_small_even_regions_even_at_tight_tolerance() {
    for n in [4usize, 8, 16] {
        for unequal in [false, true] {
            for tol_bps in [2_000u32, 100u32] {
                let g = interleaved_two_cliques(n, unequal);
                let res = bipartition_fm(
                    &g,
                    &FmConfig {
                        balance_tol_bps: tol_bps,
                        multi_starts: 6,
                        max_passes: 16,
                        seed: 42,
                    },
                )
                .unwrap();
                assert!(
                    res.moves_applied > 0,
                    "n={n} unequal={unequal} tol={tol_bps} must not lock up at 0 moves"
                );
                assert!(
                    res.initial_cut > 0,
                    "interleaved natural order must have positive initial cut"
                );
                assert_eq!(
                    res.final_cut, 0,
                    "n={n} unequal={unequal} tol={tol_bps} should find exact 0-cut separation"
                );
                let ones = res.side.iter().filter(|&&s| s).count();
                assert!(ones >= 1 && ones < n, "n={n} split must be non-empty");
            }
        }
    }
}

#[test]
fn fm_terminal_propagation_and_n2_paired_swap_align_to_external_pins() {
    let n2 = FmGraph {
        node_areas: vec![10, 10],
        node_tiers: vec![0, 0],
        edges: vec![
            FmHyperedge {
                nodes: vec![0],
                weight: 100,
                fixed0: false,
                fixed1: true,
            },
            FmHyperedge {
                nodes: vec![1],
                weight: 100,
                fixed0: true,
                fixed1: false,
            },
        ],
    };
    let r2 = bipartition_fm(
        &n2,
        &FmConfig {
            balance_tol_bps: 100,
            multi_starts: 1,
            max_passes: 8,
            seed: 7,
        },
    )
    .unwrap();
    assert!(r2.moves_applied >= 2);
    assert_eq!(r2.final_cut, 0);
    assert!(r2.side[0] && !r2.side[1]);

    let n8 = FmGraph {
        node_areas: vec![10; 8],
        node_tiers: vec![0; 8],
        edges: vec![
            FmHyperedge {
                nodes: vec![0, 2, 4, 6],
                weight: 30,
                fixed0: false,
                fixed1: true,
            },
            FmHyperedge {
                nodes: vec![1, 3, 5, 7],
                weight: 30,
                fixed0: true,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![0, 1],
                weight: 5,
                fixed0: false,
                fixed1: false,
            },
        ],
    };
    let r8 = bipartition_fm(
        &n8,
        &FmConfig {
            balance_tol_bps: 500,
            multi_starts: 4,
            max_passes: 12,
            seed: 19,
        },
    )
    .unwrap();
    assert!(r8.moves_applied > 0);
    assert_eq!(r8.final_cut, 5);
    for i in [0, 2, 4, 6] {
        assert!(r8.side[i], "node {i} must follow fixed1 pin");
    }
    for i in [1, 3, 5, 7] {
        assert!(!r8.side[i], "node {i} must follow fixed0 pin");
    }
}

#[test]
fn fm_beats_naive_cut_on_multicut_hypergraph_with_k3_nets() {
    let g = FmGraph {
        node_areas: vec![12; 12],
        node_tiers: vec![0; 12],
        edges: vec![
            FmHyperedge {
                nodes: vec![0, 3, 6, 9],
                weight: 40,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![1, 4, 7, 10],
                weight: 40,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![2, 5, 8, 11],
                weight: 40,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![0, 1, 3, 4],
                weight: 20,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![2, 5],
                weight: 20,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![6, 9, 7, 10],
                weight: 20,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![0, 2],
                weight: 3,
                fixed0: false,
                fixed1: false,
            },
        ],
    };
    let res = bipartition_fm(&g, &FmConfig::default()).unwrap();
    assert!(res.moves_applied > 0);
    assert!(
        res.final_cut < res.initial_cut,
        "FM cut {} must strictly beat naive cut {}",
        res.final_cut,
        res.initial_cut
    );
    assert!(res.final_cut <= 23, "got cut {}", res.final_cut);
}

#[test]
fn all_canonical_2d_and_3d_specs_pass_both_spatial_and_etg_verifiers() {
    for (name, spec) in canonical_suite() {
        let analyzed = optimize_floorplan_analyzed(&name, &spec).unwrap();
        verify_legal(&spec, &analyzed.solution.baseline).unwrap();
        verify_legal(&spec, &analyzed.solution.optimized).unwrap();
        assert!(analyzed.solution.optimized.total_cost <= analyzed.solution.baseline.total_cost);
        assert_eq!(analyzed.optimized_etg.track_capacity, spec.track_capacity);
        assert!(analyzed.optimized_etg.evaluation.metrics.total_etg_bit_um > 0.0);
        let recheck = analyze_with_etg_gate(&name, &spec, &analyzed.solution.optimized).unwrap();
        assert_eq!(recheck, analyzed.optimized_etg);
        if name != "linear_4" {
            assert!(
                analyzed.optimized_etg.evaluation.metrics.total_hpwl_bit_um
                    < analyzed.baseline_etg.evaluation.metrics.total_hpwl_bit_um,
                "{name} HPWL should improve"
            );
        }
        if name == "hybrid_3d_8" {
            assert_eq!(
                analyzed.optimized_etg.evaluation.metrics.tier_counts,
                [4, 4]
            );
            assert_eq!(analyzed.solution.optimized.origins["island_0"].tier, 0);
            assert_eq!(analyzed.solution.optimized.origins["island_4"].tier, 1);
            assert!(!analyzed.atg_passed());
            assert_eq!(
                optimize_floorplan_verified(&name, &spec),
                Err(FloorplanError::Limit("atg_gate_failed"))
            );
            assert_eq!(
                verify_with_etg_gate(&name, &spec, &analyzed.solution.optimized),
                Err(EtgError::Limit("atg_wire_bound"))
            );
            let mut prov = spec.clone();
            prov.track_capacity = 64;
            let ok = optimize_floorplan_verified(&name, &prov).unwrap();
            assert!(ok.atg_passed());
            verify_with_etg_gate(&name, &prov, &ok.solution.optimized).unwrap();
        } else {
            let ok = optimize_floorplan_verified(&name, &spec).unwrap();
            assert!(ok.atg_passed());
            verify_with_etg_gate(&name, &spec, &ok.solution.optimized).unwrap();
        }
    }

    for spec in static_etg_benchmark_suite().unwrap() {
        let res = optimize_hypergraph(&spec, &FmHpwlConfig::default()).unwrap();
        verify_placement(&spec, &res.baseline.evaluation.origins).unwrap();
        verify_placement(&spec, &res.fm_seed.evaluation.origins).unwrap();
        verify_placement(&spec, &res.optimized.evaluation.origins).unwrap();
        assert_eq!(
            analyze_placement(&spec, &res.optimized.evaluation.origins).unwrap(),
            res.optimized
        );
        assert!(
            res.fm_moves_applied > 0,
            "{} must execute FM moves",
            spec.name
        );
        assert!(
            res.optimized_hpwl_dbu2 <= res.fm_seed_hpwl_dbu2,
            "{} HPWL refiner must not regress FM seed",
            spec.name
        );
    }
}

#[test]
fn fabric_3d_tier_pins_and_contradictory_specs_are_enforced_fail_closed() {
    let mut h3d = hybrid_3d_8_hypergraph();
    for m in &mut h3d.macros {
        m.fixed_tier = None;
    }
    h3d.macros[4].fixed_tier = Some(0);
    let res = optimize_hypergraph(&h3d, &FmHpwlConfig::default()).unwrap();
    assert_eq!(res.optimized.evaluation.origins["island_4"].tier, 0);
    assert_eq!(res.optimized.evaluation.origins["island_0"].tier, 1);
    assert_eq!(res.optimized.evaluation.metrics.tier_counts, [4, 4]);
    verify_placement(&h3d, &res.optimized.evaluation.origins).unwrap();

    let bad_spec = HypergraphSpec {
        name: "bad_3d_conflict".into(),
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
                fixed_tier: Some(0),
            },
            MacroNode {
                id: "b".into(),
                width_um: 40.0,
                height_um: 40.0,
                fixed_tier: Some(0),
            },
        ],
        hyperedges: vec![Hyperedge {
            id: "hb_illegal".into(),
            terminals: vec!["a".into(), "b".into()],
            bit_width: 32,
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
    assert_eq!(
        optimize_hypergraph(&bad_spec, &FmHpwlConfig::default()),
        Err(EtgError::TierConflict)
    );
}

#[test]
fn cross_platform_bit_exact_determinism_on_repeat_runs() {
    let cfg = FmHpwlConfig {
        seed: 1337,
        ..FmHpwlConfig::default()
    };
    for spec in [
        bcast_mux4_macro_graph().unwrap(),
        adder4_macro_graph().unwrap(),
        butterfly4_macro_graph().unwrap(),
        systolic_4x4_r4lal(),
        hybrid_3d_8_hypergraph(),
    ] {
        let a = optimize_hypergraph(&spec, &cfg).unwrap();
        let b = optimize_hypergraph(&spec, &cfg).unwrap();
        assert_eq!(a.fm_moves_applied, b.fm_moves_applied, "{}", spec.name);
        assert_eq!(a.baseline_hpwl_dbu2, b.baseline_hpwl_dbu2, "{}", spec.name);
        assert_eq!(a.fm_seed_hpwl_dbu2, b.fm_seed_hpwl_dbu2, "{}", spec.name);
        assert_eq!(
            a.optimized_hpwl_dbu2, b.optimized_hpwl_dbu2,
            "{}",
            spec.name
        );
        assert_eq!(
            a.optimized.evaluation.metrics.total_etg_bit_um.to_bits(),
            b.optimized.evaluation.metrics.total_etg_bit_um.to_bits(),
            "{}",
            spec.name
        );
        assert_eq!(
            a.optimized.evaluation.metrics.k3_etg_bit_um.to_bits(),
            b.optimized.evaluation.metrics.k3_etg_bit_um.to_bits(),
            "{}",
            spec.name
        );
        for (id, pa) in &a.optimized.evaluation.origins {
            let pb = b.optimized.evaluation.origins[id];
            assert_eq!(pa.tier, pb.tier);
            assert_eq!(pa.x_um.to_bits(), pb.x_um.to_bits());
            assert_eq!(pa.y_um.to_bits(), pb.y_um.to_bits());
        }
    }

    for (name, spec) in canonical_suite() {
        let a = optimize_floorplan_analyzed(&name, &spec).unwrap();
        let b = optimize_floorplan_analyzed(&name, &spec).unwrap();
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn multiseed_fm_hpwl_strictly_improves_chain_benchmarks_and_ed2028_specs() {
    for spec in [
        adder4_macro_graph().unwrap(),
        butterfly4_macro_graph().unwrap(),
    ] {
        for seed in 1..=4_u64 {
            let res = optimize_hypergraph(
                &spec,
                &FmHpwlConfig {
                    seed,
                    ..FmHpwlConfig::default()
                },
            )
            .unwrap();
            assert!(
                res.optimized_hpwl_dbu2 < res.baseline_hpwl_dbu2,
                "{} seed {seed}: opt {} must beat base {}",
                spec.name,
                res.optimized_hpwl_dbu2,
                res.baseline_hpwl_dbu2
            );
            assert!(
                res.optimized.evaluation.metrics.k3_etg_bit_um
                    < res.baseline.evaluation.metrics.k3_etg_bit_um,
                "{} seed {seed}: opt k3 ETG {} must beat base {}",
                spec.name,
                res.optimized.evaluation.metrics.k3_etg_bit_um,
                res.baseline.evaluation.metrics.k3_etg_bit_um
            );
            assert!(
                res.optimized.atg_summary.all_pass,
                "{} seed {seed}: ATG must pass",
                spec.name
            );
        }
    }

    let suite = canonical_suite();
    for key in ["mesh_3x3", "hybrid_3d_8", "hotspot_cluster_8"] {
        let mut spec = suite[key].clone();
        let lifted = from_spatial_floorplan_spec(key, &spec);
        for seed in 1..=4_u64 {
            spec.seed = seed;
            let sol = optimize_floorplan(&spec).unwrap();
            assert!(sol.optimized.total_cost < sol.baseline.total_cost);
            let hg = optimize_hypergraph(
                &lifted,
                &FmHpwlConfig {
                    seed,
                    ..FmHpwlConfig::default()
                },
            )
            .unwrap();
            assert!(
                hg.optimized_hpwl_dbu2 < hg.baseline_hpwl_dbu2,
                "{key} seed {seed} HPWL must beat row-major baseline"
            );
        }
    }
}
