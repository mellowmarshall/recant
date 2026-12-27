use super::report::{Comparison, Metrics};
use super::{LoweredSpatialPisa, SpatialBackendError, run_lowered_forward, run_lowered_roundtrip};
use crate::spatial;
use recant_mir::spatial::{
    Execution, SchedulePolicy, SpatialProgram, SpatialState, exec_backward, exec_forward,
};

fn measure(
    image: &LoweredSpatialPisa,
    initial: &SpatialState,
    expected: &Execution,
) -> Result<Metrics, SpatialBackendError> {
    let image = image.for_input(initial)?;
    let run = if let Some(&id) = expected.committed.keys().next() {
        let forward = run_lowered_forward(&image, initial)?;
        if run_lowered_roundtrip(&image, initial)
            != Err(SpatialBackendError::IrreversibleCommit(id))
        {
            return Err(SpatialBackendError::MachineMismatch);
        }
        forward
    } else {
        let both = run_lowered_roundtrip(&image, initial)?;
        if both.restored.is_none() || both.backward_steps != both.forward_steps {
            return Err(SpatialBackendError::MachineMismatch);
        }
        both
    };
    if run.execution != *expected {
        return Err(SpatialBackendError::MachineMismatch);
    }
    Ok(Metrics {
        instructions: image.instruction_count(),
        fstep: run.forward_steps,
        bstep: run.backward_steps,
        ram_words: image.memory().words,
    })
}

/// Compare both binaries with MIR, including the schedule, FIFO transfers,
/// residual state and receipts. Each reversible image must recover its own
/// complete entry machine. Committed images must refuse the same channel.
pub fn verify(
    network: &str,
    program: &SpatialProgram,
    initial: &SpatialState,
    policy: SchedulePolicy,
) -> Result<Comparison, SpatialBackendError> {
    let expected = exec_forward(program, initial, policy)?;
    if expected.committed.is_empty()
        && exec_backward(program, &expected.state, policy)?.state != *initial
    {
        return Err(SpatialBackendError::MachineMismatch);
    }
    let before = measure(
        &spatial::lower_spatial_to_pisa(program, policy)?,
        initial,
        &expected,
    )?;
    let after = measure(
        &super::lower_spatial_to_pisa(program, policy)?,
        initial,
        &expected,
    )?;
    Ok(Comparison {
        network: network.into(),
        policy,
        restored: expected.committed.is_empty(),
        before,
        after,
    })
}
