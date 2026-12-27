use recant_mir::spatial::{
    ChannelId, ChannelOp::*, LinkKind, RegionId, RegionProgram, SchedulePolicy, SpatialProgram,
    SpatialState, exec_forward, wf,
};
use recant_mir::target::TargetArch;

/// One zero-state island removed in contraction order. The downstream
/// FIFO keeps its identity, including any downstream commit receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contraction {
    /// Register file removed from both boundary states.
    pub region: RegionId,
    /// FIFO removed from both boundary states.
    pub input: ChannelId,
    /// FIFO which inherits the original producer.
    pub output: ChannelId,
}

fn forwarding(r: &RegionProgram) -> Option<Contraction> {
    let [
        Recv { channel: input, .. },
        Send {
            channel: output, ..
        },
        ..,
    ] = r.ops[..]
    else {
        return None;
    };
    let matched = r.ops.chunks(2).all(|pair| {
        matches!(pair, [Recv {channel: i, reg: a}, Send {channel: o, reg: b}]
            if *i == input && *o == output && a == b)
    });
    (matched && input != output).then_some(Contraction {
        region: r.region,
        input,
        output,
    })
}

fn candidate(
    p: &SpatialProgram,
    state: &SpatialState,
    r: &RegionProgram,
) -> Option<(Contraction, SpatialProgram, SpatialState)> {
    let step = forwarding(r)?;
    let channels = &p.topology.channels;
    let input = channels.iter().find(|c| c.id == step.input)?;
    let output = channels.iter().find(|c| c.id == step.output)?;
    if input.dst != r.region
        || output.src != r.region
        || input.src == output.dst
        || input.word_bits != output.word_bits
        || channels
            .iter()
            .filter(|c| c.src == r.region || c.dst == r.region)
            .count()
            != 2
        || state.registers[&r.region].iter().any(|&v| v != 0)
        || !state.channels[&input.id].is_empty()
        || !state.channels[&output.id].is_empty()
    {
        return None;
    }
    let optical = p.topology.regions.iter().any(|spec| {
        [input.src, output.dst].contains(&spec.id) && spec.arch == TargetArch::OpticalMzi
    });
    let mut next = p.clone();
    next.regions.retain(|body| body.region != r.region);
    next.topology.regions.retain(|spec| spec.id != r.region);
    next.topology.channels.retain(|c| c.id != input.id);
    let direct = next
        .topology
        .channels
        .iter_mut()
        .find(|c| c.id == output.id)?;
    direct.src = input.src;
    direct.link = if optical {
        LinkKind::OpticalWdm
    } else {
        LinkKind::HybridBond
    };
    direct.capacity = input
        .capacity
        .saturating_add(output.capacity)
        .saturating_add(1)
        .min(r.ops.len() / 2);
    let producer = next
        .regions
        .iter_mut()
        .find(|body| body.region == input.src)?;
    for op in &mut producer.ops {
        if let Send { channel, .. } = op
            && *channel == input.id
        {
            *channel = output.id;
        }
    }
    let mut projected = state.clone();
    projected.registers.remove(&step.region);
    projected.channels.remove(&step.input);
    wf::check(&next).ok()?;
    exec_forward(&next, &projected, SchedulePolicy::RoundRobin).ok()?;
    Some((step, next, projected))
}

/// The two FIFOs and the relay register can hold at most their combined
/// depth plus one word, bounded by the batch length. Check both the empty
/// and resident markings before installing each shortcut. Restart to handle
/// chains in any declaration order.
pub(super) fn contract(p: &mut SpatialProgram, state: &mut SpatialState) -> Vec<Contraction> {
    let mut removed = Vec::new();
    while let Some((step, next, projected)) = p.regions.iter().find_map(|r| candidate(p, state, r))
    {
        *p = next;
        *state = projected;
        removed.push(step);
    }
    removed
}
