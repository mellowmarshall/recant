#![doc = "Committed 2LAL `.chain` netlist lifting with strict `Chain::check` import verification."]

use std::collections::{BTreeMap, BTreeSet};

use recant_spice::lal2_chain::{Chain, Kind, Op, polarity};
use recant_spice::lal2_chain_text;

use crate::rules::Rules;
use crate::spatial_links::SpatialLinkType;

use super::atg::{QuantizationSpec, RnsModuli};
use super::{EtgError, Hyperedge, HyperedgeKind, HypergraphSpec, MacroNode, Result};

#[doc = "Committed 4-bit reversible ripple-carry adder `.chain` source."]
pub const ADDER4_CHAIN: &str = include_str!("../../../recant-netlist/kernels/adder4.chain");
#[doc = "Committed 4-bit radix-2 Q3 FFT butterfly `.chain` source."]
pub const BUTTERFLY4_CHAIN: &str = include_str!("../../../recant-netlist/kernels/butterfly4.chain");
#[doc = "Committed 4-bit broadcast-select reversible mux `.chain` source."]
pub const BCAST_MUX4_CHAIN: &str = include_str!("../../../recant-netlist/kernels/bcast_mux4.chain");

fn stage_footprint_um(op: Op, r: &Rules) -> (f64, f64) {
    let cpps = match op {
        Op::Buf => 12_i64,
        Op::And => 24_i64,
        Op::Xor | Op::Mux => 48_i64,
        Op::Select(arms) => (16 * arms.max(1)) as i64,
    };
    let w_um = r.dbu.nm(cpps * r.cpp) * 1e-3;
    let h_um = r.dbu.nm(4 * r.row_height) * 1e-3;
    (w_um, h_um)
}

#[doc = "Lift a validated 2LAL `.chain` netlist into a physical spatial hypergraph on the ASAP7 grid, enforcing `Chain::check` and rejecting unknown inputs fail-closed."]
pub fn from_lal2_chain(name: &str, chain_text: &str, simd_copies: usize) -> Result<HypergraphSpec> {
    if name.trim().is_empty() || simd_copies == 0 {
        return Err(EtgError::Invalid("chain_spec_args"));
    }
    let bit_width =
        u16::try_from(simd_copies).map_err(|_| EtgError::Invalid("simd_copies_overflow"))?;
    let chain: Chain =
        lal2_chain_text::parse(chain_text).map_err(|_| EtgError::Invalid("chain_parse"))?;
    chain
        .check()
        .map_err(|_| EtgError::Invalid("chain_check_failed"))?;
    let r = Rules::asap7();
    let scale = simd_copies as f64;
    let mut macros = Vec::new();
    let mut name_to_macro: BTreeMap<String, String> = BTreeMap::new();
    for sig in &chain.signals {
        match &sig.kind {
            Kind::Stage { op, .. } => {
                let (w, h) = stage_footprint_um(*op, &r);
                let id = format!("st_{}", sig.name);
                name_to_macro.insert(sig.name.clone(), id.clone());
                macros.push(MacroNode {
                    id,
                    width_um: (w * scale.sqrt()).ceil().max(4.0),
                    height_um: (h * scale.sqrt()).ceil().max(4.0),
                    fixed_tier: None,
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
            macros.push(MacroNode {
                id: format!("io_{}", sig.name),
                width_um: 4.0,
                height_um: 4.0,
                fixed_tier: None,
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
            bit_width,
            kind,
            link: SpatialLinkType::SyncWire,
        });
    }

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
        atg_quant: QuantizationSpec {
            total_bits: 16,
            dropped_lsb_bits: 2.0,
        },
        atg_rns: RnsModuli {
            full_moduli: vec![7, 11, 13, 17],
            retained_moduli: vec![7, 11, 13],
        },
    })
}

#[doc = "Real 4-bit reversible ripple-carry adder macro graph from `kernels/adder4.chain`."]
pub fn adder4_macro_graph() -> Result<HypergraphSpec> {
    from_lal2_chain("adder4_chain", ADDER4_CHAIN, 16)
}

#[doc = "Real 4-bit radix-2 Q3 FFT butterfly macro graph from `kernels/butterfly4.chain`."]
pub fn butterfly4_macro_graph() -> Result<HypergraphSpec> {
    from_lal2_chain("butterfly4_chain", BUTTERFLY4_CHAIN, 16)
}

#[doc = "Real 4-bit broadcast-select reversible mux from `kernels/bcast_mux4.chain`."]
pub fn bcast_mux4_macro_graph() -> Result<HypergraphSpec> {
    from_lal2_chain("bcast_mux4_chain", BCAST_MUX4_CHAIN, 16)
}
