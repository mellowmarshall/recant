#![doc = "Honest row-major R4LAL-2W systolic MAC arrays, multi-copy resonant islands, and 2-tier 3D Edition 2028 hypergraph builders."]

use std::collections::{BTreeMap, BTreeSet};

use recant_spice::r4lal_v2::{AluCell, ProcessNode};
use recant_spice::schedule_signoff::benchmarks as signoff_benches;

use crate::spatial_floorplan::{self, FloorplanSpec};
use crate::spatial_links::SpatialLinkType;

use super::atg::{QuantizationSpec, RnsModuli};
use super::chain_graphs::{adder4_macro_graph, bcast_mux4_macro_graph, butterfly4_macro_graph};
use super::{
    Hyperedge, HyperedgeKind, HypergraphSpec, HypergraphWeights, MacroNode, Result,
    SiliconBenchmarks,
};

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

fn systolic_r4lal_grid(name: &str, dim: usize, iterations: usize) -> HypergraphSpec {
    let si = SiliconBenchmarks::default();
    let copies_per_pe = 128.0;
    let (q2_e, q2_o) = AluCell::Q2Fredkin.nominal_phase_cap_ff(ProcessNode::Gf180mcu);
    let (xor_e, xor_o) = AluCell::Xor2Cnot.nominal_phase_cap_ff(ProcessNode::Gf180mcu);
    let (maj_e, maj_o) = AluCell::CuccaroMaj.nominal_phase_cap_ff(ProcessNode::Gf180mcu);

    let pe_w = 100.0;
    let pe_h = 105.16;
    let freq_hz = 2.0e6;
    let pe_power_mw = si.win_s11_mac_row_fj * 1e-15 * freq_hz * 1e3 * copies_per_pe / 3.0;
    let mut macros = Vec::with_capacity(dim * dim);
    for idx in 0..(dim * dim) {
        let r_idx = idx / dim;
        let c_idx = idx % dim;
        let island_group = if dim >= 8 {
            (r_idx / 4) * 2 + (c_idx / 4)
        } else {
            0
        };
        let (ce, co) = match (r_idx + c_idx) % 3 {
            0 => (maj_e, maj_o),
            1 => (q2_e, q2_o),
            _ => (xor_e, xor_o),
        };
        let s = copies_per_pe / 16.0;
        macros.push(MacroNode {
            id: format!("pe_{r_idx}_{c_idx}"),
            width_um: pe_w,
            height_um: pe_h,
            power_mw: pe_power_mw,
            fixed_tier: None,
            island_group,
            phase_lock_group: island_group,
            intrinsic_phase_cap_ff: [ce * s, co * s, ce * s, co * s],
            fixed_phase_rotation: None,
        });
    }

    let mut hyperedges = Vec::new();
    for r_idx in 0..dim {
        hyperedges.push(Hyperedge {
            id: format!("act_row_{r_idx}"),
            terminals: (0..dim).map(|c| format!("pe_{r_idx}_{c}")).collect(),
            bit_width: 16,
            weight: 1.5,
            kind: HyperedgeKind::Fanout,
            link: SpatialLinkType::SyncWire,
        });
    }
    for c_idx in 0..dim {
        hyperedges.push(Hyperedge {
            id: format!("wgt_col_{c_idx}"),
            terminals: (0..dim).map(|r| format!("pe_{r}_{c_idx}")).collect(),
            bit_width: 16,
            weight: 1.5,
            kind: HyperedgeKind::SharedWeight,
            link: SpatialLinkType::SyncWire,
        });
    }
    hyperedges.push(Hyperedge {
        id: "clk_phase_spine".into(),
        terminals: (0..dim).map(|d| format!("pe_{d}_{d}")).collect(),
        bit_width: 8,
        weight: 2.0,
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
        weights: HypergraphWeights::default(),
        iterations,
        seed: 2028,
        clock_freq_hz: freq_hz,
        vdd_v: 1.9,
        tank_q: 250.0,
        c_ballast_per_phase_ff: 120_000.0,
        r_switch_ohm: 120.0,
        wire_cap_ff_per_um: si.win_s11_abutment_cap_ff / pe_w,
        wire_r_ohm_per_um: 0.95,
        max_trim_area_um2_per_island: 18_000.0,
        mim_cap_density_ff_per_um2: 1.8,
        max_trim_power_uw_per_island: 2_500.0,
        atg_quant,
        atg_rns,
        silicon: si,
    }
}

#[doc = "Honest row-major 4x4 R4LAL-2W systolic MAC array using measured GF180/WIN-S11 silicon parameters."]
pub fn systolic_4x4_r4lal() -> HypergraphSpec {
    systolic_r4lal_grid("systolic_4x4_r4lal", 4, 2_048)
}

#[doc = "Honest row-major 8x8 R4LAL-2W systolic MAC array (64 macros, 4 synchronous clock islands)."]
pub fn systolic_8x8_r4lal() -> HypergraphSpec {
    systolic_r4lal_grid("systolic_8x8_r4lal", 8, 2_048)
}

#[doc = "Decoupled multi-copy R4LAL-2W + schedule_signoff 8-island cluster (includes phase_balanced alongside unbalanced and worst_skew)."]
pub fn r4lal_multi_copy_islands() -> HypergraphSpec {
    let adder = signoff_benches::ripple_carry_adder_2lal();
    let fft = signoff_benches::fft8_q15_butterfly_2lal();
    let hybrid = signoff_benches::multi_island_hybrid_bond();
    let (q2_e, q2_o) = AluCell::Q2Fredkin.nominal_phase_cap_ff(ProcessNode::Asap7);
    let (xor_e, xor_o) = AluCell::Xor2Cnot.nominal_phase_cap_ff(ProcessNode::Asap7);

    let to_arr = |v: &[f64], s: f64| [v[0] * s, v[1] * s, v[2] * s, v[3] * s];
    let raw_caps = [
        to_arr(&adder.candidates[0].c_phase_f, 1e15),
        to_arr(&adder.candidates[1].c_phase_f, 1e15),
        to_arr(&fft.candidates[0].c_phase_f, 1e15),
        to_arr(&fft.candidates[1].c_phase_f, 1e15),
        to_arr(&fft.candidates[2].c_phase_f, 1e15),
        to_arr(&hybrid.candidates[0].c_phase_f, 1e15),
        [q2_e * 256.0, q2_o * 256.0, q2_e * 256.0, q2_o * 256.0],
        [xor_e * 320.0, xor_o * 320.0, xor_e * 320.0, xor_o * 320.0],
    ];
    let names = [
        "adder_unbal",
        "adder_bal",
        "fft_unbal",
        "fft_bal",
        "fft_skew",
        "hybrid_pri",
        "r4lal_q2_256",
        "r4lal_xor_320",
    ];
    let powers = [140.0, 120.0, 180.0, 165.0, 175.0, 160.0, 95.0, 88.0];
    let macros: Vec<MacroNode> = (0..8)
        .map(|i| MacroNode {
            id: names[i].into(),
            width_um: 120.0,
            height_um: 120.0,
            power_mw: powers[i],
            fixed_tier: None,
            island_group: i / 4,
            phase_lock_group: i,
            intrinsic_phase_cap_ff: raw_caps[i],
            fixed_phase_rotation: None,
        })
        .collect();

    let he = |id: &str, terms: &[&str], bits: u16, w: f64, kind: HyperedgeKind| Hyperedge {
        id: id.into(),
        terminals: terms.iter().map(|s| (*s).into()).collect(),
        bit_width: bits,
        weight: w,
        kind,
        link: SpatialLinkType::SyncWire,
    };
    let hyperedges = vec![
        he(
            "shared_twiddle_bcast",
            &["fft_unbal", "fft_bal", "fft_skew", "hybrid_pri"],
            32,
            2.0,
            HyperedgeKind::SharedWeight,
        ),
        he(
            "adder_fanout_tree",
            &["adder_unbal", "adder_bal", "r4lal_q2_256", "r4lal_xor_320"],
            32,
            1.5,
            HyperedgeKind::Fanout,
        ),
        he(
            "cross_bank_clk_sync",
            &["adder_unbal", "fft_unbal", "r4lal_q2_256", "r4lal_xor_320"],
            16,
            2.0,
            HyperedgeKind::ClockPhase,
        ),
        he(
            "hybrid_datapath_join",
            &["adder_bal", "fft_skew", "hybrid_pri"],
            64,
            1.5,
            HyperedgeKind::Fanout,
        ),
    ];

    let (atg_quant, atg_rns) = default_atg();
    HypergraphSpec {
        name: "r4lal_multi_copy_islands".into(),
        die_width_um: 480.0,
        die_height_um: 240.0,
        tiers: 1,
        tiles_per_axis: 8,
        track_capacity: 256,
        macros,
        hyperedges,
        weights: HypergraphWeights::default(),
        iterations: 2_048,
        seed: 2028,
        clock_freq_hz: 25.0e6,
        vdd_v: 0.70,
        tank_q: 45.0,
        c_ballast_per_phase_ff: 32_000.0,
        r_switch_ohm: 120.0,
        wire_cap_ff_per_um: 0.22,
        wire_r_ohm_per_um: 3.6,
        max_trim_area_um2_per_island: 16_000.0,
        mim_cap_density_ff_per_um2: 2.0,
        max_trim_power_uw_per_island: 1_500.0,
        atg_quant,
        atg_rns,
        silicon: SiliconBenchmarks::default(),
    }
}

#[doc = "Lift an existing Edition 2028 `spatial_floorplan::FloorplanSpec` into an ETG hypergraph by coalescing multi-fanout nets."]
pub fn from_spatial_floorplan_spec(name: &str, spec: &FloorplanSpec) -> HypergraphSpec {
    let (q2_e, q2_o) = AluCell::Q2Fredkin.nominal_phase_cap_ff(ProcessNode::Asap7);
    let macros: Vec<MacroNode> = spec
        .islands
        .iter()
        .enumerate()
        .map(|(i, isl)| {
            let scale = (isl.power_mw / 10.0).max(1.0) * 8.0;
            MacroNode {
                id: isl.id.clone(),
                width_um: isl.width_um,
                height_um: isl.height_um,
                power_mw: isl.power_mw,
                fixed_tier: isl.fixed_tier,
                island_group: 0,
                phase_lock_group: i,
                intrinsic_phase_cap_ff: [q2_e * scale, q2_o * scale, q2_e * scale, q2_o * scale],
                fixed_phase_rotation: None,
            }
        })
        .collect();

    let mut by_src: BTreeMap<(String, SpatialLinkType), (BTreeSet<String>, u16, f64)> =
        BTreeMap::new();
    for net in &spec.nets {
        let entry = by_src
            .entry((net.src.clone(), net.link))
            .or_insert_with(|| {
                let mut set = BTreeSet::new();
                set.insert(net.src.clone());
                (set, net.bus_width, net.weight)
            });
        entry.0.insert(net.dst.clone());
        entry.1 = entry.1.max(net.bus_width);
        entry.2 = entry.2.max(net.weight);
    }
    let mut hyperedges: Vec<Hyperedge> = by_src
        .into_iter()
        .map(|((src, link), (set, bus_width, weight))| Hyperedge {
            id: format!("fanout_{src}_{}", link.as_str()),
            kind: if set.len() >= 3 {
                HyperedgeKind::Fanout
            } else {
                HyperedgeKind::Datapath
            },
            terminals: set.into_iter().collect(),
            bit_width: bus_width,
            weight,
            link,
        })
        .collect();
    if macros.len() >= 3 {
        hyperedges.push(Hyperedge {
            id: "global_4phase_clock".into(),
            terminals: macros.iter().map(|m| m.id.clone()).collect(),
            bit_width: 4,
            weight: 1.0,
            kind: HyperedgeKind::ClockPhase,
            link: SpatialLinkType::SyncWire,
        });
    }

    let (atg_quant, atg_rns) = default_atg();
    HypergraphSpec {
        name: name.to_string(),
        die_width_um: spec.die_width_um,
        die_height_um: spec.die_height_um,
        tiers: spec.tiers,
        tiles_per_axis: spec.tiles_per_axis,
        track_capacity: spec.track_capacity.max(256),
        macros,
        hyperedges,
        weights: HypergraphWeights::default(),
        iterations: spec.iterations.min(2_048),
        seed: spec.seed,
        clock_freq_hz: 25.0e6,
        vdd_v: 0.70,
        tank_q: 45.0,
        c_ballast_per_phase_ff: 24_000.0,
        r_switch_ohm: 120.0,
        wire_cap_ff_per_um: 0.22,
        wire_r_ohm_per_um: 3.6,
        max_trim_area_um2_per_island: 8_000.0,
        mim_cap_density_ff_per_um2: 2.0,
        max_trim_power_uw_per_island: 800.0,
        atg_quant,
        atg_rns,
        silicon: SiliconBenchmarks::default(),
    }
}

#[doc = "Real 2-tier 3D stacked benchmark lifted from Edition 2028 `hybrid_3d_8` with multi-terminal cross-tier hyperedges."]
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
        weight: 2.0,
        kind: HyperedgeKind::SharedWeight,
        link: SpatialLinkType::HybridBond,
    });
    spec
}

#[doc = "Canonical Track 2 benchmark suite covering committed 2LAL chains, row-major R4LAL systolic arrays, multi-copy islands, and 2-tier 3D stacks."]
pub fn track2_benchmark_suite() -> Result<Vec<HypergraphSpec>> {
    Ok(vec![
        bcast_mux4_macro_graph()?,
        adder4_macro_graph()?,
        butterfly4_macro_graph()?,
        systolic_4x4_r4lal(),
        systolic_8x8_r4lal(),
        r4lal_multi_copy_islands(),
        hybrid_3d_8_hypergraph(),
    ])
}
