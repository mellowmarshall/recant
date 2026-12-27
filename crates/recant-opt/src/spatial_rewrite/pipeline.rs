use super::{Contraction, Error, SpatialOptConfig, coalesce, relay, simplify, verify};
use crate::spatial_mir_opt::{OptimizedSpatialProgram, RewriteProof};
use recant_mir::spatial::{
    ChannelId, SchedulePolicy, SpatialProgram, SpatialState, exec_forward, wf,
};
use std::collections::BTreeMap;

/// The selected program, input projection, rewrite ledger and execution proof.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialRewrite {
    /// Placed traces and bounded FIFO depths.
    pub placement: OptimizedSpatialProgram,
    /// Input with the eliminated zero-state relays removed.
    pub initial: SpatialState,
    /// Operations eliminated before contracting relays.
    pub simplified: usize,
    /// Shortcuts in application order.
    pub contractions: Vec<Contraction>,
    /// Framed streams keyed by surviving channel ID, with original lane widths.
    pub frames: BTreeMap<ChannelId, u16>,
    /// Four forward schedules crossed with four inverse schedules.
    pub proof: RewriteProof,
}

/// Rewrite a finite batch and check the result against its original execution.
/// A missing initial state denotes zero registers and empty FIFOs. Validate
/// first so simplification cannot conceal register or word-width errors.
pub fn rewrite_spatial_program(
    original: &SpatialProgram,
    mut config: SpatialOptConfig,
) -> Result<SpatialRewrite, Error> {
    wf::check(original)?;
    let initial = match config.initial.take() {
        Some(state) => state,
        None => SpatialState::zeroed(&original.topology)?,
    };
    exec_forward(original, &initial, SchedulePolicy::RoundRobin)?;
    let mut p = original.clone();
    let simplified = p.regions.iter_mut().map(|r| simplify(&mut r.ops)).sum();
    let mut projected = initial.clone();
    let contractions = relay::contract(&mut p, &mut projected);
    config.initial = Some(projected.clone());
    let mut frames = BTreeMap::new();
    let placement = coalesce::place(&mut p, &config, &mut frames)?;
    let optimized = &placement.optimized;
    wf::check(optimized)?;
    let proof = verify::prove(
        original,
        &initial,
        optimized,
        &projected,
        &contractions,
        &frames,
    )?;
    Ok(SpatialRewrite {
        placement,
        initial: projected,
        simplified,
        contractions,
        frames,
        proof,
    })
}
