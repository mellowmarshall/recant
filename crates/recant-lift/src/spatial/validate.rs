use super::{LiftError as Error, Pipeline, Port, SpatialStage};
use recant_mir::spatial::{ChannelId, ChannelSpec, RegionId, RegionSpec, SpatialTopology, wf};
use recant_mir::target::TargetArch;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const RESERVED: &str = "Stream array assert bool burn call cant channel commit const declassify
    decreases delocal do else end ensures enum fi fn for from i16 i32 i64 i8 if import in in_end
    in_exch invariant law let local loop m match old out_commit park parkz procedure proof pub
    recant recv region requires return rev rof sdiv64 secret send simd skip smulhi64 srem64
    step_by struct then to trait type u16 u32 u64 u8 udiv64 umulhi64 uncall until urem64
    via wake wakez with main";

pub(crate) fn identifier(name: &str) -> Result<(), Error> {
    if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || RESERVED.split_ascii_whitespace().any(|w| w == name)
    {
        return Err(Error::Name(name.into()));
    }
    Ok(())
}

pub(super) struct Graph<'a> {
    pub topology: SpatialTopology,
    pub order: Vec<RegionId>,
    channels: BTreeMap<&'a str, ChannelId>,
    counts: Vec<[usize; 2]>,
}

impl<'a> Graph<'a> {
    pub fn new(spec: &Pipeline<'a>) -> Result<Self, Error> {
        let mut topology = SpatialTopology::default();
        let mut names = BTreeMap::new();
        let mut channels = BTreeMap::new();
        let n = spec.stages.len();
        if n < 2 {
            return Err(Error::Disconnected);
        }
        for stage in &spec.stages {
            identifier(stage.name)?;
            let id = RegionId(names.len().try_into().map_err(|_| Error::Limit)?);
            if names.insert(stage.name, id).is_some() {
                return Err(Error::Name(stage.name.into()));
            }
            if stage.firings == 0 {
                return Err(Error::Balance(stage.name.into()));
            }
            topology.regions.push(RegionSpec {
                id,
                name: stage.name.into(),
                arch: stage.arch,
                clock_period_ps: clock_period(stage.arch),
                local_words: 0,
            });
        }
        for edge in &spec.edges {
            identifier(edge.name)?;
            let id = ChannelId(channels.len().try_into().map_err(|_| Error::Limit)?);
            if names.contains_key(edge.name) || channels.insert(edge.name, id).is_some() {
                return Err(Error::Name(edge.name.into()));
            }
            if !matches!(edge.bits, 8 | 16 | 32) || edge.capacity == 0 {
                return Err(Error::Channel(edge.name.into()));
            }
            u32::try_from(edge.capacity).map_err(|_| Error::Limit)?;
            let lookup = |name: &str| {
                names
                    .get(name)
                    .copied()
                    .ok_or_else(|| Error::Unknown(name.into()))
            };
            topology.channels.push(ChannelSpec {
                id,
                name: edge.name.into(),
                src: lookup(edge.source)?,
                dst: lookup(edge.sink)?,
                word_bits: edge.bits,
                capacity: edge.capacity,
                link: edge.link,
            });
        }
        wf::check_topology(&topology)?;
        Ok(Self {
            order: ordered(&topology)?,
            topology,
            channels,
            counts: vec![[0; 2]; spec.edges.len()],
        })
    }

    pub fn ports(
        &mut self,
        id: RegionId,
        stage: &SpatialStage<'_>,
        widths: &[u32],
        send: bool,
    ) -> Result<Vec<Option<ChannelId>>, Error> {
        let ports = if send { &stage.outputs } else { &stage.inputs };
        if ports.len() != widths.len() || widths.is_empty() {
            return Err(Error::Signature(stage.name.into()));
        }
        ports
            .iter()
            .zip(widths)
            .map(|(&port, &width)| {
                if !matches!(width, 8 | 16 | 32) {
                    return Err(Error::Signature(stage.name.into()));
                }
                let Port::Stream(name) = port else {
                    return Ok(None);
                };
                let &key = self
                    .channels
                    .get(name)
                    .ok_or_else(|| Error::Unknown(name.into()))?;
                let ch = &self.topology.channels[key.0 as usize];
                let owner = if send { ch.src } else { ch.dst };
                if id != owner {
                    return Err(Error::Ownership(name.into()));
                }
                if width != u32::from(ch.word_bits) {
                    return Err(Error::Signature(name.into()));
                }
                let n = &mut self.counts[key.0 as usize][usize::from(send)];
                *n = n.checked_add(stage.firings).ok_or(Error::Limit)?;
                Ok(Some(key))
            })
            .collect()
    }

    pub fn balanced(&self) -> Result<(), Error> {
        for (ch, &[recv, send]) in self.topology.channels.iter().zip(&self.counts) {
            if send == 0 || send != recv {
                return Err(Error::Balance(ch.name.clone()));
            }
        }
        Ok(())
    }
}

pub(crate) fn ordered(topology: &SpatialTopology) -> Result<Vec<RegionId>, Error> {
    let n = topology.regions.len();
    let mut incident = vec![Vec::new(); n];
    let mut degree = vec![0; n];
    for ch in &topology.channels {
        incident[ch.src.0 as usize].push(ch);
        incident[ch.dst.0 as usize].push(ch);
        degree[ch.dst.0 as usize] += 1;
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![RegionId(0)];
    while let Some(id) = stack.pop() {
        if seen.insert(id) {
            for ch in &incident[id.0 as usize] {
                stack.push(if ch.src == id { ch.dst } else { ch.src });
            }
        }
    }
    if seen.len() != n {
        return Err(Error::Disconnected);
    }
    let mut ready: VecDeque<_> = topology
        .regions
        .iter()
        .map(|r| r.id)
        .filter(|id| degree[id.0 as usize] == 0)
        .collect();
    let mut order = Vec::new();
    while let Some(id) = ready.pop_front() {
        order.push(id);
        for ch in &incident[id.0 as usize] {
            if ch.src == id {
                let d = &mut degree[ch.dst.0 as usize];
                *d -= 1;
                if *d == 0 {
                    ready.push_back(ch.dst);
                }
            }
        }
    }
    if order.len() != n {
        return Err(Error::Cycle);
    }
    Ok(order)
}

pub(crate) fn clock_period(arch: TargetArch) -> u64 {
    match arch {
        TargetArch::PisaT | TargetArch::NativeHost => 1000,
        TargetArch::Adiabatic2Lal => 200,
        TargetArch::OpticalMzi => 40,
    }
}
