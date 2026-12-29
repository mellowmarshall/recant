#![doc = "Row-major R4LAL systolic MAC array graphs and exact-capacity Edition 2028 `spatial_floorplan` hypergraph lifting."]

use std::collections::{BTreeMap, BTreeSet};

use crate::spatial_floorplan::{self, FloorplanSpec};
use crate::spatial_links::SpatialLinkType;

use super::atg::{QuantizationSpec, RnsModuli};
use super::chain_graphs::{adder4_macro_graph, bcast_mux4_macro_graph, butterfly4_macro_graph};
use super::{Hyperedge, HyperedgeKind, HypergraphSpec, MacroNode, Result};

fn default_atg() -> (QuantizationSpec, RnsModuli) {
    (
        QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 2.0,
        },
        RnsModuli {
            full_moduli: vec![7, 11, 13, 17],
            retained_moduli: vec![7, 11, 13],
        },
    )
}

fn systolic_r4lal_grid(name: &str, dim: usize) -> HypergraphSpec {
    let pe_w = 100.0;
    let pe_h = 105.16;
    let mut macros = Vec::with_capacity(dim * dim);
    for idx in 0..(dim * dim) {
        let r_idx = idx / dim;
        let c_idx = idx % dim;
        macros.push(MacroNode {
            id: format!("pe_{r_idx}_{c_idx}"),
            width_um: pe_w,
            height_um: pe_h,
            fixed_tier: None,
        });
    }

    let mut hyperedges = Vec::new();
    for r_idx in 0..dim {
        hyperedges.push(Hyperedge {
            id: format!("act_row_{r_idx}"),
            terminals: (0..dim).map(|c| format!("pe_{r_idx}_{c}")).collect(),
            bit_width: 16,
            kind: HyperedgeKind::Fanout,
            link: SpatialLinkType::SyncWire,
        });
    }
    for c_idx in 0..dim {
        hyperedges.push(Hyperedge {
            id: format!("wgt_col_{c_idx}"),
            terminals: (0..dim).map(|r| format!("pe_{r}_{c_idx}")).collect(),
            bit_width: 16,
            kind: HyperedgeKind::SharedWeight,
            link: SpatialLinkType::SyncWire,
        });
    }
    hyperedges.push(Hyperedge {
        id: "clk_phase_spine".into(),
        terminals: (0..dim).map(|d| format!("pe_{d}_{d}")).collect(),
        bit_width: 8,
        kind: HyperedgeKind::ClockPhase,
        link: SpatialLinkType::SyncWire,
    });

    let (atg_quant, atg_rns) = default_atg();
    HypergraphSpec {
        name: name.to_string(),
        die_width_um: dim as f64 * pe_w,
        die_height_um: dim as f64 * pe_h,
        tiers: 1,
        tiles_per_axis: (dim as u8).clamp(4, 16),
        track_capacity: 128,
        macros,
        hyperedges,
        atg_quant,
        atg_rns,
    }
}

#[doc = "Row-major 4x4 R4LAL-2W systolic MAC array (16 macros, 9 k >= 3 hyperedges)."]
pub fn systolic_4x4_r4lal() -> HypergraphSpec {
    systolic_r4lal_grid("systolic_4x4_r4lal", 4)
}

#[doc = "Row-major 8x8 R4LAL-2W systolic MAC array (64 macros, 17 k >= 3 hyperedges)."]
pub fn systolic_8x8_r4lal() -> HypergraphSpec {
    systolic_r4lal_grid("systolic_8x8_r4lal", 8)
}

#[doc = "Lift an existing Edition 2028 `spatial_floorplan::FloorplanSpec` into an ETG hypergraph while preserving exact track capacity and fabric types."]
pub fn from_spatial_floorplan_spec(name: &str, spec: &FloorplanSpec) -> HypergraphSpec {
    let macros: Vec<MacroNode> = spec
        .islands
        .iter()
        .map(|isl| MacroNode {
            id: isl.id.clone(),
            width_um: isl.width_um,
            height_um: isl.height_um,
            fixed_tier: isl.fixed_tier,
        })
        .collect();

    let mut by_src: BTreeMap<(String, SpatialLinkType), (BTreeSet<String>, u16)> = BTreeMap::new();
    for net in &spec.nets {
        let entry = by_src
            .entry((net.src.clone(), net.link))
            .or_insert_with(|| {
                let mut set = BTreeSet::new();
                set.insert(net.src.clone());
                (set, net.bus_width)
            });
        entry.0.insert(net.dst.clone());
        entry.1 = entry.1.max(net.bus_width);
    }
    let hyperedges: Vec<Hyperedge> = by_src
        .into_iter()
        .map(|((src, link), (set, bus_width))| Hyperedge {
            id: format!("fanout_{src}_{}", link.as_str()),
            kind: if set.len() >= 3 {
                HyperedgeKind::Fanout
            } else {
                HyperedgeKind::Datapath
            },
            terminals: set.into_iter().collect(),
            bit_width: bus_width,
            link,
        })
        .collect();

    let (atg_quant, atg_rns) = default_atg();
    HypergraphSpec {
        name: name.to_string(),
        die_width_um: spec.die_width_um,
        die_height_um: spec.die_height_um,
        tiers: spec.tiers,
        tiles_per_axis: spec.tiles_per_axis,
        track_capacity: spec.track_capacity,
        macros,
        hyperedges,
        atg_quant,
        atg_rns,
    }
}

#[doc = "Edition 2028 `mesh_3x3` lifted with exact source track capacity."]
pub fn mesh_3x3_hypergraph() -> HypergraphSpec {
    let mut suite = spatial_floorplan::canonical_suite();
    let base = suite.remove("mesh_3x3").unwrap();
    from_spatial_floorplan_spec("mesh_3x3", &base)
}

#[doc = "Edition 2028 2-tier 3D stacked `hybrid_3d_8` lifted with exact source track capacity plus a cross-tier multi-terminal hybrid-bond bus."]
pub fn hybrid_3d_8_hypergraph() -> HypergraphSpec {
    let mut suite = spatial_floorplan::canonical_suite();
    let base = suite.remove("hybrid_3d_8").unwrap();
    let mut spec = from_spatial_floorplan_spec("hybrid_3d_8", &base);
    spec.hyperedges.push(Hyperedge {
        id: "tier_bcast_bus".into(),
        terminals: vec![
            "island_0".into(),
            "island_2".into(),
            "island_4".into(),
            "island_7".into(),
        ],
        bit_width: 32,
        kind: HyperedgeKind::SharedWeight,
        link: SpatialLinkType::HybridBond,
    });
    spec
}

#[doc = "Canonical static ETG/ATG benchmark suite covering committed 2LAL chains, R4LAL systolic arrays, and Edition 2028 2D/3D spatial designs."]
pub fn static_etg_benchmark_suite() -> Result<Vec<HypergraphSpec>> {
    Ok(vec![
        bcast_mux4_macro_graph()?,
        adder4_macro_graph()?,
        butterfly4_macro_graph()?,
        systolic_4x4_r4lal(),
        systolic_8x8_r4lal(),
        mesh_3x3_hypergraph(),
        hybrid_3d_8_hypergraph(),
    ])
}
