#![doc = "R4LAL-2W systolic MAC arrays, multi-copy resonant islands, and Edition 2028 floorplan hypergraph builders."]

use std::collections::{BTreeMap, BTreeSet};

use recant_spice::r4lal_v2::{AluCell, ProcessNode};
use recant_spice::schedule_signoff::benchmarks as signoff_benches;

use crate::spatial_floorplan::FloorplanSpec;
use crate::spatial_links::SpatialLinkType;

use super::chain_graphs::{adder4_macro_graph, bcast_mux4_macro_graph, butterfly4_macro_graph};
use super::{
    Hyperedge, HyperedgeKind, HypergraphSpec, HypergraphWeights, MacroNode, Result,
    WIN_S11_ABUTMENT_CAP_FF, WIN_S11_MAC_ROW_FJ,
};

fn systolic_r4lal_grid(name: &str, dim: usize, iterations: usize) -> HypergraphSpec {
    let copies_per_pe = 128.0;
    let (q2_e, q2_o) = AluCell::Q2Fredkin.nominal_phase_cap_ff(ProcessNode::Gf180mcu);
    let (xor_e, xor_o) = AluCell::Xor2Cnot.nominal_phase_cap_ff(ProcessNode::Gf180mcu);
    let (maj_e, maj_o) = AluCell::CuccaroMaj.nominal_phase_cap_ff(ProcessNode::Gf180mcu);

    let pe_w = 100.0;
    let pe_h = 105.16;
    let pe_power_mw = WIN_S11_MAC_ROW_FJ * 2.0e6 * 1e-12 * 1e3 * copies_per_pe / 3.0;
    let mut macros = Vec::with_capacity(dim * dim);
    for idx in 0..(dim * dim) {
        let r_idx = idx / dim;
        let c_idx = idx % dim;
        let island_group = if dim >= 8 {
            (r_idx / 4) * 2 + (c_idx / 4)
        } else {
            0
        };
        let (ce, co, skew) = match (r_idx + 2 * c_idx) % 3 {
            0 => (maj_e, maj_o, 1.0 + 0.08 * (r_idx as f64)),
            1 => (q2_e, q2_o, 1.0 + 0.05 * (c_idx as f64)),
            _ => (xor_e, xor_o, 1.0 + 0.06 * ((r_idx ^ c_idx) as f64)),
        };
        let s = copies_per_pe / 16.0;
        let intrinsic = [
            ce * s * skew,
            co * s,
            ce * s * (0.94 + 0.02 * (c_idx % 3) as f64),
            co * s * (0.86 + 0.04 * (r_idx % 2) as f64),
        ];
        macros.push(MacroNode {
            id: format!("pe_{r_idx}_{c_idx}"),
            width_um: pe_w,
            height_um: pe_h,
            power_mw: pe_power_mw * (1.0 + 0.15 * ((r_idx + c_idx) % 3) as f64),
            fixed_tier: None,
            island_group,
            phase_lock_group: idx,
            intrinsic_phase_cap_ff: intrinsic,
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

    let mut scrambled = Vec::with_capacity(dim * dim);
    let stride = if dim == 4 { 5 } else { 11 };
    for k in 0..(dim * dim) {
        scrambled.push(macros[(k * stride) % (dim * dim)].clone());
    }

    HypergraphSpec {
        name: name.to_string(),
        die_width_um: dim as f64 * pe_w,
        die_height_um: dim as f64 * pe_h,
        tiers: 1,
        tiles_per_axis: (dim as u8).clamp(4, 16),
        track_capacity: 64,
        macros: scrambled,
        hyperedges,
        weights: HypergraphWeights::default(),
        iterations,
        seed: 2028,
        clock_freq_hz: 2.0e6,
        vdd_v: 1.9,
        tank_q: 250.0,
        c_ballast_per_phase_ff: 120_000.0,
        r_switch_ohm: 120.0,
        wire_cap_ff_per_um: WIN_S11_ABUTMENT_CAP_FF / pe_w,
        wire_r_ohm_per_um: 0.95,
        max_trim_area_um2_per_island: 18_000.0,
        mim_cap_density_ff_per_um2: 1.8,
        max_trim_power_uw_per_island: 2_500.0,
    }
}

#[doc = "Real-PEX 4x4 R4LAL-2W systolic MAC array (WIN-S11 PE footprint 10,516 um^2, GF180 caps)."]
pub fn systolic_4x4_r4lal() -> HypergraphSpec {
    systolic_r4lal_grid("systolic_4x4_r4lal", 4, 2_048)
}

#[doc = "Real-PEX 8x8 R4LAL-2W systolic MAC array (64 macros, 4 clock islands, WIN-S11/GF180 caps)."]
pub fn systolic_8x8_r4lal() -> HypergraphSpec {
    systolic_r4lal_grid("systolic_8x8_r4lal", 8, 4_096)
}

#[doc = "Multi-copy R4LAL-2W + schedule_signoff heterogeneous 8-island resonant cluster."]
pub fn r4lal_multi_copy_islands() -> HypergraphSpec {
    let adder = signoff_benches::ripple_carry_adder_2lal();
    let fft = signoff_benches::fft8_q15_butterfly_2lal();
    let hybrid = signoff_benches::multi_island_hybrid_bond();
    let (q2_e, q2_o) = AluCell::Q2Fredkin.nominal_phase_cap_ff(ProcessNode::Asap7);
    let (xor_e, xor_o) = AluCell::Xor2Cnot.nominal_phase_cap_ff(ProcessNode::Asap7);

    let to_arr = |v: &[f64], s: f64| [v[0] * s, v[1] * s, v[2] * s, v[3] * s];
    let raw_caps = [
        to_arr(&adder.candidates[0].c_phase_f, 1e15),
        to_arr(&adder.candidates[2].c_phase_f, 1e15),
        to_arr(&fft.candidates[0].c_phase_f, 1e15),
        to_arr(&fft.candidates[2].c_phase_f, 1e15),
        to_arr(&hybrid.candidates[0].c_phase_f, 1e15),
        [q2_e * 256.0, q2_o * 256.0, q2_e * 230.0, q2_o * 220.0],
        [xor_e * 320.0, xor_o * 320.0, xor_e * 290.0, xor_o * 270.0],
        [q2_e * 192.0, q2_o * 256.0, xor_e * 240.0, xor_o * 210.0],
    ];
    let names = [
        "adder_unbal",
        "adder_skew",
        "fft_unbal",
        "fft_skew",
        "hybrid_pri",
        "r4lal_q2_256",
        "r4lal_xor_320",
        "r4lal_mix_192",
    ];
    let powers = [140.0, 125.0, 180.0, 175.0, 160.0, 95.0, 88.0, 110.0];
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
            &["fft_unbal", "fft_skew", "hybrid_pri", "r4lal_q2_256"],
            32,
            2.0,
            HyperedgeKind::SharedWeight,
        ),
        he(
            "adder_fanout_tree",
            &[
                "adder_unbal",
                "adder_skew",
                "r4lal_xor_320",
                "r4lal_mix_192",
            ],
            32,
            1.5,
            HyperedgeKind::Fanout,
        ),
        he(
            "cross_bank_clk_sync",
            &["adder_unbal", "fft_unbal", "r4lal_q2_256", "r4lal_mix_192"],
            16,
            2.0,
            HyperedgeKind::ClockPhase,
        ),
        he(
            "hybrid_datapath_join",
            &["adder_skew", "fft_skew", "hybrid_pri"],
            64,
            1.5,
            HyperedgeKind::Fanout,
        ),
    ];

    HypergraphSpec {
        name: "r4lal_multi_copy_islands".into(),
        die_width_um: 480.0,
        die_height_um: 240.0,
        tiers: 1,
        tiles_per_axis: 8,
        track_capacity: 64,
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
                intrinsic_phase_cap_ff: [
                    q2_e * scale,
                    q2_o * scale,
                    q2_e * scale * 0.92,
                    q2_o * scale * 0.88,
                ],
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

    HypergraphSpec {
        name: name.to_string(),
        die_width_um: spec.die_width_um,
        die_height_um: spec.die_height_um,
        tiers: spec.tiers,
        tiles_per_axis: spec.tiles_per_axis,
        track_capacity: spec.track_capacity,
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
    }
}

#[doc = "Canonical Track 2 benchmark suite covering committed 2LAL chains, R4LAL systolic arrays, and multi-copy islands."]
pub fn track2_benchmark_suite() -> Result<Vec<HypergraphSpec>> {
    Ok(vec![
        bcast_mux4_macro_graph()?,
        adder4_macro_graph()?,
        butterfly4_macro_graph()?,
        systolic_4x4_r4lal(),
        systolic_8x8_r4lal(),
        r4lal_multi_copy_islands(),
    ])
}
