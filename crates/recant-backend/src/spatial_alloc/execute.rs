use super::{AllocError, AllocatedSpatialPisa, Home, emit::Block, verify_static};
use crate::spatial::SpatialBackendError;
use recant_emu::encoding::encode;
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use recant_mir::spatial::{ChannelId, Execution, RegionId, SpatialError, SpatialState};
use std::collections::BTreeMap;
use std::mem::swap;

#[doc = "Forward projection and measured PISA-T steps. HALT attempts are excluded."]
#[derive(Debug, PartialEq, Eq)]
pub struct AllocatedRun {
    #[doc = "Full MIR state, issue order, popped words and commitment receipts."]
    pub execution: Execution,
    #[doc = "Successful forward steps on all islands."]
    pub forward_steps: usize,
    #[doc = "Successful inverse steps after checking exact machine restoration."]
    pub backward_steps: usize,
    #[doc = "True only for a verified round trip, including a zero-step program."]
    pub restored: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Cluster {
    machines: BTreeMap<RegionId, Machine>,
    ram: Vec<u32>,
}

impl Cluster {
    fn entry(image: &AllocatedSpatialPisa, initial: &SpatialState) -> Result<Self, AllocError> {
        let plan = &image.allocation;
        plan.check_shape(initial)?;
        let mut ram = vec![0; plan.memory.words];
        for (&id, queue) in &initial.channels {
            if image.rings[&id].len != queue.len() {
                return Err(SpatialError::StateShape.into());
            }
            for (addr, &word) in plan.memory.channels[&id].clone().zip(queue) {
                if 32 - word.leading_zeros() > u32::from(image.widths[&id]) {
                    return Err(SpatialError::WordTooWide(id, word).into());
                }
                ram[addr] = word;
            }
        }
        let mut machines = BTreeMap::new();
        for (&id, island) in &plan.islands {
            let words = image.instructions[&id]
                .iter()
                .copied()
                .map(encode)
                .collect();
            let mut machine = Machine::new(words, plan.config.physical_regs, 0);
            for (&home, &value) in island.homes.iter().zip(&initial.registers[&id]) {
                match home {
                    Home::Register(r) => machine.regs[r.index()] = value,
                    Home::Spill(addr) => ram[addr] = value,
                }
            }
            machines.insert(id, machine);
        }
        Ok(Self { machines, ram })
    }

    fn issue(&mut self, block: &Block, dir: Dir) -> Result<usize, AllocError> {
        let machine = self.machines.get_mut(&block.issue.region).unwrap();
        let (start, end) = match dir {
            Dir::Forward => (block.span.start, block.span.end),
            Dir::Backward => (block.span.end, block.span.start),
        };
        if machine.pc as usize != start {
            return Err(AllocError::Mismatch);
        }
        machine.dir = dir;
        swap(&mut machine.mem, &mut self.ram);
        for _ in block.span.clone() {
            recant_meter::charge(recant_meter::Unit::Emu, 1);
            match dir {
                Dir::Forward => fstep(machine),
                Dir::Backward => bstep(machine),
            }
            .map_err(|trap| SpatialBackendError::Trap {
                pc: machine.pc,
                trap,
            })?;
        }
        swap(&mut machine.mem, &mut self.ram);
        if machine.pc as usize != end {
            return Err(AllocError::Mismatch);
        }
        Ok(block.span.len())
    }

    fn project(
        &mut self,
        image: &AllocatedSpatialPisa,
        transfers: BTreeMap<ChannelId, Vec<u32>>,
    ) -> Result<Execution, AllocError> {
        let plan = &image.allocation;
        let mut state = SpatialState::default();
        for (&id, machine) in &mut self.machines {
            recant_meter::charge(recant_meter::Unit::Emu, 1);
            let island = &plan.islands[&id];
            if fstep(machine) != Err(Trap::THalt)
                || machine.pc as usize + 1 != machine.prog.len()
                || machine.regs[..island.first_data].iter().any(|&x| x != 0)
                || machine.park.iter().any(|&x| x != 0)
                || machine.br != 0
                || !machine.output.is_empty()
            {
                return Err(AllocError::Mismatch);
            }
            let values = island
                .homes
                .iter()
                .map(|&home| match home {
                    Home::Register(r) => machine.reg(r),
                    Home::Spill(addr) => self.ram[addr],
                })
                .collect();
            state.registers.insert(id, values);
        }
        if plan.staging && self.ram[0] != 0 {
            return Err(AllocError::Mismatch);
        }
        for (&id, slots) in &plan.memory.channels {
            let ring = image.rings[&id];
            let word = |i| self.ram[ring.slot(slots, i)];
            if (ring.len..slots.len()).any(|i| word(i) != 0) {
                return Err(AllocError::Mismatch);
            }
            state.channels.insert(id, (0..ring.len).map(word).collect());
        }
        let committed = plan
            .memory
            .receipts
            .iter()
            .map(|(&id, range)| (id, self.ram[range.clone()].to_vec()))
            .collect();
        let schedule = image
            .blocks
            .iter()
            .map(|block| block.issue.region)
            .collect();
        Ok(Execution {
            state,
            transfers,
            committed,
            schedule,
        })
    }
}

impl AllocatedSpatialPisa {
    #[doc = "Execute the verified instruction streams through their HALTs."]
    pub fn run_forward(&self, initial: &SpatialState) -> Result<AllocatedRun, AllocError> {
        self.execute(initial, false)
    }

    #[doc = "Reject commitments, otherwise undo every successful step and compare the whole cluster."]
    pub fn run_roundtrip(&self, initial: &SpatialState) -> Result<AllocatedRun, AllocError> {
        self.execute(initial, true)
    }

    fn execute(&self, initial: &SpatialState, reverse: bool) -> Result<AllocatedRun, AllocError> {
        verify_static(self)?;
        if reverse && let Some(&id) = self.allocation.memory.receipts.keys().next() {
            return Err(AllocError::IrreversibleCommit(id));
        }
        let mut cluster = Cluster::entry(self, initial)?;
        let mut transfers = BTreeMap::<_, Vec<_>>::new();
        let mut forward_steps = 0;
        for block in &self.blocks {
            if let Some((id, false)) = block.issue.traffic() {
                transfers
                    .entry(id)
                    .or_default()
                    .push(cluster.ram[block.issue.slot.unwrap()]);
            }
            forward_steps += cluster.issue(block, Dir::Forward)?;
        }
        let execution = cluster.project(self, transfers)?;
        let mut backward_steps = 0;
        if reverse {
            for block in self.blocks.iter().rev() {
                backward_steps += cluster.issue(block, Dir::Backward)?;
            }
            for machine in cluster.machines.values_mut() {
                machine.dir = Dir::Forward;
            }
            if cluster != Cluster::entry(self, initial)? {
                return Err(AllocError::Mismatch);
            }
        }
        Ok(AllocatedRun {
            execution,
            forward_steps,
            backward_steps,
            restored: reverse,
        })
    }
}
