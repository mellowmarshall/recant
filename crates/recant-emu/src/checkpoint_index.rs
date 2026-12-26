//! Forward indexing loops for [`crate::checkpoint`].

use crate::checkpoint::{Checkpoint, CheckpointConfig, CheckpointError};
use crate::code::Code;
use crate::encoding::decode;
use crate::isa::Instr;
use crate::machine::{Machine, Res, Trap};
use crate::step::{run_code_counted, step};
use crate::step_slow::{FastStep, parked_mask, step_decoded};
use crate::trace::step_pc;

fn is_horizon(instr: Instr) -> bool {
    matches!(
        instr,
        Instr::Burn { .. } | Instr::In { .. } | Instr::Out { .. }
    )
}

pub(crate) fn code_has_horizon(code: &Code) -> bool {
    code.entries().iter().any(|e| is_horizon(e.instr))
}

pub(crate) fn push_checkpoint(
    checkpoints: &mut Vec<Checkpoint>,
    max_checkpoints: usize,
    cp: Checkpoint,
) -> Result<(), CheckpointError> {
    if checkpoints.len() >= max_checkpoints {
        return Err(CheckpointError::CheckpointLimitExceeded {
            limit: max_checkpoints,
            cycle: cp.cycle,
        });
    }
    checkpoints.push(cp);
    Ok(())
}

pub(crate) fn index_horizon_free(
    mut m: Machine,
    code: &Code,
    config: CheckpointConfig,
    checkpoints: &mut Vec<Checkpoint>,
) -> Result<(u64, Option<Trap>), CheckpointError> {
    let mut completed = 0u64;
    let mut stop_trap = None;
    while completed < config.max_steps {
        let chunk = config.stride.min(config.max_steps - completed);
        let (res, attempted) = run_code_counted(chunk, Res::Run(m), code);
        match res {
            Res::Run(next_m) => {
                completed += attempted;
                m = next_m;
                push_checkpoint(
                    checkpoints,
                    config.max_checkpoints,
                    Checkpoint {
                        cycle: completed,
                        state: m.clone(),
                        reversible_from_prev: true,
                        is_trapped: false,
                    },
                )?;
            }
            Res::Stop(trap, stopped_m) => {
                let done = attempted.saturating_sub(1);
                completed += done;
                stop_trap = Some(trap);
                if checkpoints.last().is_some_and(|cp| cp.cycle == completed) {
                    if let Some(last) = checkpoints.last_mut() {
                        last.is_trapped = true;
                        last.reversible_from_prev = false;
                    }
                } else {
                    push_checkpoint(
                        checkpoints,
                        config.max_checkpoints,
                        Checkpoint {
                            cycle: completed,
                            state: stopped_m,
                            reversible_from_prev: false,
                            is_trapped: true,
                        },
                    )?;
                }
                break;
            }
        }
    }
    Ok((completed, stop_trap))
}

pub(crate) fn index_stepwise(
    mut m: Machine,
    code: &Code,
    config: CheckpointConfig,
    checkpoints: &mut Vec<Checkpoint>,
) -> Result<(u64, Option<Trap>), CheckpointError> {
    let fast_regs = m.regs.len() == 32 && m.park.len() == 32 && m.regs[0] == 0;
    let entries = code.entries();
    let mut completed = 0u64;
    let mut attempted = 0u64;
    let mut interval_horizon = false;
    let mut stop_trap = None;
    let mut next_cp_cycle = config.stride;

    while completed < config.max_steps {
        let step_res = if fast_regs {
            let at = m.pc;
            match entries.get(at as usize).copied() {
                None => Err(Trap::TPc),
                Some(entry) => {
                    let mut regs = [0u32; 32];
                    regs[1..].copy_from_slice(&m.regs[1..]);
                    let mut park = [0u32; 32];
                    park.copy_from_slice(&m.park);
                    let mut parked = parked_mask(&park);
                    let mut pc = m.pc;
                    let mut br = m.br;
                    let mut s = FastStep {
                        pc: &mut pc,
                        br: &mut br,
                        regs: &mut regs,
                        park: &mut park,
                        parked: &mut parked,
                        mem: &mut m.mem,
                        input: &mut m.input,
                        output: &mut m.output,
                    };
                    let r = step_decoded::<false>(at, entry, &mut s);
                    if r.is_ok() {
                        m.pc = pc;
                        m.br = br;
                        m.regs[1..].copy_from_slice(&regs[1..]);
                        m.park.copy_from_slice(&park);
                        if is_horizon(entry.instr) {
                            interval_horizon = true;
                        }
                    }
                    r
                }
            }
        } else {
            let at = step_pc(&m);
            let instr = m
                .prog
                .get(at as usize)
                .map_or(Instr::Illegal, |&w| decode(w));
            let r = step(&mut m);
            if r.is_ok() && is_horizon(instr) {
                interval_horizon = true;
            }
            r
        };

        attempted += 1;
        match step_res {
            Ok(()) => {
                completed += 1;
                if completed == next_cp_cycle {
                    if let Err(err) = push_checkpoint(
                        checkpoints,
                        config.max_checkpoints,
                        Checkpoint {
                            cycle: completed,
                            state: m.clone(),
                            reversible_from_prev: !interval_horizon,
                            is_trapped: false,
                        },
                    ) {
                        recant_meter::charge(recant_meter::Unit::Emu, attempted);
                        return Err(err);
                    }
                    interval_horizon = false;
                    next_cp_cycle = next_cp_cycle.saturating_add(config.stride);
                }
            }
            Err(trap) => {
                stop_trap = Some(trap);
                break;
            }
        }
    }

    recant_meter::charge(recant_meter::Unit::Emu, attempted);

    if let Some(last) = checkpoints.last_mut()
        && last.cycle == completed
    {
        if stop_trap.is_some() {
            last.is_trapped = true;
            last.reversible_from_prev = false;
        }
    } else {
        push_checkpoint(
            checkpoints,
            config.max_checkpoints,
            Checkpoint {
                cycle: completed,
                state: m,
                reversible_from_prev: !interval_horizon && stop_trap.is_none(),
                is_trapped: stop_trap.is_some(),
            },
        )?;
    }

    Ok((completed, stop_trap))
}
