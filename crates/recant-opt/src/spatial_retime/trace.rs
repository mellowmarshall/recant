use super::{Error, Timing};
use recant_mir::spatial::{ChannelId, ChannelOp, SpatialProgram, SpatialState};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn port(op: ChannelOp) -> Option<(ChannelId, bool)> {
    use ChannelOp::*;
    match op {
        Send { channel, .. } | Unrecv { channel, .. } => Some((channel, true)),
        Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
            Some((channel, false))
        }
        _ => None,
    }
}

struct Step {
    period: u128,
    previous: Option<usize>,
    port: Option<(usize, bool)>,
}

#[derive(Default)]
struct Stream {
    pushes: Vec<usize>,
    pops: Vec<usize>,
}

pub(super) struct Trace {
    steps: Vec<Step>,
    streams: Vec<Stream>,
    resident: Vec<usize>,
    pub ids: Vec<ChannelId>,
}

#[derive(Default, Clone)]
struct Event {
    pending: usize,
    ready: u128,
    issued: u128,
    next: [Option<usize>; 2],
    peer: Option<usize>,
}

pub(super) enum Replay {
    Live(Timing),
    Blocked(BTreeSet<usize>),
}

impl Trace {
    pub fn new(p: &SpatialProgram, initial: &SpatialState) -> Self {
        let ids: Vec<_> = initial.channels.keys().copied().collect();
        let resident = initial.channels.values().map(|q| q.len()).collect();
        let indices: BTreeMap<_, _> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let clocks: BTreeMap<_, _> = p
            .topology
            .regions
            .iter()
            .map(|r| (r.id, r.clock_period_ps))
            .collect();
        let mut streams: Vec<_> = ids.iter().map(|_| Stream::default()).collect();
        let mut steps = Vec::new();
        for body in &p.regions {
            let period = u128::from(clocks[&body.region]);
            let mut previous = None;
            for &op in &body.ops {
                let index = steps.len();
                let port = port(op).map(|(id, push)| {
                    let i = indices[&id];
                    if push {
                        streams[i].pushes.push(index);
                    } else {
                        streams[i].pops.push(index);
                    }
                    (i, push)
                });
                steps.push(Step {
                    period,
                    previous,
                    port,
                });
                previous = Some(index);
            }
        }
        Self {
            steps,
            streams,
            resident,
            ids,
        }
    }

    pub fn floor(&self) -> Vec<usize> {
        self.resident.iter().map(|&len| len.max(1)).collect()
    }

    pub fn capacities(&self, p: &SpatialProgram) -> Vec<usize> {
        let depths: BTreeMap<_, _> = p
            .topology
            .channels
            .iter()
            .map(|c| (c.id, c.capacity))
            .collect();
        self.ids.iter().map(|id| depths[id]).collect()
    }

    pub fn install(&self, p: &mut SpatialProgram, caps: &[usize]) {
        for ch in &mut p.topology.channels {
            ch.capacity = caps[self.ids.binary_search(&ch.id).unwrap()];
        }
    }

    pub fn saturated(&self, i: usize, depth: usize) -> bool {
        depth - self.resident[i] >= self.streams[i].pushes.len()
    }

    pub fn replay(&self, caps: &[usize]) -> Result<Replay, Error> {
        if self.resident.iter().any(|&n| n != 0)
            && let blocked @ Replay::Blocked(_) = self.run(caps, false)?
        {
            return Ok(blocked);
        }
        self.run(caps, true)
    }

    #[doc = "The jth pop depends on launch j minus the initial fill. The jth launch
    needs credit from pop j minus the initial free space. A dependency supplies
    its token or credit strictly after its issue edge, even across clock domains."]
    fn run(&self, caps: &[usize], resident: bool) -> Result<Replay, Error> {
        let mut events = vec![Event::default(); self.steps.len()];
        for (i, step) in self.steps.iter().enumerate() {
            if let Some(previous) = step.previous {
                events[previous].next[0] = Some(i);
                events[i].pending += 1;
            }
        }
        let mut edge = |from: usize, to: usize| {
            events[from].next[1] = Some(to);
            events[to].peer = Some(from);
            events[to].pending += 1;
        };
        for (i, stream) in self.streams.iter().enumerate() {
            let fill = if resident { self.resident[i] } else { 0 };
            let free = caps[i] - fill;
            for (&push, &pop) in stream.pushes.iter().zip(stream.pops.iter().skip(fill)) {
                edge(push, pop);
            }
            for (&pop, &push) in stream.pops.iter().zip(stream.pushes.iter().skip(free)) {
                edge(pop, push);
            }
        }
        let mut ready: Vec<_> = events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| (e.pending == 0).then_some(i))
            .collect();
        let mut timing = Timing::default();
        let mut remaining = self.steps.len();
        while let Some(i) = ready.pop() {
            remaining -= 1;
            let step = &self.steps[i];
            let previous = step.previous.map_or(0, |j| events[j].issued);
            let cycle = (events[i].ready / step.period)
                .checked_add(1)
                .ok_or(Error::Overflow)?;
            let issued = cycle.checked_mul(step.period).ok_or(Error::Overflow)?;
            events[i].issued = issued;
            timing.makespan_ps = timing.makespan_ps.max(issued);
            if let Some((_, push)) = step.port {
                let wait = cycle - previous / step.period - 1;
                if push {
                    timing.send_stalls = timing
                        .send_stalls
                        .checked_add(wait)
                        .ok_or(Error::Overflow)?;
                }
                timing.stalls = timing.stalls.checked_add(wait).ok_or(Error::Overflow)?;
            }
            for j in events[i].next.into_iter().flatten() {
                let next = &mut events[j];
                next.ready = next.ready.max(issued);
                next.pending -= 1;
                if next.pending == 0 {
                    ready.push(j);
                }
            }
        }
        if remaining == 0 {
            return Ok(Replay::Live(timing));
        }
        Ok(Replay::Blocked(self.cycle(&events)))
    }

    #[doc = "Each unfinished step is waiting for an unfinished predecessor.
    Follow one predecessor per step until a cycle repeats. Only credit
    edges on that cycle can break it when more SRAM becomes available."]
    fn cycle(&self, events: &[Event]) -> BTreeSet<usize> {
        let mut seen = vec![None; events.len()];
        let mut path = Vec::new();
        let mut i = events.iter().position(|e| e.issued == 0).unwrap();
        loop {
            if let Some(start) = seen[i] {
                return path[start..].iter().flatten().copied().collect();
            }
            seen[i] = Some(path.len());
            let step = &self.steps[i];
            if let Some(prev) = step.previous.filter(|&j| events[j].issued == 0) {
                path.push(None);
                i = prev;
            } else {
                path.push(step.port.and_then(|(ch, push)| push.then_some(ch)));
                i = events[i].peer.unwrap();
            }
        }
    }
}
