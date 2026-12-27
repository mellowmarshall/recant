use super::{Graph, Plan};
use recant_mir::spatial::{
    ChannelId, ChannelOp, ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec,
    SpatialProgram, wf,
};
use recant_mir::target::TargetArch;
use recant_syntax::spatial::{self, Architecture, Link, Operation, ScalarType};

/// Lower the checked declarations to a one-pass tensor transport trace.
/// Calls and uncalls of each route remain in the executable R-MIR module.
pub(super) fn lower(source: &str, graph: &Graph, plan: &Plan) -> Result<SpatialProgram, String> {
    let ast = spatial::parse(source).map_err(|ds| format!("Law L13: {:?}", ds.first()))?;
    if ast.regions.len() != plan.islands.len() || ast.channels.len() != plan.links.len() {
        return Err("incomplete placement".into());
    }
    let mut program = SpatialProgram::default();
    for (i, r) in ast.regions.into_iter().enumerate() {
        if r.name != format!("Island{i}") || r.arch != Architecture::S2Lal {
            return Err("unexpected region".into());
        }
        let id = RegionId(i as u32);
        program.topology.regions.push(RegionSpec {
            id,
            name: r.name,
            arch: TargetArch::Adiabatic2Lal,
            clock_period_ps: 100,
            local_words: 0,
        });
        program.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: vec![],
        });
    }
    for (i, (ch, (index, link))) in ast.channels.into_iter().zip(&plan.links).enumerate() {
        let edge = &graph.edges[*index];
        let medium = match ch.link {
            Link::Wire => LinkKind::SyncWire,
            Link::HybridBond => LinkKind::HybridBond,
            Link::Serdes => LinkKind::SerDes,
            Link::Wdm => LinkKind::OpticalWdm,
        };
        if ch.src != program.topology.regions[link.src].name
            || ch.dst != program.topology.regions[link.dst].name
            || ch.name != edge.name
            || ch.capacity as usize != link.capacity
            || medium != link.medium
            || ch.element != ScalarType::U32
            || ch.sites.len() != 2
            || !ch.sites.iter().any(|s| s.operation == Operation::Send)
            || !ch.sites.iter().any(|s| s.operation == Operation::Recv)
        {
            return Err(format!("channel mismatch for {}", edge.name));
        }
        let channel = ChannelId(i as u32);
        program.topology.channels.push(ChannelSpec {
            id: channel,
            name: ch.name,
            word_bits: 32,
            capacity: ch.capacity as usize,
            src: RegionId(link.src as u32),
            dst: RegionId(link.dst as u32),
            link: medium,
        });
        for owner in [link.src, link.dst] {
            let r = &mut program.topology.regions[owner];
            for _ in 0..edge.words {
                let reg = r.local_words;
                r.local_words += 1;
                program.regions[owner].ops.push(if owner == link.src {
                    ChannelOp::Send { channel, reg }
                } else {
                    ChannelOp::Recv { channel, reg }
                });
            }
        }
    }
    let inverse = program.invert().map_err(|e| e.to_string())?;
    wf::check(&inverse).map_err(|e| e.to_string())?;
    Ok(program)
}
