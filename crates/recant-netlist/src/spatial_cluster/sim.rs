use super::*;
use crate::adiabatic_prop::eval_cell_dual_rail;
use crate::adiabatic_sim::DualRailVal as Rail;
use recant_mir::spatial::{Execution, SpatialState};

const SPACER: Rail = Rail {
    q: false,
    qb: false,
};
const ZERO: Rail = Rail::from_bool(false);
type Word = [Rail; 32];

/// One active physical rail pair. Indices start at zero, LSB first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultSite {
    /// Region, register, bit.
    Island(RegionId, usize, usize),
    /// Channel, physical slot, bit.
    Bridge(ChannelId, usize, usize),
}

fn decode(word: &[Rail]) -> u32 {
    word.iter()
        .enumerate()
        .fold(0, |v, (i, b)| v | (u32::from(b.q) << i))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ring {
    pub slots: Vec<Vec<Rail>>,
    pub head: usize,
    pub tail: usize,
    pub count: usize,
}

impl Ring {
    fn occupied(&self, slot: usize) -> bool {
        (slot + self.slots.len() - self.head) % self.slots.len() < self.count
    }

    fn clock(&mut self, port: Port, slot: usize, word: &mut Word) -> Result<()> {
        let n = self.slots.len();
        let expected = match port {
            Port::Send => self.tail,
            Port::Unrecv => (self.head + n - 1) % n,
            Port::Recv | Port::Commit => self.head,
            Port::Unsend => (self.tail + n - 1) % n,
        };
        if slot != expected || self.occupied(slot) == port.pushes() {
            return Err(Error::Bridge("credit or slot mismatch"));
        }
        let rails = &mut self.slots[slot];
        if port.pushes() {
            let width = rails.len();
            rails.copy_from_slice(&word[..width]);
            word.fill(ZERO);
            self.count += 1;
        } else {
            word[..rails.len()].copy_from_slice(rails);
            rails.fill(SPACER);
            self.count -= 1;
        }
        match port {
            Port::Send => self.tail = (slot + 1) % n,
            Port::Unrecv => self.head = slot,
            Port::Recv | Port::Commit => self.head = (slot + 1) % n,
            Port::Unsend => self.tail = slot,
        }
        Ok(())
    }
}

/// Edge-by-edge simulation. The only stored data are actual rail pairs.
/// Vacant slots and inactive pipeline stages are discharged to spacer.
pub struct ClusterSim<'a> {
    pub(super) cluster: &'a SpatialCluster,
    pub(super) registers: BTreeMap<RegionId, Vec<Word>>,
    pub(super) rings: BTreeMap<ChannelId, Ring>,
    pub(super) pc: usize,
    pub(super) stage: usize,
    backward: bool,
    wires: Vec<Rail>,
    lock: Option<ChannelId>,
    cycles: usize,
}

impl<'a> ClusterSim<'a> {
    /// Sample the reset ports. The emitted cluster starts with empty channels.
    pub fn new(cluster: &'a SpatialCluster, initial: &SpatialState) -> Result<Self> {
        if initial.registers.keys().ne(cluster.islands.keys())
            || initial.channels.keys().ne(cluster.links.keys())
            || initial.channels.values().any(|q| !q.is_empty())
        {
            return Err(Error::Mir(SpatialError::StateShape));
        }
        let mut registers = BTreeMap::new();
        for (&id, words) in &initial.registers {
            if words.len() != cluster.islands[&id].local_words {
                return Err(Error::Mir(SpatialError::RegisterCount(id)));
            }
            registers.insert(
                id,
                words
                    .iter()
                    .map(|w| std::array::from_fn(|i| Rail::from_bool(w >> i & 1 != 0)))
                    .collect(),
            );
        }
        let rings = cluster
            .links
            .iter()
            .map(|(&id, link)| {
                (
                    id,
                    Ring {
                        slots: vec![vec![SPACER; link.spec.word_bits]; link.spec.capacity],
                        head: 0,
                        tail: 0,
                        count: 0,
                    },
                )
            })
            .collect();
        Ok(Self {
            cluster,
            registers,
            rings,
            pc: 0,
            stage: 0,
            backward: false,
            wires: Vec::new(),
            lock: None,
            cycles: 0,
        })
    }

    /// First channel to cross the horizon, if any.
    pub fn locked(&self) -> Option<ChannelId> {
        self.lock
    }

    /// Arbitration edges executed since reset.
    pub fn cycles(&self) -> usize {
        self.cycles
    }

    /// Compare all state, including both rails, pointers and discharged slots.
    pub fn restored(&self, initial: &SpatialState) -> Result<bool> {
        let reset = Self::new(self.cluster, initial)?;
        Ok(self.pc == 0
            && self.stage == 0
            && self.wires.is_empty()
            && self.lock.is_none()
            && self.registers == reset.registers
            && self.rings == reset.rings)
    }

    /// Force a physical pair on an active port. The next check or edge
    /// observes the stored fault before any state can advance.
    pub fn inject(&mut self, site: FaultSite, t: bool, f: bool) -> Result<()> {
        let rail = match site {
            FaultSite::Island(id, reg, bit) => self
                .registers
                .get_mut(&id)
                .and_then(|words| words.get_mut(reg))
                .and_then(|w| w.get_mut(bit)),
            FaultSite::Bridge(id, slot, bit) => self
                .rings
                .get_mut(&id)
                .filter(|r| slot < r.slots.len() && r.occupied(slot))
                .and_then(|r| r.slots[slot].get_mut(bit)),
        }
        .ok_or(Error::Inactive)?;
        *rail = Rail { q: t, qb: f };
        Ok(())
    }

    /// Audit every latch, including the complement and idle-slot invariant.
    pub fn check(&self) -> Result<()> {
        for (&id, regs) in &self.registers {
            for (reg, word) in regs.iter().enumerate() {
                for (bit, b) in word.iter().enumerate() {
                    if !b.is_valid() {
                        return Err(Error::Rail(FaultSite::Island(id, reg, bit), b.q, b.qb));
                    }
                }
            }
        }
        for (&id, ring) in &self.rings {
            let n = ring.slots.len();
            if ring.count > n || (ring.head + ring.count) % n != ring.tail {
                return Err(Error::Bridge("invalid ring pointers"));
            }
            for (slot, rails) in ring.slots.iter().enumerate() {
                for (bit, &b) in rails.iter().enumerate() {
                    let valid = if ring.occupied(slot) {
                        b.is_valid()
                    } else {
                        b == SPACER
                    };
                    if !valid {
                        return Err(Error::Rail(FaultSite::Bridge(id, slot, bit), b.q, b.qb));
                    }
                }
            }
        }
        Ok(())
    }

    /// Decode the register and FIFO ports after validating the rails.
    pub fn state(&self) -> Result<SpatialState> {
        self.check()?;
        Ok(SpatialState {
            registers: self
                .registers
                .iter()
                .map(|(&id, regs)| (id, regs.iter().map(|w| decode(w)).collect()))
                .collect(),
            channels: self
                .rings
                .iter()
                .map(|(&id, r)| {
                    (
                        id,
                        (0..r.count)
                            .map(|i| decode(&r.slots[(r.head + i) % r.slots.len()]))
                            .collect(),
                    )
                })
                .collect(),
        })
    }

    /// Advance one clock. False means the requested boundary is reached.
    /// A direction change during computation takes effect at retirement.
    pub fn tick(&mut self, reverse: bool) -> Result<bool> {
        self.edge(reverse, None)
    }

    /// Execute to a boundary, logging the retired operations of this traversal.
    pub fn run(&mut self, reverse: bool) -> Result<Execution> {
        let mut log = Execution {
            state: SpatialState::default(),
            transfers: BTreeMap::new(),
            committed: BTreeMap::new(),
            schedule: Vec::new(),
        };
        while self.edge(reverse, Some(&mut log))? {}
        log.state = self.state()?;
        Ok(log)
    }

    fn edge(&mut self, reverse: bool, mut log: Option<&mut Execution>) -> Result<bool> {
        self.check()?;
        let back = if self.stage == 0 {
            reverse
        } else {
            self.backward
        };
        if back && let Some(id) = self.lock {
            return Err(Error::Locked(id));
        }
        if (back && self.pc == 0) || (!back && self.pc == self.cluster.steps.len()) {
            return Ok(false);
        }
        let i = self.pc - usize::from(back);
        let step = &self.cluster.steps[i];
        let owner = step.owner;
        let action = if back {
            step.backward
                .as_ref()
                .ok_or(Error::Bridge("missing inverse"))?
        } else {
            &step.forward
        };
        let regs = self
            .registers
            .get_mut(&owner)
            .ok_or(Error::Mir(SpatialError::StateShape))?;
        match action {
            Action::Compute { regs: indices, net } => {
                if self.stage == 0 {
                    self.wires.resize(net.wires.len(), SPACER);
                    for (j, w) in net.inputs.iter().enumerate() {
                        self.wires[w.0] = regs[indices[j / 32]][j % 32];
                    }
                    for &(w, val) in &net.const_wires {
                        self.wires[w.0] = Rail::from_bool(val);
                    }
                }
                if self.stage < net.metrics.stage_depth {
                    let stage = &net.stages[self.stage + 1];
                    let mut inputs = [ZERO; 3];
                    for cell in &stage.cells {
                        for (k, w) in cell.inputs.iter().enumerate() {
                            inputs[k] = self.wires[w.0];
                            inputs[k].decode(*w).map_err(Error::Gate)?;
                        }
                        let outputs = eval_cell_dual_rail(cell, &inputs).map_err(Error::Gate)?;
                        self.wires[cell.outputs[0].0] = outputs[0];
                    }
                    for cell in &net.stages[self.stage].cells {
                        self.wires[cell.outputs[0].0] = SPACER;
                    }
                    self.backward = back;
                    self.stage += 1;
                    self.cycles += 1;
                    return Ok(true);
                }
                for (j, w) in net.outputs.iter().enumerate() {
                    self.wires[w.0].decode(*w).map_err(Error::Gate)?;
                    regs[indices[j / 32]][j % 32] = self.wires[w.0];
                }
                self.wires.clear();
            }
            Action::Move {
                channel,
                slot,
                reg,
                port,
            } => {
                let mut external = [ZERO; 32];
                let word = match *reg {
                    Some(r) => &mut regs[r],
                    None => &mut external,
                };
                let ring = self
                    .rings
                    .get_mut(channel)
                    .ok_or(Error::Mir(SpatialError::StateShape))?;
                if port.pushes() && word[ring.slots[0].len()..].iter().any(|b| b.q) {
                    return Err(Error::Mir(SpatialError::WordTooWide(
                        *channel,
                        decode(word),
                    )));
                }
                if !port.pushes()
                    && let Some(r) = reg
                    && word.iter().any(|b| b.q)
                {
                    return Err(Error::Mir(SpatialError::NonZeroTarget(owner, *r)));
                }
                ring.clock(*port, *slot, word)?;
                if *port == Port::Commit {
                    self.lock.get_or_insert(*channel);
                }
                if !port.pushes()
                    && let Some(log) = log.as_mut()
                {
                    log.transfers
                        .entry(*channel)
                        .or_default()
                        .push(decode(word));
                    if *port == Port::Commit {
                        log.committed
                            .entry(*channel)
                            .or_default()
                            .push(decode(word));
                    }
                }
            }
        }
        if let Some(log) = log {
            log.schedule.push(owner);
        }
        self.stage = 0;
        self.pc = if back { i } else { i + 1 };
        self.cycles += 1;
        self.check()?;
        Ok(true)
    }
}
