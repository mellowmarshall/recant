#![doc = "Replay a complete solver model with the independent MIR executor."]

use super::{SchedulePolicy, encode::input_name};
use crate::cert::Cex;
use crate::model::Val;
use recant_mir::spatial::{
    Execution, RegionId, SchedulePolicy as MirPolicy, SpatialError, SpatialProgram, SpatialState,
    exec_forward, wf,
};
use std::collections::BTreeMap;

/// Decode all BV32 inputs by name. Reject missing, extra, duplicate or
/// ill-typed entries and any violation of the caller's zero mask.
pub fn initial_state(
    program: &SpatialProgram,
    model: &Cex,
    zero_mask: &[(RegionId, usize)],
) -> Result<SpatialState, String> {
    wf::check(program).map_err(|e| e.to_string())?;
    let count = program
        .topology
        .regions
        .iter()
        .try_fold(0usize, |total, r| total.checked_add(r.local_words));
    if count != Some(model.len()) {
        return Err("counterexample register count mismatch".into());
    }
    let mut initial = SpatialState::zeroed(&program.topology).map_err(|e| e.to_string())?;
    let mut values = BTreeMap::new();
    for (name, val) in model.iter() {
        let Val::Bv(value) = val else {
            return Err(format!("expected BV32 for {name}"));
        };
        let word = u32::try_from(*value).map_err(|_| format!("out of range for BV32: {name}"))?;
        if values.insert(name, word).is_some() {
            return Err(format!("duplicate input {name}"));
        }
    }
    for (&id, regs) in &mut initial.registers {
        for (idx, reg) in regs.iter_mut().enumerate() {
            let name = input_name(id, idx);
            *reg = values
                .remove(&name)
                .ok_or_else(|| format!("missing input {name}"))?;
        }
    }
    if !values.is_empty() {
        return Err("unexpected input in spatial model".into());
    }
    for &(id, idx) in zero_mask {
        if initial.registers.get(&id).and_then(|regs| regs.get(idx)) != Some(&0) {
            return Err(format!("invalid zero mask assignment {id:?}[{idx}]"));
        }
    }
    Ok(initial)
}

type Run<'a> = (&'a SpatialProgram, SchedulePolicy);

/// MIR can reverse declaration order and prioritize consumers. Its public
/// policies have no channel-ID priority. For that order require independent
/// confirmation under MIR round robin, using the same SPSC token streams.
fn run((program, policy): Run<'_>, initial: &SpatialState) -> Result<Execution, SpatialError> {
    use SchedulePolicy::*;
    match policy {
        ReverseRoundRobin => {
            let mut reversed = program.clone();
            reversed.regions.reverse();
            exec_forward(&reversed, initial, MirPolicy::RoundRobin)
        }
        DrainConsumerFirst => exec_forward(program, initial, MirPolicy::ConsumerFirst),
        RoundRobin | HighestChannelFirst => exec_forward(program, initial, MirPolicy::RoundRobin),
    }
}

fn guard_failure(error: &SpatialError) -> bool {
    matches!(
        error,
        SpatialError::NonZeroTarget(..) | SpatialError::WordTooWide(..)
    )
}

pub(super) fn compare(
    left: Run<'_>,
    right: Run<'_>,
    model: &Cex,
    zero_mask: &[(RegionId, usize)],
) -> Result<(), String> {
    let initial = initial_state(left.0, model, zero_mask)?;
    match (run(left, &initial), run(right, &initial)) {
        (Ok(a), Ok(b)) if a.state != b.state || a.committed != b.committed => Ok(()),
        (Ok(_), Err(e)) | (Err(e), Ok(_)) if guard_failure(&e) => Ok(()),
        _ => Err("MIR did not confirm the spatial counterexample".into()),
    }
}

pub(super) fn roundtrip(
    forward: Run<'_>,
    inverse: Run<'_>,
    model: &Cex,
    zero_mask: &[(RegionId, usize)],
) -> Result<(), String> {
    let initial = initial_state(forward.0, model, zero_mask)?;
    let end = run(forward, &initial).map_err(|e| format!("forward replay failed: {e}"))?;
    match run(inverse, &end.state) {
        Ok(back) if back.state != initial => Ok(()),
        Err(e) if guard_failure(&e) => Ok(()),
        _ => Err("MIR did not confirm the roundtrip counterexample".into()),
    }
}
