#![doc = "Adversarial FM unit tests: validation, overflow guards, tight count bounds, constant fixed-pin cuts, and max_passes=0."]

use recant_layout::etg_floorplan::adder4_macro_graph;
use recant_layout::spatial_floorplan::{
    FloorplanError, FmConfig, FmGraph, FmHyperedge, MAX_BALANCE_TOL_BPS, MAX_FM_PASSES,
    MAX_FM_STARTS, bipartition_fm,
};

fn valid_small_graph() -> FmGraph {
    FmGraph {
        node_areas: vec![10, 10, 10, 10],
        node_tiers: vec![0, 0, 0, 0],
        edges: vec![
            FmHyperedge {
                nodes: vec![0, 2],
                weight: 10,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![1, 3],
                weight: 10,
                fixed0: false,
                fixed1: false,
            },
        ],
    }
}

#[test]
fn fm_rejects_invalid_config_oob_nodes_bad_tiers_and_i128_overflow() {
    let g = valid_small_graph();
    assert_eq!(
        bipartition_fm(
            &g,
            &FmConfig {
                multi_starts: 0,
                ..FmConfig::default()
            }
        ),
        Err(FloorplanError::Invalid("multi_starts"))
    );
    assert_eq!(
        bipartition_fm(
            &g,
            &FmConfig {
                multi_starts: usize::MAX,
                ..FmConfig::default()
            }
        ),
        Err(FloorplanError::Limit("multi_starts"))
    );
    assert_eq!(
        bipartition_fm(
            &g,
            &FmConfig {
                multi_starts: MAX_FM_STARTS + 1,
                ..FmConfig::default()
            }
        ),
        Err(FloorplanError::Limit("multi_starts"))
    );
    assert_eq!(
        bipartition_fm(
            &g,
            &FmConfig {
                max_passes: MAX_FM_PASSES + 1,
                ..FmConfig::default()
            }
        ),
        Err(FloorplanError::Limit("max_passes"))
    );
    assert_eq!(
        bipartition_fm(
            &g,
            &FmConfig {
                balance_tol_bps: MAX_BALANCE_TOL_BPS + 1,
                ..FmConfig::default()
            }
        ),
        Err(FloorplanError::Invalid("balance_tol_bps"))
    );

    let mut oob = g.clone();
    oob.edges[0].nodes.push(4);
    assert_eq!(
        bipartition_fm(&oob, &FmConfig::default()),
        Err(FloorplanError::Invalid("node_index"))
    );

    let mut bad_tier = g.clone();
    bad_tier.node_tiers[1] = 2;
    assert_eq!(
        bipartition_fm(&bad_tier, &FmConfig::default()),
        Err(FloorplanError::TierConflict)
    );

    let mut bad_tier_len = g.clone();
    bad_tier_len.node_tiers.pop();
    assert_eq!(
        bipartition_fm(&bad_tier_len, &FmConfig::default()),
        Err(FloorplanError::Invalid("node_tiers"))
    );

    let mut bad_area = g.clone();
    bad_area.node_areas[0] = 0;
    assert_eq!(
        bipartition_fm(&bad_area, &FmConfig::default()),
        Err(FloorplanError::Invalid("node_area"))
    );

    let mut ovf_area = g.clone();
    ovf_area.node_areas[0] = i128::MAX;
    assert_eq!(
        bipartition_fm(&ovf_area, &FmConfig::default()),
        Err(FloorplanError::Invalid("area_overflow"))
    );

    let mut ovf_w = g.clone();
    ovf_w.edges[0].weight = i128::MAX;
    assert_eq!(
        bipartition_fm(&ovf_w, &FmConfig::default()),
        Err(FloorplanError::Invalid("weight_overflow"))
    );

    let mut ovf_sum = g;
    ovf_sum.edges[0].weight = i128::MAX / 2;
    ovf_sum.edges[1].weight = i128::MAX / 2;
    assert_eq!(
        bipartition_fm(&ovf_sum, &FmConfig::default()),
        Err(FloorplanError::Invalid("weight_overflow"))
    );
}

#[test]
fn fm_enforces_tight_count_bounds_on_heterogeneous_n20_and_chain_subgraphs() {
    let mut areas = vec![200i128; 8];
    areas.extend(vec![4i128; 12]);
    let mut edges = Vec::new();
    for i in 0..19 {
        edges.push(FmHyperedge {
            nodes: vec![i, i + 1],
            weight: 16,
            fixed0: false,
            fixed1: false,
        });
    }
    for i in 0..8 {
        edges.push(FmHyperedge {
            nodes: vec![i, i + 8, (i + 12) % 20],
            weight: 24,
            fixed0: i % 4 == 0,
            fixed1: i % 4 == 2,
        });
    }
    let hetero = FmGraph {
        node_areas: areas,
        node_tiers: vec![0; 20],
        edges,
    };
    for max_passes in [0usize, 16usize] {
        for seed in 1..=12_u64 {
            let res = bipartition_fm(
                &hetero,
                &FmConfig {
                    balance_tol_bps: 100,
                    multi_starts: 8,
                    max_passes,
                    seed,
                },
            )
            .unwrap();
            let ones = res.side.iter().filter(|&&s| s).count();
            assert!(
                (9..=11).contains(&ones),
                "n=20 tol=100 passes={max_passes} seed={seed}: count1={ones} outside 9..=11"
            );
        }
    }

    let adder = adder4_macro_graph().unwrap();
    let n = 20usize;
    let slice_areas: Vec<i128> = adder.macros[..n]
        .iter()
        .map(|m| (m.width_um.ceil() as i128 * m.height_um.ceil() as i128).max(1))
        .collect();
    let mut slice_edges = Vec::new();
    for he in &adder.hyperedges {
        let mut nodes = Vec::new();
        for tid in &he.terminals {
            if let Some(pos) = adder.macros[..n].iter().position(|m| m.id == *tid) {
                nodes.push(pos);
            }
        }
        if nodes.len() >= 2 {
            slice_edges.push(FmHyperedge {
                nodes,
                weight: i128::from(he.bit_width),
                fixed0: false,
                fixed1: false,
            });
        }
    }
    let chain_sub = FmGraph {
        node_areas: slice_areas,
        node_tiers: vec![0; n],
        edges: slice_edges,
    };
    for seed in 1..=16_u64 {
        let res = bipartition_fm(
            &chain_sub,
            &FmConfig {
                balance_tol_bps: 100,
                multi_starts: 8,
                max_passes: 16,
                seed,
            },
        )
        .unwrap();
        let ones = res.side.iter().filter(|&&s| s).count();
        assert!(
            (9..=11).contains(&ones),
            "adder4 n=20 tol=100 seed={seed}: count1={ones} outside 9..=11"
        );
    }
}

#[test]
fn fm_preserves_constant_cut_for_both_fixed_pins_and_zero_moves_when_max_passes_zero() {
    let fixed_both = FmGraph {
        node_areas: vec![10, 10, 10, 10],
        node_tiers: vec![0, 0, 0, 0],
        edges: vec![
            FmHyperedge {
                nodes: vec![0, 1],
                weight: 50,
                fixed0: true,
                fixed1: true,
            },
            FmHyperedge {
                nodes: vec![],
                weight: 17,
                fixed0: true,
                fixed1: true,
            },
            FmHyperedge {
                nodes: vec![0, 2],
                weight: 20,
                fixed0: false,
                fixed1: false,
            },
            FmHyperedge {
                nodes: vec![1, 3],
                weight: 20,
                fixed0: false,
                fixed1: false,
            },
        ],
    };
    let r = bipartition_fm(&fixed_both, &FmConfig::default()).unwrap();
    assert_eq!(r.initial_cut, 67 + 40);
    assert_eq!(r.final_cut, 67);

    let g = valid_small_graph();
    let r0 = bipartition_fm(
        &g,
        &FmConfig {
            balance_tol_bps: 2_000,
            multi_starts: 1,
            max_passes: 0,
            seed: 9,
        },
    )
    .unwrap();
    assert_eq!(r0.moves_applied, 0);
    assert_eq!(r0.improving_passes, 0);
    assert_eq!(r0.final_cut, r0.initial_cut);
    assert_eq!(r0.side, vec![false, false, true, true]);
}
