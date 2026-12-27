use std::collections::{BTreeMap, VecDeque};

use crate::VizError;
use crate::panel::{invalid, limit};
use crate::spatial_timeline_svg::{
    ChannelOccupancy, ConservationCheck, FlowDirection, MAX_TIMELINE_STEPS, RegionOp,
    RegionStepEvent, SpatialTimeline, TimelineChannel, TimelineRegion, TimelineStep,
};
use crate::spatial_topo_svg::SpatialTopology;

#[derive(Clone, Copy)]
pub(super) struct Action {
    pub op: RegionOp,
    pub channel: Option<u32>,
    count: u64,
}

impl Action {
    pub fn compute(count: u64) -> Self {
        Self {
            op: RegionOp::Compute,
            channel: None,
            count,
        }
    }

    pub fn transfer(op: RegionOp, channel: u32) -> Self {
        Self {
            op,
            channel: Some(channel),
            count: 1,
        }
    }

    fn pushes(self) -> bool {
        matches!(self.op, RegionOp::Send | RegionOp::Unrecv)
    }

    fn event(self, id: u32, op: RegionOp) -> RegionStepEvent {
        RegionStepEvent {
            region_id: id.to_string(),
            op,
            channel_id: self.channel.map(|cid| cid.to_string()),
        }
    }
}

pub(super) struct Lane {
    pub id: u32,
    pub period: u64,
    pub ops: VecDeque<Action>,
    pub finish: u128,
}

/// The nth pop needs the nth token. The nth push needs the nth free slot.
/// Store times only for actual moves, even if the declared capacity is large.
struct Fifo {
    capacity: u32,
    initial: u32,
    level: u32,
    pushes: Vec<u128>,
    pops: Vec<u128>,
}

impl Fifo {
    fn ready_time(&self, push: bool) -> u128 {
        let (issued, free, times) = if push {
            (self.pushes.len(), self.capacity - self.initial, &self.pops)
        } else {
            (self.pops.len(), self.initial, &self.pushes)
        };
        issued.checked_sub(free as usize).map_or(0, |i| times[i])
    }
}

pub(super) struct Trace {
    timeline: SpatialTimeline,
    fifos: BTreeMap<u32, Fifo>,
    cluster: bool,
    reverse: bool,
    elapsed: u128,
    base: u128,
}

impl Trace {
    pub fn new(
        topo: &SpatialTopology,
        levels: impl Iterator<Item = (u32, usize)>,
        cluster: bool,
    ) -> Self {
        let regions = topo
            .regions
            .iter()
            .map(|r| TimelineRegion {
                id: r.id.clone(),
                name: r.name.clone(),
                arch: r.arch,
            })
            .collect();
        let channels = topo
            .channels
            .iter()
            .map(|c| TimelineChannel {
                id: c.id.clone(),
                name: c.name.clone(),
                src: c.src.clone(),
                dst: c.dst.clone(),
                capacity: c.capacity,
                link: c.link,
            })
            .collect();
        let fifos = topo
            .channels
            .iter()
            .zip(levels)
            .map(|(ch, (id, level))| {
                (
                    id,
                    Fifo {
                        capacity: ch.capacity,
                        initial: level as u32,
                        level: level as u32,
                        pushes: Vec::new(),
                        pops: Vec::new(),
                    },
                )
            })
            .collect();
        Self {
            timeline: SpatialTimeline {
                title: "Kahn token flow · live FIFO occupancy".into(),
                note: "Shaded FIFO tracks mark blocked endpoints before issue.".into(),
                provenance: topo.provenance,
                regions,
                channels,
                steps: Vec::new(),
                conservation: ConservationCheck {
                    forward_tokens: 0,
                    reverse_tokens: 0,
                    committed_tokens: 0,
                    residual_words: 0,
                    residual_pj: 0.0,
                    bit_conserved: false,
                },
            },
            fifos,
            cluster,
            reverse: false,
            elapsed: 0,
            base: 0,
        }
    }

    pub fn begin_reverse(&mut self) {
        self.reverse = true;
        self.base = self.elapsed;
        self.elapsed = 0;
        for fifo in self.fifos.values_mut() {
            fifo.initial = fifo.level;
            fifo.pushes.clear();
            fifo.pops.clear();
        }
    }

    pub fn blocked(&self, action: Action) -> bool {
        action.channel.is_some_and(|id| {
            let fifo = &self.fifos[&id];
            if action.pushes() {
                fifo.level == fifo.capacity
            } else {
                fifo.level == 0
            }
        })
    }

    /// A cluster segment owns its issue slot until all its instructions complete.
    /// HALT and empty segments consume no clock edges.
    pub fn issue(&mut self, lanes: &mut [Lane], index: usize) -> Result<(), VizError> {
        let action = lanes[index]
            .ops
            .pop_front()
            .ok_or_else(|| invalid("schedule", "unexpected extra action"))?;
        if self.blocked(action) {
            return Err(invalid("schedule", "blocked channel action"));
        }
        for _ in 0..action.count {
            let tick = self.timeline.steps.len();
            limit(tick + 1, MAX_TIMELINE_STEPS)?;
            let mut events = vec![action.event(lanes[index].id, action.op)];
            for (i, lane) in lanes.iter().enumerate() {
                if i != index
                    && let Some(&next) = lane.ops.front()
                    && self.blocked(next)
                {
                    let stall = match next.op {
                        RegionOp::Send | RegionOp::Unsend => RegionOp::SendStall,
                        _ => RegionOp::RecvStall,
                    };
                    events.push(next.event(lane.id, stall));
                }
            }
            self.advance(&mut lanes[index], action);
            let mut samples = Vec::with_capacity(self.fifos.len());
            for (&id, fifo) in &self.fifos {
                let channel_id = id.to_string();
                let stalled = events
                    .iter()
                    .any(|ev| ev.op.is_stall() && ev.channel_id.as_ref() == Some(&channel_id));
                samples.push(ChannelOccupancy {
                    channel_id,
                    occupancy: fifo.level,
                    stalled,
                });
            }
            let direction = if self.reverse {
                FlowDirection::Reverse
            } else {
                FlowDirection::Forward
            };
            self.timeline.steps.push(TimelineStep {
                tick: tick as u64,
                time_ps: (self.base + self.elapsed) as f64,
                direction,
                region_events: events,
                channel_occupancies: samples,
            });
        }
        Ok(())
    }

    /// MIR issues on the first edge strictly after its dependencies. PISA-T
    /// starts at the first available edge and spends a full cycle there.
    fn advance(&mut self, lane: &mut Lane, action: Action) {
        let ready = action
            .channel
            .map_or(0, |id| self.fifos[&id].ready_time(action.pushes()));
        let period = u128::from(lane.period);
        let start = lane.finish.max(ready);
        let edge = if self.cluster {
            start.div_ceil(period)
        } else {
            start / period
        };
        lane.finish = (edge + 1) * period;
        self.elapsed = self.elapsed.max(lane.finish);
        if let Some(id) = action.channel {
            let fifo = self.fifos.get_mut(&id).expect("validated channel");
            if action.pushes() {
                fifo.level += 1;
                fifo.pushes.push(lane.finish);
            } else {
                fifo.level -= 1;
                fifo.pops.push(lane.finish);
            }
            let c = &mut self.timeline.conservation;
            c.forward_tokens += u64::from(action.op == RegionOp::Send);
            c.reverse_tokens += u64::from(action.op == RegionOp::Unsend);
            c.committed_tokens += u64::from(action.op == RegionOp::Commit);
        }
    }

    pub fn verify(&self, id: u32, level: usize) -> Result<(), VizError> {
        if self.fifos[&id].level as usize != level {
            return Err(invalid("channel.occupancy", "executor and trace disagree"));
        }
        Ok(())
    }

    pub fn finish(mut self) -> SpatialTimeline {
        let c = &mut self.timeline.conservation;
        c.residual_words = self.fifos.values().map(|fifo| u64::from(fifo.level)).sum();
        c.bit_conserved = (self.reverse || c.committed_tokens > 0)
            && c.forward_tokens == c.reverse_tokens + c.committed_tokens;
        self.timeline
    }
}
