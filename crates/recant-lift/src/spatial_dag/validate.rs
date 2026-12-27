use super::{
    DagKernel, DagLiftError as Error, DagPipelineSpec, MAX_DAG_EDGES, MAX_DAG_NODES, MAX_DAG_OPS,
    MAX_FIRINGS, MAX_RATE,
};
use crate::Lifted;
use crate::spatial::LiftError;
use crate::spatial::validate::{clock_period, identifier, ordered};
use recant_mir::spatial::{ChannelId, ChannelSpec, RegionId, RegionSpec, SpatialTopology};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Graph {
    pub topology: SpatialTopology,
    pub order: Vec<RegionId>,
    pub register_budget: usize,
}

#[doc = "With whole bursts the reachable residues are multiples of gcd(p,c). The producer must be able to add p when c-gcd(p,c) words remain."]
fn minimum_depth(p: usize, c: usize) -> usize {
    let (mut a, mut b) = (p, c);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    p + c - a
}

pub(super) fn graph(spec: &DagPipelineSpec<'_>) -> Result<Graph, Error> {
    if spec.nodes.len() > MAX_DAG_NODES || spec.edges.len() > MAX_DAG_EDGES {
        return Err(Error::Limit);
    }
    if spec.nodes.is_empty() || spec.edges.is_empty() {
        return Err(Error::Disconnected);
    }
    let mut topology = SpatialTopology::default();
    let mut regions = BTreeMap::new();
    for (i, node) in spec.nodes.iter().enumerate() {
        let id = RegionId(i as u32);
        if identifier(node.name).is_err() || regions.insert(node.name, id).is_some() {
            return Err(Error::Name(node.name.into()));
        }
        if node.firings == 0 {
            return Err(Error::Rate(node.name.into()));
        }
        if node.firings > MAX_FIRINGS {
            return Err(Error::Limit);
        }
        topology.regions.push(RegionSpec {
            id,
            name: node.name.into(),
            arch: node.arch,
            clock_period_ps: clock_period(node.arch),
            local_words: 0,
        });
    }
    let lookup = |name: &str| {
        regions
            .get(name)
            .copied()
            .ok_or_else(|| Error::MissingIsland(name.into()))
    };
    let mut ids = BTreeSet::new();
    for (i, e) in spec.edges.iter().enumerate() {
        if identifier(e.id).is_err() || regions.contains_key(e.id) || !ids.insert(e.id) {
            return Err(Error::Name(e.id.into()));
        }
        topology.channels.push(ChannelSpec {
            id: ChannelId(i as u32),
            name: e.id.into(),
            src: lookup(e.from)?,
            dst: lookup(e.to)?,
            link: e.link,
            capacity: e.capacity,
            word_bits: 0,
        });
    }
    if topology.channels.iter().any(|ch| ch.src == ch.dst) {
        return Err(Error::Cycle);
    }
    let order = ordered(&topology).map_err(|error| match error {
        LiftError::Cycle => Error::Cycle,
        _ => Error::Disconnected,
    })?;
    let mut sinks = BTreeSet::new();
    let mut remaining = MAX_DAG_OPS;
    for (e, ch) in spec.edges.iter().zip(&topology.channels) {
        let src = &spec.nodes[ch.src.0 as usize];
        let dst = &spec.nodes[ch.dst.0 as usize];
        let (p, c) = (e.produce_rate, e.consume_rate);
        if !(1..=MAX_RATE).contains(&p) || !(1..=MAX_RATE).contains(&c) {
            return Err(Error::Rate(e.id.into()));
        }
        let produced = src.firings.checked_mul(p).ok_or(Error::Limit)?;
        let consumed = dst.firings.checked_mul(c).ok_or(Error::Limit)?;
        if produced != consumed {
            return Err(Error::Balance(e.id.into()));
        }
        if e.capacity < minimum_depth(p, c) {
            return Err(Error::Capacity(e.id.into()));
        }
        remaining = remaining.checked_sub(e.capacity).ok_or(Error::Limit)?;
        if matches!(src.kernel, DagKernel::Commit)
            || matches!(dst.kernel, DagKernel::Commit) != e.commit_horizon
            || (e.commit_horizon && (e.sink_port != 0 || !sinks.insert(ch.dst)))
        {
            return Err(Error::Horizon(e.id.into()));
        }
    }
    Ok(Graph {
        topology,
        order,
        register_budget: remaining,
    })
}

pub(super) struct Ports {
    pub inputs: Vec<Option<ChannelId>>,
    pub outputs: Vec<Vec<ChannelId>>,
    pub horizon: Option<ChannelId>,
}

pub(super) fn bind(
    spec: &DagPipelineSpec<'_>,
    topology: &mut SpatialTopology,
    kernels: &[Option<Lifted>],
) -> Result<Vec<Ports>, Error> {
    let mut ports: Vec<_> = kernels
        .iter()
        .map(|k| Ports {
            inputs: vec![None; k.as_ref().map_or(0, |k| k.inputs.len())],
            outputs: vec![Vec::new(); k.as_ref().map_or(0, |k| k.outputs.len())],
            horizon: None,
        })
        .collect();
    for (ch, e) in topology.channels.iter_mut().zip(&spec.edges) {
        let (u, v) = (ch.src.0 as usize, ch.dst.0 as usize);
        let invalid = || Error::Port(e.id.into());
        let start = e.source_port;
        let end = start.checked_add(e.produce_rate).ok_or_else(invalid)?;
        let src = kernels[u].as_ref().ok_or_else(invalid)?;
        let widths = src.out_widths.get(start..end).ok_or_else(invalid)?;
        let bits = widths[0];
        if !matches!(bits, 8 | 16 | 32) || widths.iter().any(|&w| w != bits) {
            return Err(invalid());
        }
        ch.word_bits = bits as u16;
        for output in &mut ports[u].outputs[start..end] {
            output.push(ch.id);
        }
        if let Some(dst) = &kernels[v] {
            let start = e.sink_port;
            let end = start.checked_add(e.consume_rate).ok_or_else(invalid)?;
            let inputs = dst.inputs.get(start..end).ok_or_else(invalid)?;
            for (&width, port) in inputs.iter().zip(&mut ports[v].inputs[start..end]) {
                if width != bits || port.replace(ch.id).is_some() {
                    return Err(invalid());
                }
            }
        } else {
            ports[v].horizon = Some(ch.id);
        }
    }
    Ok(ports)
}
