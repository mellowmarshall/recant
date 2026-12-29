#![doc = "Committed 2LAL `.chain` netlist lifting with strict `Chain::check` import and rotation verification."]

use std::collections::{BTreeMap, BTreeSet};

use recant_spice::lal2_chain::{Chain, Kind, Op, polarity};
use recant_spice::lal2_chain_text;

use crate::drc_budget::ParasiticModel;
use crate::rules::Rules;
use crate::spatial_links::SpatialLinkType;

use super::atg::{QuantizationSpec, RnsModuli};
use super::{
    EtgError, Hyperedge, HyperedgeKind, HypergraphSpec, HypergraphWeights, MacroNode, Result,
    SiliconBenchmarks,
};

#[doc = "Committed 4-bit reversible ripple-carry adder `.chain` source."]
pub const ADDER4_CHAIN: &str = include_str!("../../../recant-netlist/kernels/adder4.chain");
#[doc = "Committed 4-bit radix-2 Q3 FFT butterfly `.chain` source."]
pub const BUTTERFLY4_CHAIN: &str = include_str!("../../../recant-netlist/kernels/butterfly4.chain");
#[doc = "Committed 4-bit broadcast-select reversible mux `.chain` source."]
pub const BCAST_MUX4_CHAIN: &str = include_str!("../../../recant-netlist/kernels/bcast_mux4.chain");

fn stage_geometry_and_caps(
    op: Op,
    level: isize,
    r: &Rules,
    pm: &ParasiticModel,
) -> (f64, f64, [f64; 4], f64) {
    let (cpps, fets) = match op {
        Op::Buf => (12_i64, 24.0_f64),
        Op::And => (24_i64, 46.0_f64),
        Op::Xor | Op::Mux => (48_i64, 96.0_f64),
        Op::Select(arms) => ((16 * arms.max(1)) as i64, (24 * arms.max(1)) as f64),
    };
    let w_um = r.dbu.nm(cpps * r.cpp) * 1e-3;
    let h_um = r.dbu.nm(4 * r.row_height) * 1e-3;
    let k = level.rem_euclid(4) as usize;
    let total_c = fets * pm.gate_cap_per_fin_ff;
    let mut phase_cap = [0.0; 4];
    phase_cap[k] += 0.42 * total_c;
    phase_cap[(k + 2) % 4] += 0.42 * total_c;
    phase_cap[(k + 3) % 4] += 0.08 * total_c;
    phase_cap[(k + 1) % 4] += 0.08 * total_c;
    (w_um, h_um, phase_cap, fets * 0.0025)
}

fn assign_connected_lock_groups(macros: &mut [MacroNode], hyperedges: &[Hyperedge]) {
    let n = macros.len();
    let id_to_idx: BTreeMap<&str, usize> = macros
        .iter()
        .enumerate()
        .map(|(i, m)| (m.id.as_str(), i))
        .collect();
    let mut adj = vec![Vec::new(); n];
    for he in hyperedges {
        let idxs: Vec<usize> = he
            .terminals
            .iter()
            .filter_map(|t| id_to_idx.get(t.as_str()).copied())
            .collect();
        for &u in &idxs {
            for &v in &idxs {
                if u != v {
                    adj[u].push(v);
                }
            }
        }
    }
    let mut comp = vec![usize::MAX; n];
    let mut next_comp = 0_usize;
    for start in 0..n {
        if comp[start] != usize::MAX {
            continue;
        }
        let mut stack = vec![start];
        comp[start] = next_comp;
        while let Some(u) = stack.pop() {
            for &v in &adj[u] {
                if comp[v] == usize::MAX {
                    comp[v] = next_comp;
                    stack.push(v);
                }
            }
        }
        next_comp += 1;
    }
    for (i, m) in macros.iter_mut().enumerate() {
        m.phase_lock_group = comp[i];
    }
}

#[doc = "Lift a validated 2LAL `.chain` netlist into a physical spatial hypergraph on the ASAP7 grid, enforcing `Chain::check` and connected-component phase locking."]
pub fn from_lal2_chain(
    name: &str,
    chain_text: &str,
    simd_copies: usize,
    iterations: usize,
) -> Result<HypergraphSpec> {
    let chain: Chain =
        lal2_chain_text::parse(chain_text).map_err(|_| EtgError::Invalid("chain_parse"))?;
    chain
        .check()
        .map_err(|_| EtgError::Invalid("chain_check_failed"))?;
    let r = Rules::asap7();
    let pm = ParasiticModel::from_rules(&r);
    let scale = simd_copies.max(1) as f64;
    let mut macros = Vec::new();
    let mut name_to_macro: BTreeMap<String, String> = BTreeMap::new();
    for sig in &chain.signals {
        match &sig.kind {
            Kind::Stage { op, .. } => {
                let (w, h, base_c, pwr) = stage_geometry_and_caps(*op, sig.level, &r, &pm);
                let caps = [
                    base_c[0] * scale,
                    base_c[1] * scale,
                    base_c[2] * scale,
                    base_c[3] * scale,
                ];
                let id = format!("st_{}", sig.name);
                name_to_macro.insert(sig.name.clone(), id.clone());
                macros.push(MacroNode {
                    id,
                    width_um: (w * scale.sqrt()).ceil().max(4.0),
                    height_um: (h * scale.sqrt()).ceil().max(4.0),
                    power_mw: pwr * scale,
                    fixed_tier: None,
                    island_group: 0,
                    phase_lock_group: 0,
                    intrinsic_phase_cap_ff: caps,
                    fixed_phase_rotation: None,
                });
            }
            Kind::Driven => {
                name_to_macro.insert(sig.name.clone(), format!("io_{}", sig.name));
            }
            Kind::Link { .. } => {}
        }
    }

    let mut net_members: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut driven_used: BTreeSet<String> = BTreeSet::new();
    for sig in &chain.signals {
        let Kind::Stage { fwd, rev, .. } = &sig.kind else {
            continue;
        };
        let dst = name_to_macro[&sig.name].clone();
        for raw_in in fwd.iter().chain(rev.iter()) {
            let src_sig = polarity(raw_in).0.to_string();
            let src_macro = name_to_macro
                .get(&src_sig)
                .ok_or(EtgError::Invalid("unknown_chain_input"))?;
            if src_macro.starts_with("io_") {
                driven_used.insert(src_sig.clone());
            }
            let entry = net_members.entry(src_sig).or_default();
            entry.insert(src_macro.clone());
            entry.insert(dst.clone());
        }
    }

    for sig in &chain.signals {
        if matches!(sig.kind, Kind::Driven) && driven_used.contains(&sig.name) {
            let k = sig.level.rem_euclid(4) as usize;
            let mut caps = [0.5 * scale; 4];
            caps[k] += 2.0 * scale;
            macros.push(MacroNode {
                id: format!("io_{}", sig.name),
                width_um: 4.0,
                height_um: 4.0,
                power_mw: 0.05 * scale,
                fixed_tier: None,
                island_group: 0,
                phase_lock_group: 0,
                intrinsic_phase_cap_ff: caps,
                fixed_phase_rotation: None,
            });
        }
    }

    let mut hyperedges = Vec::new();
    for (sig_name, set) in net_members {
        if set.len() < 2 {
            continue;
        }
        let kind = if set.len() >= 4 {
            HyperedgeKind::BroadcastSelect
        } else if set.len() == 3 {
            HyperedgeKind::Fanout
        } else {
            HyperedgeKind::Datapath
        };
        hyperedges.push(Hyperedge {
            id: format!("net_{sig_name}"),
            terminals: set.into_iter().collect(),
            bit_width: (simd_copies.max(1) as u16).min(64),
            weight: if kind == HyperedgeKind::Datapath {
                1.0
            } else {
                1.5
            },
            kind,
            link: SpatialLinkType::SyncWire,
        });
    }
    assign_connected_lock_groups(&mut macros, &hyperedges);

    let total_area: f64 = macros.iter().map(|m| m.width_um * m.height_um).sum();
    let max_w = macros.iter().map(|m| m.width_um).fold(0.0_f64, f64::max);
    let max_h = macros.iter().map(|m| m.height_um).fold(0.0_f64, f64::max);
    let side = (total_area * 1.8)
        .sqrt()
        .ceil()
        .max(max_w * 3.0)
        .max(max_h * 3.0);

    Ok(HypergraphSpec {
        name: name.to_string(),
        die_width_um: side,
        die_height_um: side,
        tiers: 1,
        tiles_per_axis: 8,
        track_capacity: 512,
        macros,
        hyperedges,
        weights: HypergraphWeights::default(),
        iterations,
        seed: 2028,
        clock_freq_hz: 25.0e6,
        vdd_v: 0.70,
        tank_q: 45.0,
        c_ballast_per_phase_ff: 12_000.0,
        r_switch_ohm: 120.0,
        wire_cap_ff_per_um: r.m4_c_per_um_af * 1e-3,
        wire_r_ohm_per_um: r.r_m4_per_um,
        max_trim_area_um2_per_island: 4_000.0,
        mim_cap_density_ff_per_um2: 2.0,
        max_trim_power_uw_per_island: 500.0,
        atg_quant: QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 2.0,
        },
        atg_rns: RnsModuli {
            full_moduli: vec![7, 11, 13, 17],
            retained_moduli: vec![7, 11, 13],
        },
        silicon: SiliconBenchmarks::default(),
    })
}

#[doc = "Apply solved macro phase rotations to the parsed `.chain` and verify strict 2LAL `Chain::check` legality."]
pub fn verify_chain_rotations(
    chain_text: &str,
    macro_rotations: &BTreeMap<String, u8>,
) -> Result<()> {
    let mut chain =
        lal2_chain_text::parse(chain_text).map_err(|_| EtgError::Invalid("chain_parse"))?;
    for sig in &mut chain.signals {
        let key = match sig.kind {
            Kind::Stage { .. } => format!("st_{}", sig.name),
            Kind::Driven => format!("io_{}", sig.name),
            Kind::Link { .. } => continue,
        };
        if let Some(&rot) = macro_rotations.get(&key) {
            if rot >= 4 {
                return Err(EtgError::Invalid("phase_rotation_out_of_range"));
            }
            sig.level += isize::from(rot);
        }
    }
    chain
        .check()
        .map_err(|_| EtgError::Invalid("chain_rotation_breaks_2lal_timing"))
}

#[doc = "Real 4-bit reversible ripple-carry adder macro graph from `kernels/adder4.chain`."]
pub fn adder4_macro_graph() -> Result<HypergraphSpec> {
    from_lal2_chain("adder4_chain", ADDER4_CHAIN, 16, 2_048)
}

#[doc = "Real 4-bit radix-2 Q3 FFT butterfly macro graph from `kernels/butterfly4.chain`."]
pub fn butterfly4_macro_graph() -> Result<HypergraphSpec> {
    from_lal2_chain("butterfly4_chain", BUTTERFLY4_CHAIN, 16, 2_048)
}

#[doc = "Real 4-bit broadcast-select reversible mux from `kernels/bcast_mux4.chain`."]
pub fn bcast_mux4_macro_graph() -> Result<HypergraphSpec> {
    from_lal2_chain("bcast_mux4_chain", BCAST_MUX4_CHAIN, 16, 2_048)
}
