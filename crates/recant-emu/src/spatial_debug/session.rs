use super::watch::{Observation, Watches};
use super::{ClusterSnapshot, Event, Stall, Stop, StopReason, Transfer, Watch, WatchId};
use crate::machine::{Dir, Machine};
use crate::spatial_cluster::{
    ChannelId, ClusterChannelSpec, ClusterError, ClusterState, IslandAction, IslandId,
    SchedulePolicy, Scheduler, SpatialClusterSpec,
};
use crate::step::{bstep, delta};
use std::collections::BTreeMap;

/// One reversible boundary. Only the last tick of an action moved the cursor.
/// HALT and zero-length segments consume a turn without an inverse instruction.
#[derive(Clone, Copy)]
struct Frame {
    index: usize,
    action: IslandAction,
    offset: u64,
    cursor: Option<usize>,
    instruction: bool,
}

/// Live cluster and the exact issue path leading to the current tick.
pub struct Session<'a> {
    spec: &'a SpatialClusterSpec,
    links: BTreeMap<ChannelId, &'a ClusterChannelSpec>,
    state: ClusterState,
    scheduler: Scheduler<'a>,
    history: Vec<Frame>,
    stalls: BTreeMap<ChannelId, usize>,
    watches: Watches,
}

impl<'a> Session<'a> {
    /// Validate the network and start with empty rings at tick zero.
    pub fn new(spec: &'a SpatialClusterSpec, policy: SchedulePolicy) -> Result<Self, ClusterError> {
        Ok(Self {
            spec,
            state: ClusterState::initial(spec)?,
            links: spec.channels.iter().map(|c| (c.id, c)).collect(),
            scheduler: Scheduler::new(spec, policy, false),
            history: Vec::new(),
            stalls: spec.channels.iter().map(|c| (c.id, 0)).collect(),
            watches: Watches::default(),
        })
    }

    /// Number of ticks executed minus ticks undone.
    pub fn tick(&self) -> usize {
        self.history.len()
    }

    /// Inspect the live machines and physical rings without copying them.
    pub fn state(&self) -> &ClusterState {
        &self.state
    }

    /// Capture the full architectural state and reversible debugger counters.
    pub fn snapshot(&self) -> ClusterSnapshot {
        let halted = self
            .spec
            .islands
            .iter()
            .enumerate()
            .filter_map(|(i, island)| self.scheduler.pending(i).is_none().then_some(island.id));
        ClusterSnapshot::capture(self.tick(), &self.state, halted, &self.stalls)
    }

    /// Register and enable a predicate. Duplicate predicates have independent IDs.
    pub fn watch(&mut self, watch: Watch) -> WatchId {
        self.watches.add(watch)
    }

    /// Toggle one predicate. An unknown ID returns false.
    pub fn set_enabled(&mut self, id: WatchId, enabled: bool) -> bool {
        self.watches.set_enabled(id, enabled)
    }

    /// Execute up to `n` ticks. A trapping attempt leaves its tick unissued.
    pub fn step_forward(&mut self, n: usize) -> Result<Stop, ClusterError> {
        self.walk(Dir::Forward, n)
    }

    /// Undo up to `n` ticks, refusing to undo a commit even with no watches.
    pub fn step_backward(&mut self, n: usize) -> Result<Stop, ClusterError> {
        self.walk(Dir::Backward, n)
    }

    /// Continue to the next enabled hit, halt, deadlock, commit or budget.
    pub fn run_until(&mut self, max_ticks: usize) -> Result<Stop, ClusterError> {
        self.step_forward(max_ticks)
    }

    /// Reverse to the next enabled hit, start, fence or budget.
    pub fn reverse_until(&mut self, max_ticks: usize) -> Result<Stop, ClusterError> {
        self.step_backward(max_ticks)
    }

    pub(crate) fn pending(&self, index: usize) -> Option<IslandAction> {
        self.scheduler.pending(index)
    }

    pub(crate) fn state_mut(&mut self) -> &mut ClusterState {
        &mut self.state
    }

    pub(crate) fn issue(&mut self, index: usize) -> Result<bool, ClusterError> {
        let frame = self
            .forward_frame(Some(index))?
            .ok_or(ClusterError::Deadlock)?;
        let id = self.spec.islands[frame.index].id;
        self.apply(frame, id, false, &mut Vec::new())?;
        Ok(self.history.last().unwrap().cursor.is_some())
    }

    pub(crate) fn rewind_one(&mut self) -> Result<bool, ClusterError> {
        let Some(frame) = self.backward_frame()? else {
            return Ok(false);
        };
        let id = self.spec.islands[frame.index].id;
        self.apply(frame, id, true, &mut Vec::new())?;
        Ok(true)
    }

    fn backward_frame(&self) -> Result<Option<Frame>, ClusterError> {
        let frame = self.history.last().copied();
        if let Some(Frame {
            action: IslandAction::Commit { channel },
            ..
        }) = frame
        {
            return Err(ClusterError::IrreversibleCommit(channel));
        }
        Ok(frame)
    }

    fn forward_frame(&self, selected: Option<usize>) -> Result<Option<Frame>, ClusterError> {
        if let Some(last) = self.history.last()
            && last.cursor.is_none()
        {
            return Ok(Some(Frame {
                offset: last.offset + 1,
                ..*last
            }));
        }
        let next = match selected {
            Some(i) => self.scheduler.pending(i).map(|op| (i, op)),
            None => self.scheduler.select(&self.state)?,
        };
        Ok(next.map(|(index, action)| Frame {
            index,
            action,
            offset: 0,
            cursor: None,
            instruction: false,
        }))
    }

    fn walk(&mut self, direction: Dir, mut remaining: usize) -> Result<Stop, ClusterError> {
        use StopReason::*;
        let mut stop = Stop {
            tick: self.tick(),
            direction,
            island: None,
            channel: None,
            reason: StepLimit,
        };
        let mut observations = Vec::new();
        loop {
            observations.clear();
            let backward = direction == Dir::Backward;
            let frame = if backward {
                match self.backward_frame() {
                    Ok(Some(frame)) => frame,
                    Ok(None) => {
                        stop.reason = ReachedStart;
                        break;
                    }
                    Err(ClusterError::IrreversibleCommit(channel)) => {
                        stop.island = Some(self.links[&channel].dst);
                        stop.channel = Some(channel);
                        stop.reason = HorizonFence;
                        break;
                    }
                    Err(error) => return Err(error),
                }
            } else {
                match self.forward_frame(None) {
                    Ok(Some(frame)) => frame,
                    Ok(None) => {
                        stop.reason = Halted;
                        break;
                    }
                    Err(ClusterError::Deadlock) => {
                        self.blocked(&mut observations);
                        stop.island = Some(observations[0].island);
                        stop.channel = observations[0].channel;
                        stop.reason = Deadlock;
                        self.check_watches(&mut stop, &observations);
                        break;
                    }
                    Err(e) => return Err(e),
                }
            };
            if remaining == 0 {
                break;
            }
            let id = self.spec.islands[frame.index].id;
            if !backward {
                self.blocked(&mut observations);
            }
            self.apply(frame, id, backward, &mut observations)?;
            if backward {
                self.blocked(&mut observations);
            }
            for o in &observations {
                if let Event::Stall(_) = o.event {
                    let count = self.stalls.get_mut(&o.channel.unwrap()).unwrap();
                    if backward {
                        *count -= 1;
                    } else {
                        *count += 1;
                    }
                }
            }
            remaining -= 1;
            stop.tick = self.tick();
            stop.island = Some(id);
            stop.channel = frame.action.channel();
            if self.check_watches(&mut stop, &observations) {
                break;
            }
            if matches!(frame.action, IslandAction::Commit { .. }) {
                stop.reason = HorizonFence;
                break;
            }
        }
        Ok(stop)
    }

    fn check_watches(&self, stop: &mut Stop, observations: &[Observation]) -> bool {
        let hits = self.watches.hits(observations);
        if let Some(first) = hits.first() {
            stop.island = Some(first.island);
            stop.channel = first.channel;
            stop.reason = StopReason::Hit(hits);
            true
        } else {
            false
        }
    }

    /// Sample all pending endpoints at the start of the forward tick.
    /// On undo that same set can be derived after restoring the scheduler.
    fn blocked(&self, observations: &mut Vec<Observation>) {
        for (i, island) in self.spec.islands.iter().enumerate() {
            if let Some(op) = self.scheduler.pending(i)
                && let Some(channel) = op.channel()
                && !self.state.channels[&channel].ready(op, false)
            {
                let stall = if matches!(op, IslandAction::Send { .. }) {
                    Stall::Full
                } else {
                    Stall::Empty
                };
                observations.push(Observation {
                    island: island.id,
                    channel: Some(channel),
                    event: Event::Stall(stall),
                });
            }
        }
    }

    fn apply(
        &mut self,
        mut frame: Frame,
        island: IslandId,
        backward: bool,
        observations: &mut Vec<Observation>,
    ) -> Result<(), ClusterError> {
        let machine = self.state.machines.get_mut(&island).unwrap();
        let mut before = [0; 32];
        before[..machine.regs.len()].copy_from_slice(&machine.regs);
        let channel = frame.action.channel();
        let mut observe = |event| {
            observations.push(Observation {
                island,
                channel,
                event,
            })
        };
        let finished = if let Some(key) = channel {
            let ring = self.state.channels.get_mut(&key).unwrap();
            if !ring.ready(frame.action, backward) {
                return Err(ClusterError::Deadlock);
            }
            let slot = ring.transfer(self.links[&key], island, machine, frame.action, backward)?;
            use IslandAction::*;
            observe(match (frame.action, backward) {
                (Send { .. }, false) => Event::Transfer(Transfer::Send, ring.slots[slot]),
                (Recv { reg, .. }, false) => Event::Transfer(Transfer::Recv, machine.regs[reg]),
                (Send { reg, .. }, true) => Event::Transfer(Transfer::Unsend, machine.regs[reg]),
                (Recv { .. }, true) => Event::Transfer(Transfer::Unrecv, ring.slots[slot]),
                (Commit { .. }, false) => Event::Commit(*ring.committed.last().unwrap()),
                _ => unreachable!("validated reversible bridge operation"),
            });
            true
        } else {
            let finished = frame.compute(machine, island, backward)?;
            if frame.instruction {
                observe(Event::Pc(machine.pc));
            }
            finished
        };
        for (reg, (&after, before)) in machine.regs.iter().zip(before).enumerate() {
            if before != after {
                observe(Event::Register { reg, before, after });
            }
        }
        if backward {
            if let Some(cursor) = frame.cursor {
                self.scheduler.rewind(frame.index, cursor);
            }
            self.history.pop();
        } else {
            if finished {
                frame.cursor = Some(self.scheduler.advance(frame.index));
            }
            self.history.push(frame);
        }
        Ok(())
    }
}

impl Frame {
    fn compute(
        &mut self,
        machine: &mut Machine,
        id: IslandId,
        backward: bool,
    ) -> Result<bool, ClusterError> {
        if backward {
            if self.instruction {
                recant_meter::charge(recant_meter::Unit::Emu, 1);
                bstep(machine).map_err(|trap| {
                    ClusterError::Pisa(id, machine.pc.wrapping_sub(delta(machine.br)), trap)
                })?;
            }
            return Ok(self.cursor.is_some());
        }
        let limit = self.action.segment_limit();
        if self.offset == limit {
            if self.action == IslandAction::RunUntilHalt {
                return Err(ClusterError::StepLimit(id));
            }
            return Ok(true);
        }
        self.instruction = self.action.step_segment(id, machine)?;
        Ok(!self.instruction
            || (self.action != IslandAction::RunUntilHalt && self.offset + 1 == limit))
    }
}
