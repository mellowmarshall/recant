//! Replay only the input assignment. No symbolic stop, RAM endpoint or
//! cursor calculation participates in the concrete divergence check.

use super::{Obligation, Translation};
use crate::cert::Cex;
use crate::model::Val;
use crate::spatial_prog::{encode::Tokens, replay::initial_state};
use recant_backend::spatial::{
    LoweredSpatialPisa, SpatialBackendError, SpatialRun, run_lowered_forward, run_lowered_roundtrip,
};
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use recant_mir::spatial::{
    SchedulePolicy::RoundRobin, SpatialError, SpatialState, exec_backward, exec_forward,
};
use std::collections::BTreeMap;

fn input(t: &Translation<'_>, tokens: &Tokens, model: &Cex) -> Result<SpatialState, String> {
    let mut registers = Vec::new();
    let mut fifo = BTreeMap::new();
    for (name, value) in model.iter() {
        if name.starts_with("fifo_init_") {
            let Val::Bv(bits) = value else {
                return Err("non-word FIFO input".into());
            };
            let word = u32::try_from(*bits).map_err(|_| "FIFO input exceeds BV32")?;
            if fifo.insert(name, word).is_some() {
                return Err("duplicate FIFO input".into());
            }
        } else {
            registers.push((name.clone(), *value));
        }
    }
    let mut state = initial_state(t.source, &Cex::new(registers), &[])?;
    for (id, names) in tokens {
        let q = state.channels.get_mut(id).ok_or("unknown FIFO input")?;
        for name in names {
            q.push_back(fifo.remove(name).ok_or("missing FIFO input")?);
        }
    }
    if !fifo.is_empty() {
        return Err("extra FIFO input".into());
    }
    Ok(state)
}

fn entry(image: &LoweredSpatialPisa, initial: &SpatialState) -> Machine {
    let map = image.memory();
    let mut entry = Machine::new(image.words.clone(), 32, map.words);
    for (id, range) in &map.regions {
        entry.mem[range.clone()].copy_from_slice(&initial.registers[id]);
    }
    for (id, range) in &map.channels {
        for (slot, &word) in range.clone().zip(&initial.channels[id]) {
            entry.mem[slot] = word;
        }
    }
    entry
}

/// The backend refuses to project dirty scratch or a nonzero spare slot.
/// Demand the offending physical word at final HALT before accepting it.
fn dirty(t: &Translation<'_>, initial: &SpatialState, expected: &SpatialState) -> bool {
    let mut machine = entry(&t.image, initial);
    for pc in 0..t.image.words.len() {
        recant_meter::charge(recant_meter::Unit::Emu, 1);
        match fstep(&mut machine) {
            Ok(()) => continue,
            Err(Trap::THalt) if pc + 1 == t.image.words.len() => {
                return machine.regs != [0; 32]
                    || machine.park != [0; 32]
                    || machine.br != 0
                    || !machine.output.is_empty()
                    || t.image.memory().channels.iter().any(|(id, slots)| {
                        let want = &expected.channels[id];
                        let n = slots.len();
                        !(0..n).any(|head| {
                            let word = |i: usize| machine.mem[slots.start + (head + i) % n];
                            (0..want.len()).all(|i| word(i) == want[i])
                                && (want.len()..n).all(|i| word(i) == 0)
                        })
                    });
            }
            _ => return false,
        }
    }
    false
}

/// Reuse the backend's live fstep witness, then fetch the specified
/// backward words and independently check the entire restored image.
fn undo(run: &SpatialRun, image: &LoweredSpatialPisa, initial: &SpatialState) -> bool {
    let entry = entry(image, initial);
    let mut machine = run.machine.with_dir(Dir::Backward);
    machine.prog = entry.prog.clone();
    for _ in 0..run.forward_steps {
        recant_meter::charge(recant_meter::Unit::Emu, 1);
        if bstep(&mut machine).is_err() {
            return false;
        }
    }
    machine.dir = Dir::Forward;
    machine == entry
}

pub(super) fn verify(
    t: &Translation<'_>,
    obligation: Obligation,
    backward: &LoweredSpatialPisa,
    bypass: bool,
    tokens: &Tokens,
    model: &Cex,
) -> Result<(), String> {
    let initial = input(t, tokens, model)?;
    let mir = exec_forward(t.source, &initial, RoundRobin);
    let pisa = run_lowered_forward(&t.image, &initial);
    let mismatch = match (obligation, mir, pisa) {
        (
            Obligation::NullGuards,
            Err(SpatialError::WordTooWide(..) | SpatialError::NonZeroTarget(..)),
            Ok(run),
        ) => run.forward_steps + 1 == t.image.words.len(),
        (
            Obligation::Forward,
            Ok(_),
            Err(SpatialBackendError::Trap {
                trap: Trap::TNull, ..
            }),
        ) => true,
        (Obligation::Forward, Ok(reference), Err(SpatialBackendError::MachineMismatch)) => {
            dirty(t, &initial, &reference.state)
        }
        (Obligation::Forward, Ok(reference), Ok(run)) => {
            let changed = reference.state != run.execution.state
                || reference.committed != run.execution.committed;
            changed && (!reference.committed.is_empty() || undo(&run, backward, &initial))
        }
        (Obligation::Backward, Ok(reference), Ok(run))
            if reference.state == run.execution.state
                && reference.committed == run.execution.committed =>
        {
            match exec_backward(t.source, &reference.state, RoundRobin) {
                Ok(back) => back.state == initial && !undo(&run, backward, &initial),
                Err(SpatialError::IrreversibleCommit(_)) => {
                    bypass
                        && matches!(
                            run_lowered_roundtrip(&t.image, &initial),
                            Err(SpatialBackendError::IrreversibleCommit(_))
                        )
                        && undo(&run, backward, &initial)
                }
                _ => false,
            }
        }
        _ => false,
    };
    if !mismatch {
        return Err(format!(
            "MIR and emulator did not reproduce {obligation:?} divergence"
        ));
    }
    Ok(())
}
