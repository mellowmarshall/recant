use std::collections::{BTreeMap, BTreeSet};

use recant_emu::spatial_cluster::{ClusterLinkKind, ProfileArch, SpatialClusterSpec};
use recant_mir::spatial::{
    ChannelId, ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec, SpatialProgram,
    SpatialTopology as MirTopology, cost,
};
use recant_mir::target::TargetArch;

use crate::panel::invalid;
use crate::spatial_topo_svg::{
    SpatialArch, SpatialChannelEdge, SpatialLink, SpatialRegionNode, SpatialTopology,
};
use crate::{ProvenanceTag, VizError};

fn arch(target: TargetArch) -> SpatialArch {
    match target {
        TargetArch::PisaT => SpatialArch::Pisa,
        TargetArch::Adiabatic2Lal => SpatialArch::Lal2,
        TargetArch::OpticalMzi => SpatialArch::Optical,
        TargetArch::NativeHost => SpatialArch::Native,
    }
}

pub(super) fn mir(
    program: &SpatialProgram,
    horizons: &BTreeSet<ChannelId>,
) -> Result<SpatialTopology, VizError> {
    let costs = cost::report(program).map_err(|e| invalid("spatial.cost", e))?;
    let links: BTreeMap<_, _> = costs.links.iter().map(|row| (row.id, row)).collect();
    let regions = program
        .topology
        .regions
        .iter()
        .map(|r| SpatialRegionNode {
            id: r.id.0.to_string(),
            name: r.name.clone(),
            arch: arch(r.arch),
            clock_ps: r.clock_period_ps,
            local_words: r.local_words as u64,
        })
        .collect();
    let mut channels = Vec::new();
    for ch in &program.topology.channels {
        let cost = links[&ch.id];
        channels.push(SpatialChannelEdge {
            id: ch.id.0.to_string(),
            name: ch.name.clone(),
            src: ch.src.0.to_string(),
            dst: ch.dst.0.to_string(),
            elem_type: format!("u{}", ch.word_bits),
            capacity: u32::try_from(ch.capacity)
                .map_err(|_| invalid("channel.capacity", "exceeds u32"))?,
            link: match ch.link {
                LinkKind::SyncWire => SpatialLink::SyncWire,
                LinkKind::HybridBond => SpatialLink::HybridBond,
                LinkKind::SerDes => SpatialLink::SerDes,
                LinkKind::OpticalWdm => SpatialLink::OpticalWdm,
            },
            eoe_conversions: u32::from(cost.conversions_per_word),
            pj_per_word: cost.pj_per_word,
            has_commit_horizon: horizons.contains(&ch.id),
        });
    }
    Ok(SpatialTopology {
        title: "Spatial MIR · region and channel topology".into(),
        note: "Bounded SPSC streams · [I] UNCALIBRATED MIR link energy per word.".into(),
        provenance: ProvenanceTag::UncalibratedAnalytical,
        regions,
        channels,
    })
}

/// Only the optical boundary distinguishes endpoints in the MIR link model.
/// Empty traces price each physical link independent of dynamic cluster traffic.
pub(super) fn cluster(
    spec: &SpatialClusterSpec,
    horizons: &BTreeSet<ChannelId>,
) -> Result<SpatialTopology, VizError> {
    let mut model = SpatialProgram {
        topology: MirTopology::default(),
        regions: Vec::new(),
    };
    for island in &spec.islands {
        let id = RegionId(island.id.0);
        model.topology.regions.push(RegionSpec {
            id,
            name: island.name.clone(),
            arch: match island.arch {
                ProfileArch::Pisa | ProfileArch::Rtwo => TargetArch::PisaT,
                ProfileArch::TwoLal | ProfileArch::S2Lal => TargetArch::Adiabatic2Lal,
                ProfileArch::Optical => TargetArch::OpticalMzi,
            },
            clock_period_ps: island.clock_period_ps,
            local_words: island.initial_regs.len() + island.initial_mem.len(),
        });
        model.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: Vec::new(),
        });
    }
    for ch in &spec.channels {
        model.topology.channels.push(ChannelSpec {
            id: ChannelId(ch.id.0),
            name: ch.name.clone(),
            src: RegionId(ch.src.0),
            dst: RegionId(ch.dst.0),
            word_bits: u16::from(ch.word_bits),
            capacity: ch.capacity,
            link: match ch.link {
                ClusterLinkKind::SyncWire => LinkKind::SyncWire,
                ClusterLinkKind::HybridBond => LinkKind::HybridBond,
                ClusterLinkKind::SerDes => LinkKind::SerDes,
                ClusterLinkKind::OpticalWdm => LinkKind::OpticalWdm,
            },
        });
    }
    let mut topo = mir(&model, horizons)?;
    topo.title = "PISA-T cluster · island and channel topology".into();
    for (node, island) in topo.regions.iter_mut().zip(&spec.islands) {
        node.arch = match island.arch {
            ProfileArch::S2Lal => SpatialArch::S2Lal,
            ProfileArch::Rtwo => SpatialArch::Rtwo,
            _ => node.arch,
        };
    }
    Ok(topo)
}
