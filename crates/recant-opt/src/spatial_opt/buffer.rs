#![doc = "Exact uniform FIFO depths for a finite, balanced Kahn batch."]

use std::collections::BTreeMap;

/// A firing atomically consumes one burst from every input and emits
/// one burst on every output. Clock edges start at zero. At a shared
/// timestamp, smaller stage IDs run first and transfers are immediate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    /// Stage identifier.
    pub id: usize,
    /// Positive words emitted per output.
    pub produce: u32,
    /// Positive words consumed per input.
    pub consume: u32,
    /// Positive GALS period, in common integer time units.
    pub period: u32,
    /// Number of firings in this batch.
    pub firings: u32,
}

/// One independently bounded, single-writer, single-reader FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Producer ID.
    pub src_stage: usize,
    /// Consumer ID.
    pub dst_stage: usize,
    /// Initial marking, including any feedback tokens.
    pub initial_words: u32,
}

/// Smallest common capacities in words. A batch ends at a barrier with
/// the initial marking restored. An indefinitely faster free-running
/// source would require unbounded storage without such a barrier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferSizing {
    /// Smallest common depth allowing every firing to complete.
    pub n_min_live: u64,
    /// Smallest common depth preserving every input-ready clock opportunity.
    pub n_zero_stall: u64,
    /// Exact stall-free depths if channels can be sized individually.
    pub peaks: Vec<u64>,
}

/// First schedule without backpressure. Its peaks suffice by replay, and
/// any smaller capacity must block at the first divergent send. Then
/// binary-search the monotone predicate "a complete firing order exists".
/// A larger depth can always replay an order feasible at a smaller depth.
pub fn size_buffers(actors: &[Actor], channels: &[Channel]) -> Result<BufferSizing, &'static str> {
    let network = Network::new(actors, channels)?;
    let peaks = network
        .run(u64::MAX)
        .ok_or("deadlock without backpressure")?;
    Ok(size_by_replay(peaks, &network.initial, |depth| {
        network.run(depth).is_some()
    }))
}

/// Both atomic actors and MIR steps supply an unbounded clock replay and
/// their own completion predicate. Every declared FIFO needs at least one
/// slot, including idle FIFOs with no launches in this batch.
pub(crate) fn size_by_replay(
    mut peaks: Vec<u64>,
    floors: &[u64],
    live: impl FnMut(u64) -> bool,
) -> BufferSizing {
    let mut lower = 0;
    for (peak, &floor) in peaks.iter_mut().zip(floors) {
        let min = floor.max(1);
        *peak = (*peak).max(min);
        lower = lower.max(min);
    }
    let n_zero_stall = peaks.iter().copied().max().unwrap_or(0);
    BufferSizing {
        n_min_live: minimum_live(lower, n_zero_stall, live),
        n_zero_stall,
        peaks,
    }
}

/// Shared monotone credit search. The caller supplies a known live upper
/// bound and the exact completion predicate for its firing granularity.
pub(crate) fn minimum_live(mut lo: u64, mut hi: u64, mut live: impl FnMut(u64) -> bool) -> u64 {
    while lo < hi {
        let depth = lo + (hi - lo) / 2;
        if live(depth) {
            hi = depth;
        } else {
            lo = depth + 1;
        }
    }
    lo
}

struct Ports {
    actor: Actor,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
}

struct Network {
    stages: Vec<Ports>,
    initial: Vec<u64>,
}

impl Network {
    fn new(actors: &[Actor], channels: &[Channel]) -> Result<Self, &'static str> {
        if actors.is_empty() || channels.is_empty() {
            return Err("empty network");
        }
        let mut stages = Vec::with_capacity(actors.len());
        let mut ids = BTreeMap::new();
        for &actor in actors {
            if actor.period == 0
                || actor.produce == 0
                || actor.consume == 0
                || actor.firings == 0
                || ids.insert(actor.id, stages.len()).is_some()
            {
                return Err("invalid actor");
            }
            stages.push(Ports {
                actor,
                inputs: Vec::new(),
                outputs: Vec::new(),
            });
        }
        let mut initial = Vec::new();
        for (i, channel) in channels.iter().enumerate() {
            let src = *ids.get(&channel.src_stage).ok_or("unknown producer")?;
            let dst = *ids.get(&channel.dst_stage).ok_or("unknown consumer")?;
            if src == dst {
                return Err("self-loop");
            }
            let (a, b) = (actors[src], actors[dst]);
            if u64::from(a.firings) * u64::from(a.produce)
                != u64::from(b.firings) * u64::from(b.consume)
            {
                return Err("unbalanced batch");
            }
            stages[src].outputs.push(i);
            stages[dst].inputs.push(i);
            initial.push(u64::from(channel.initial_words));
        }
        if stages
            .iter()
            .any(|s| s.inputs.is_empty() && s.outputs.is_empty())
        {
            return Err("disconnected actor");
        }
        Ok(Self { stages, initial })
    }

    /// Enabled actors commute. On a shared FIFO the only other actor
    /// can add input or free space, never remove the enabling condition.
    /// Thus an enabled firing can move to the front of any successful
    /// completion. Greedy failure proves that no such completion exists.
    fn run(&self, depth: u64) -> Option<Vec<u64>> {
        let mut words = self.initial.clone();
        let mut peaks = words.clone();
        let mut left: Vec<_> = self.stages.iter().map(|s| s.actor.firings).collect();
        let mut last = None;
        while left.iter().any(|&n| n > 0) {
            let mut next = None;
            for (i, ports) in self.stages.iter().enumerate() {
                let a = ports.actor;
                if left[i] == 0
                    || ports
                        .inputs
                        .iter()
                        .any(|&c| words[c] < u64::from(a.consume))
                    || ports
                        .outputs
                        .iter()
                        .any(|&c| depth - words[c] < u64::from(a.produce))
                {
                    continue;
                }
                let event = (next_tick(last, a), a.id, i);
                if next.is_none_or(|old| event < old) {
                    next = Some(event);
                }
            }
            let (time, id, i) = next?;
            last = Some((time, id));
            left[i] -= 1;
            let ports = &self.stages[i];
            for &c in &ports.inputs {
                words[c] -= u64::from(ports.actor.consume);
            }
            for &c in &ports.outputs {
                words[c] += u64::from(ports.actor.produce);
                peaks[c] = peaks[c].max(words[c]);
            }
        }
        Some(peaks)
    }
}

/// Skip blocked ticks. Between successful firings the marking is constant.
fn next_tick(last: Option<(u128, usize)>, actor: Actor) -> u128 {
    let Some((time, id)) = last else { return 0 };
    let period = u128::from(actor.period);
    let earliest = time + u128::from(actor.id <= id);
    earliest.div_ceil(period) * period
}
