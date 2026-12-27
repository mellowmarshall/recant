#![doc = "Execute a finite MIR network and render its actual issue order."]

use std::collections::BTreeMap;

use recant_mir::spatial::{
    ChannelOp, Execution, SchedulePolicy, SpatialError, SpatialProgram, SpatialState,
    exec_backward, exec_forward, wf,
};

pub use super::LiveSpatialCapture;
use super::trace::{Action, Lane, Trace};
use super::{bounds, render, topology};
use crate::VizError;
use crate::panel::invalid;
use crate::spatial_dashboard::LiveRun;
use crate::spatial_timeline_svg::RegionOp;

fn error(e: SpatialError) -> VizError {
    invalid("spatial.mir", e)
}

fn action(op: ChannelOp) -> Action {
    use ChannelOp::*;
    match op {
        Send { channel, .. } => Action::transfer(RegionOp::Send, channel.0),
        Recv { channel, .. } => Action::transfer(RegionOp::Recv, channel.0),
        Unsend { channel, .. } => Action::transfer(RegionOp::Unsend, channel.0),
        Unrecv { channel, .. } => Action::transfer(RegionOp::Unrecv, channel.0),
        Commit { channel } => Action::transfer(RegionOp::Commit, channel.0),
        AddImm { .. } | XorReg { .. } | SwapReg { .. } | RotlImm { .. } => Action::compute(1),
    }
}

fn record(trace: &mut Trace, program: &SpatialProgram, run: &Execution) -> Result<(), VizError> {
    let periods: BTreeMap<_, _> = program
        .topology
        .regions
        .iter()
        .map(|r| (r.id, r.clock_period_ps))
        .collect();
    let mut lanes = Vec::new();
    let mut index = BTreeMap::new();
    for body in &program.regions {
        index.insert(body.region, lanes.len());
        lanes.push(Lane {
            id: body.region.0,
            period: periods[&body.region],
            ops: body.ops.iter().copied().map(action).collect(),
            finish: 0,
        });
    }
    for id in &run.schedule {
        trace.issue(&mut lanes, index[id])?;
    }
    for (id, fifo) in &run.state.channels {
        trace.verify(id.0, fifo.len())?;
    }
    Ok(())
}

/// Check the program and run it under the requested scheduler. A commit always
/// produces a forward-only capture. Reverse token counts include only actual
/// unsends. Intermediate receives in a forward run do not cancel prior sends.
/// Occupancy includes resident input words, even after an exact restoration.
pub fn capture_mir_spatial(
    program: &SpatialProgram,
    initial: &SpatialState,
    policy: SchedulePolicy,
    roundtrip: bool,
) -> Result<LiveSpatialCapture, VizError> {
    let topo = &program.topology;
    let ticks = program.regions.iter().map(|r| r.ops.len()).sum::<usize>();
    bounds(topo.regions.len(), topo.channels.len(), ticks)?;
    if program
        .regions
        .iter()
        .flat_map(|r| &r.ops)
        .any(|op| matches!(op, ChannelOp::Unsend { .. } | ChannelOp::Unrecv { .. }))
    {
        return Err(invalid(
            "spatial.mir",
            "forward program contains a reverse channel operation",
        ));
    }
    wf::check(program).map_err(error)?;
    let forward = exec_forward(program, initial, policy).map_err(error)?;
    let restored = roundtrip && forward.committed.is_empty();
    if restored {
        bounds(topo.regions.len(), topo.channels.len(), ticks * 2)?;
    }
    let horizons = forward.committed.keys().copied().collect();
    let topology = topology::mir(program, &horizons)?;
    let levels = topo
        .channels
        .iter()
        .map(|ch| (ch.id.0, initial.channels[&ch.id].len()))
        .collect::<Vec<_>>();
    let mut trace = Trace::new(&topology, levels.iter().copied(), false);
    record(&mut trace, program, &forward)?;
    if restored {
        let inverse = exec_backward(program, &forward.state, policy).map_err(error)?;
        if inverse.state != *initial {
            return Err(invalid(
                "spatial.mir",
                "inverse did not restore initial state",
            ));
        }
        trace.begin_reverse();
        record(&mut trace, &program.invert().map_err(error)?, &inverse)?;
    }
    render(
        topology,
        trace.finish(),
        LiveRun {
            policy: &format!("{policy:?}"),
            forward_ticks: forward.schedule.len(),
            restored,
            initial: levels,
            cluster: None,
        },
    )
}
