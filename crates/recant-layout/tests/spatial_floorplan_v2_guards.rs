#![doc = "Fail-safe baseline/ATG/HPWL guard tests and 2D FM ablation tests for v2 spatial_floorplan."]

use recant_layout::etg_floorplan::{
    Hyperedge, HyperedgeKind, HypergraphSpec, MacroNode, QuantizationSpec, RnsModuli,
    butterfly4_macro_graph, pack_legal_placement, verify_placement,
};
use recant_layout::spatial_floorplan::{FmHpwlConfig, optimize_hypergraph};
use recant_layout::spatial_links::SpatialLinkType;

#[test]
fn optimize_hypergraph_guards_baseline_atg_hpwl_and_tight_packing_fallback() {
    let tight_spec = HypergraphSpec {
        name: "tight_hetero_fallback".into(),
        die_width_um: 100.0,
        die_height_um: 100.0,
        tiers: 1,
        tiles_per_axis: 4,
        track_capacity: 64,
        macros: vec![
            MacroNode {
                id: "m0".into(),
                width_um: 60.0,
                height_um: 60.0,
                fixed_tier: None,
            },
            MacroNode {
                id: "m1".into(),
                width_um: 40.0,
                height_um: 60.0,
                fixed_tier: None,
            },
            MacroNode {
                id: "m2".into(),
                width_um: 60.0,
                height_um: 40.0,
                fixed_tier: None,
            },
            MacroNode {
                id: "m3".into(),
                width_um: 40.0,
                height_um: 40.0,
                fixed_tier: None,
            },
        ],
        hyperedges: vec![
            Hyperedge {
                id: "e0".into(),
                terminals: vec!["m0".into(), "m1".into()],
                bit_width: 32,
                kind: HyperedgeKind::Datapath,
                link: SpatialLinkType::SyncWire,
            },
            Hyperedge {
                id: "e1".into(),
                terminals: vec!["m2".into(), "m3".into()],
                bit_width: 32,
                kind: HyperedgeKind::Datapath,
                link: SpatialLinkType::SyncWire,
            },
            Hyperedge {
                id: "e2".into(),
                terminals: vec!["m0".into(), "m2".into()],
                bit_width: 16,
                kind: HyperedgeKind::Datapath,
                link: SpatialLinkType::SyncWire,
            },
        ],
        atg_quant: QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 0.0,
        },
        atg_rns: RnsModuli {
            full_moduli: vec![7, 11],
            retained_moduli: vec![7, 11],
        },
    };
    assert!(pack_legal_placement(&tight_spec).is_ok());
    for seed in 1..=8_u64 {
        let res = optimize_hypergraph(
            &tight_spec,
            &FmHpwlConfig {
                seed,
                ..FmHpwlConfig::default()
            },
        )
        .unwrap();
        verify_placement(&tight_spec, &res.optimized.evaluation.origins).unwrap();
        assert!(res.baseline.atg_summary.all_pass);
        assert!(res.optimized.atg_summary.all_pass);
        assert!(res.optimized_hpwl_dbu2 <= res.baseline_hpwl_dbu2);
    }

    let mut state = 0x1234_5678_9abc_def0_u64;
    let mut next_u64 = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut checked_legal = 0usize;
    for case in 0..120_u64 {
        let n = 4 + (next_u64() % 6) as usize;
        let mut macros = Vec::with_capacity(n);
        for i in 0..n {
            macros.push(MacroNode {
                id: format!("m{i}"),
                width_um: (20 + (next_u64() % 5) * 15) as f64,
                height_um: (20 + (next_u64() % 5) * 15) as f64,
                fixed_tier: None,
            });
        }
        let m_edges = 3 + (next_u64() % 8) as usize;
        let mut hyperedges = Vec::with_capacity(m_edges);
        for e in 0..m_edges {
            let k = 2 + (next_u64() % 3).min((n - 2) as u64) as usize;
            let mut terms = Vec::with_capacity(k);
            while terms.len() < k {
                let id = format!("m{}", (next_u64() as usize) % n);
                if !terms.contains(&id) {
                    terms.push(id);
                }
            }
            hyperedges.push(Hyperedge {
                id: format!("e{e}"),
                terminals: terms,
                bit_width: [8u16, 16, 32][(next_u64() % 3) as usize],
                kind: if k >= 3 {
                    HyperedgeKind::Fanout
                } else {
                    HyperedgeKind::Datapath
                },
                link: SpatialLinkType::SyncWire,
            });
        }
        let die = (160 + (next_u64() % 4) * 40) as f64;
        let spec = HypergraphSpec {
            name: format!("fuzz_{case}"),
            die_width_um: die,
            die_height_um: die,
            tiers: 1,
            tiles_per_axis: 4,
            track_capacity: [32u32, 48, 64][(next_u64() % 3) as usize],
            macros,
            hyperedges,
            atg_quant: QuantizationSpec {
                total_bits: 16,
                dropped_lsb_bits: 0.0,
            },
            atg_rns: RnsModuli {
                full_moduli: vec![7, 11],
                retained_moduli: vec![7, 11],
            },
        };
        if pack_legal_placement(&spec).is_err() {
            continue;
        }
        checked_legal += 1;
        let out = optimize_hypergraph(
            &spec,
            &FmHpwlConfig {
                seed: case + 1,
                fm_starts: 4,
                fm_max_passes: 8,
                balance_tol_bps: 2_000,
                refine_passes: 4,
                ils_restarts: 1,
            },
        )
        .expect("legal baseline must never fail with false NoPacking");
        verify_placement(&spec, &out.baseline.evaluation.origins).unwrap();
        verify_placement(&spec, &out.fm_seed.evaluation.origins).unwrap();
        verify_placement(&spec, &out.optimized.evaluation.origins).unwrap();
        if out.baseline.atg_summary.all_pass {
            assert!(
                out.optimized.atg_summary.all_pass,
                "case {case}: ATG pass->fail regression"
            );
        }
        if out.baseline.atg_summary.all_pass == out.optimized.atg_summary.all_pass {
            assert!(
                out.optimized_hpwl_dbu2 <= out.baseline_hpwl_dbu2,
                "case {case}: HPWL regression {} > {}",
                out.optimized_hpwl_dbu2,
                out.baseline_hpwl_dbu2
            );
        }
    }
    assert!(checked_legal >= 40, "expected >=40 legal random specs");
}

#[test]
fn real_2d_fm_materially_outperforms_disabled_fm_on_butterfly4() {
    let spec = butterfly4_macro_graph().unwrap();
    let real_fm = optimize_hypergraph(
        &spec,
        &FmHpwlConfig {
            seed: 1,
            fm_starts: 8,
            fm_max_passes: 16,
            balance_tol_bps: 2_000,
            refine_passes: 8,
            ils_restarts: 2,
        },
    )
    .unwrap();
    let no_fm = optimize_hypergraph(
        &spec,
        &FmHpwlConfig {
            seed: 1,
            fm_starts: 1,
            fm_max_passes: 0,
            balance_tol_bps: 2_000,
            refine_passes: 8,
            ils_restarts: 2,
        },
    )
    .unwrap();

    assert!(real_fm.fm_moves_applied > 5_000);
    assert_eq!(no_fm.fm_moves_applied, 0);
    assert!(
        real_fm.fm_seed_hpwl_dbu2 * 10 < real_fm.baseline_hpwl_dbu2 * 5,
        "pure 2D FM seed ({}) must cut butterfly4 HPWL by >50% vs baseline ({})",
        real_fm.fm_seed_hpwl_dbu2,
        real_fm.baseline_hpwl_dbu2
    );
    assert!(
        real_fm.fm_seed_hpwl_dbu2 * 10 < no_fm.fm_seed_hpwl_dbu2 * 7,
        "2D FM seed ({}) must beat disabled-FM 2D split ({}) by >30%",
        real_fm.fm_seed_hpwl_dbu2,
        no_fm.fm_seed_hpwl_dbu2
    );
    assert!(
        real_fm.optimized_hpwl_dbu2 < no_fm.optimized_hpwl_dbu2,
        "2D FM + HPWL ({}) must strictly beat disabled-FM + HPWL ({})",
        real_fm.optimized_hpwl_dbu2,
        no_fm.optimized_hpwl_dbu2
    );
    assert!(
        real_fm.optimized.evaluation.metrics.k3_etg_bit_um
            < no_fm.optimized.evaluation.metrics.k3_etg_bit_um,
        "2D FM + HPWL k3 ETG ({:.1}) must strictly beat disabled-FM + HPWL ({:.1})",
        real_fm.optimized.evaluation.metrics.k3_etg_bit_um,
        no_fm.optimized.evaluation.metrics.k3_etg_bit_um
    );
}
