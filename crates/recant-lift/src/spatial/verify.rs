use super::{Island, LiftError as Error, LiftedPipeline};
use recant_mir::interp::{State, run_state};
use recant_mir::ir::Dir;
use recant_mir::spatial::{
    Execution, SchedulePolicy, SpatialState, exec_backward, verify_schedule_invariance,
};
use std::collections::BTreeMap;

/// Differential evidence for one complete traversal.
#[derive(Clone, Debug)]
pub struct Witness {
    /// Input image for replay on another executor.
    pub initial: SpatialState,
    /// Checked round-robin execution, including every transfer.
    pub forward: Execution,
    /// Inverse trace under a different issue policy.
    pub backward: Execution,
    /// External results in declaration, firing and result order.
    pub outputs: Vec<u32>,
}

impl LiftedPipeline {
    /// Load just the external arguments. Reject values outside the original ABI.
    pub fn initial(&self, args: &[u32]) -> Result<SpatialState, Error> {
        let mut state = SpatialState::zeroed(&self.program.topology)?;
        let mut words = args.iter();
        for (region, island) in self.program.topology.regions.iter().zip(&self.islands) {
            let regs = state.registers.get_mut(&region.id).ok_or(Error::Inputs)?;
            for f in 0..island.firings {
                for (i, port) in island.inputs.iter().enumerate() {
                    if port.is_none() {
                        let &word = words.next().ok_or(Error::Inputs)?;
                        if word & !crate::ops::mask(island.lifted.inputs[i]) != 0 {
                            return Err(Error::Inputs);
                        }
                        regs[f * island.frame_words + i] = word;
                    }
                }
            }
        }
        if words.next().is_some() {
            return Err(Error::Inputs);
        }
        Ok(state)
    }

    /// Call the original native functions in dependency order, independently
    /// of the spatial scheduler. Compare each scalar lift in both directions,
    /// every transferred token and every register, including zero scratch.
    pub fn verify(
        &self,
        args: &[u32],
        native: impl Fn(&str, &[u32]) -> Option<Vec<u32>>,
    ) -> Result<Witness, Error> {
        let initial = self.initial(args)?;
        let mut expected = initial.clone();
        let mut transfers = BTreeMap::new();
        let mut read = vec![0; self.program.topology.channels.len()];
        for &id in &self.order {
            let island = &self.islands[id.0 as usize];
            let regs = expected.registers.get_mut(&id).ok_or(Error::Mismatch)?;
            let checked = island.lifted.checked().map_err(|_| Error::Mismatch)?;
            for f in 0..island.firings {
                let base = f * island.frame_words;
                let frame = &mut regs[base..base + island.frame_words];
                for (i, port) in island.inputs.iter().enumerate() {
                    if let Some(ch) = port {
                        let cursor = &mut read[ch.0 as usize];
                        let stream: &Vec<u32> = transfers.get(ch).ok_or(Error::Mismatch)?;
                        frame[i] = *stream.get(*cursor).ok_or(Error::Mismatch)?;
                        *cursor += 1;
                    }
                }
                let input = &frame[..island.inputs.len()];
                let result = native(&island.function, input)
                    .ok_or_else(|| Error::Reference(island.function.clone()))?;
                check_scalar(island, &checked, input, &result)?;
                for ((&slot, port), word) in island
                    .lifted
                    .outputs
                    .iter()
                    .zip(&island.outputs)
                    .zip(result)
                {
                    if let Some(ch) = port {
                        transfers.entry(*ch).or_default().push(word);
                    } else {
                        frame[slot] = word;
                    }
                }
            }
        }
        let forward = verify_schedule_invariance(&self.program, &initial)?;
        if forward.state != expected
            || forward.transfers != transfers
            || !forward.committed.is_empty()
            || forward.schedule != self.schedule
        {
            return Err(Error::Mismatch);
        }
        let backward = exec_backward(&self.program, &forward.state, SchedulePolicy::ClockDriven)?;
        if backward.state != initial || !backward.committed.is_empty() {
            return Err(Error::Mismatch);
        }
        let mut outputs = Vec::new();
        for (region, island) in self.program.topology.regions.iter().zip(&self.islands) {
            let regs = &forward.state.registers[&region.id];
            for f in 0..island.firings {
                for (&slot, port) in island.lifted.outputs.iter().zip(&island.outputs) {
                    if port.is_none() {
                        outputs.push(regs[f * island.frame_words + slot]);
                    }
                }
            }
        }
        Ok(Witness {
            initial,
            forward,
            backward,
            outputs,
        })
    }
}

fn check_scalar(
    island: &Island,
    checked: &recant_mir::wf::Checked<'_>,
    args: &[u32],
    result: &[u32],
) -> Result<(), Error> {
    let fail = || Error::Reference(island.function.clone());
    let lift = &island.lifted;
    if result.len() != lift.outputs.len() {
        return Err(fail());
    }
    let entry = State::flat(lift.module.vars.len(), &lift.store(args)).ok_or_else(fail)?;
    let mut expected = entry.clone();
    for (&slot, &word) in lift.outputs.iter().zip(result) {
        expected.vars[slot].w = word;
    }
    let run = |dir, state| run_state(checked, dir, crate::FUEL, 0, state).map_err(|_| fail());
    let end = run(Dir::Forward, entry.clone())?;
    if end != expected || run(Dir::Backward, end)? != entry {
        return Err(fail());
    }
    Ok(())
}
