use super::{LoweredSpatialPisa, SpatialBackendError};
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use recant_mir::spatial::{ChannelId, Execution, SpatialState};
use std::collections::BTreeMap;

/// An emulator witness. The forward machine remains available for checking
/// raw slots even after a verified backward traversal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpatialRun {
    /// MIR projection and the words observed at each pop.
    pub execution: Execution,
    /// The stopped PISA-T machine at HALT.
    pub machine: Machine,
    /// Successful forward steps, excluding the HALT attempt.
    pub forward_steps: usize,
    /// Successful backward steps, zero for a forward-only run.
    pub backward_steps: usize,
    /// Entry image recovered by bstep, with DIR switched back to forward.
    pub restored: Option<Machine>,
}

impl LoweredSpatialPisa {
    fn entry(&self, initial: &SpatialState) -> Machine {
        let mut m = Machine::new(self.words.clone(), 32, self.memory.words);
        for (id, range) in &self.memory.regions {
            m.mem[range.clone()].copy_from_slice(&initial.registers[id]);
        }
        for (id, slots) in &self.memory.channels {
            for (addr, &word) in slots.clone().zip(&initial.channels[id]) {
                m.mem[addr] = word;
            }
        }
        m
    }

    fn project(
        &self,
        m: &Machine,
        transfers: BTreeMap<ChannelId, Vec<u32>>,
    ) -> Result<Execution, SpatialBackendError> {
        if m.regs != [0; 32]
            || m.park != [0; 32]
            || m.br != 0
            || m.dir != Dir::Forward
            || !m.output.is_empty()
        {
            return Err(SpatialBackendError::MachineMismatch);
        }
        let mut state = SpatialState::default();
        for (&id, range) in &self.memory.regions {
            state.registers.insert(id, m.mem[range.clone()].to_vec());
        }
        for (&id, slots) in &self.memory.channels {
            let ring = self.rings[&id];
            let word = |offset| m.mem[ring.slot(slots, offset)];
            if (ring.len..slots.len()).any(|i| word(i) != 0) {
                return Err(SpatialBackendError::MachineMismatch);
            }
            state.channels.insert(id, (0..ring.len).map(word).collect());
        }
        let committed = self
            .memory
            .receipts
            .iter()
            .map(|(&id, range)| (id, m.mem[range.clone()].to_vec()))
            .collect();
        Ok(Execution {
            state,
            transfers,
            committed,
            schedule: self.schedule.clone(),
        })
    }

    fn execute(
        &self,
        initial: &SpatialState,
        reverse: bool,
    ) -> Result<SpatialRun, SpatialBackendError> {
        let mut machine = self.entry(initial);
        let mut transfers = BTreeMap::<_, Vec<_>>::new();
        let mut pops = self.pops.iter().peekable();
        let mut forward_steps = 0;
        for pc in 0..self.words.len() {
            if machine.pc as usize != pc {
                return Err(SpatialBackendError::MachineMismatch);
            }
            if let Some(pop) = pops.next_if(|pop| pop.pc == pc) {
                transfers
                    .entry(pop.channel)
                    .or_default()
                    .push(machine.mem[pop.addr]);
            }
            recant_meter::charge(recant_meter::Unit::Emu, 1);
            match fstep(&mut machine) {
                Ok(()) => forward_steps += 1,
                Err(Trap::THalt) if pc + 1 == self.words.len() => break,
                Err(trap) => {
                    return Err(SpatialBackendError::Trap {
                        pc: machine.pc,
                        trap,
                    });
                }
            }
        }
        if forward_steps + 1 != self.words.len() || pops.next().is_some() {
            return Err(SpatialBackendError::MachineMismatch);
        }
        let execution = self.project(&machine, transfers)?;
        let mut result = SpatialRun {
            execution,
            machine,
            forward_steps,
            backward_steps: 0,
            restored: None,
        };
        if reverse {
            let mut restored = result.machine.with_dir(Dir::Backward);
            for _ in 0..forward_steps {
                recant_meter::charge(recant_meter::Unit::Emu, 1);
                bstep(&mut restored).map_err(|trap| SpatialBackendError::Trap {
                    pc: restored.pc.wrapping_sub(1),
                    trap,
                })?;
                result.backward_steps += 1;
            }
            restored.dir = restored.dir.flip();
            if restored != self.entry(initial) {
                return Err(SpatialBackendError::MachineMismatch);
            }
            result.restored = Some(restored);
        }
        Ok(result)
    }
}

/// Execute the assembled words up to HALT, including on-machine guards.
pub fn run_lowered_forward(
    lowered: &LoweredSpatialPisa,
    initial: &SpatialState,
) -> Result<SpatialRun, SpatialBackendError> {
    lowered.for_input(initial)?.execute(initial, false)
}

/// Verify whole-machine equality after exactly one bstep per successful
/// fstep. The spatial horizon forbids this even though the physical move
/// into a retained receipt is reversible.
pub fn run_lowered_roundtrip(
    lowered: &LoweredSpatialPisa,
    initial: &SpatialState,
) -> Result<SpatialRun, SpatialBackendError> {
    if let Some(&id) = lowered.memory.receipts.keys().next() {
        return Err(SpatialBackendError::IrreversibleCommit(id));
    }
    lowered.for_input(initial)?.execute(initial, true)
}
