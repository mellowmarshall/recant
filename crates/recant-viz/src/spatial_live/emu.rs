#![doc = "Live PISA-T cluster dashboards with the emulator's hierarchical cost profile."]

use std::collections::BTreeMap;

use recant_emu::spatial_cluster::{
    ClusterError, ClusterProfile, ClusterState, IslandAction, SpatialClusterSpec, exec_backward,
    exec_forward, validate_cluster,
};
use recant_mir::spatial::ChannelId;

use super::trace::{Action, Lane, Trace};
use super::{LiveSpatialCapture, bounds, render, topology};
use crate::VizError;
use crate::panel::{invalid, limit};
use crate::spatial_dashboard::LiveRun;
use crate::spatial_timeline_svg::{MAX_TIMELINE_STEPS, RegionOp};

pub use recant_emu::spatial_cluster::SchedulePolicy as ClusterPolicy;

/// An instruction-level timeline and the unmodified forward cluster flamegraph.
#[derive(Debug, PartialEq)]
pub struct LiveClusterDashboard {
    /// The HTML embeds all three diagrams. JSON includes the complete forward profile.
    pub capture: LiveSpatialCapture,
    /// Standalone SVG straight from the emulator.
    pub flamegraph_svg: String,
}

fn error(e: ClusterError) -> VizError {
    invalid("spatial.cluster", e)
}

/// A short segment can only stop at HALT. Bridge actions leave the PC
/// unchanged, so all later segments on that island then complete zero steps.
fn lanes(spec: &SpatialClusterSpec, profile: &ClusterProfile, reverse: bool) -> Vec<Lane> {
    use IslandAction::*;
    spec.islands
        .iter()
        .map(|island| {
            let mut remaining = profile.islands[&island.id].steps;
            let mut lane = Lane {
                id: island.id.0,
                period: island.clock_period_ps,
                finish: 0,
                ops: Default::default(),
            };
            for &op in &island.actions {
                let action = match op {
                    Send { channel, .. } => Action::transfer(
                        if reverse {
                            RegionOp::Unsend
                        } else {
                            RegionOp::Send
                        },
                        channel.0,
                    ),
                    Recv { channel, .. } => Action::transfer(
                        if reverse {
                            RegionOp::Unrecv
                        } else {
                            RegionOp::Recv
                        },
                        channel.0,
                    ),
                    Commit { channel } => Action::transfer(RegionOp::Commit, channel.0),
                    RunPisa { steps } | RunPisaSegment { max_steps: steps } => {
                        let done = steps.min(remaining);
                        remaining -= done;
                        Action::compute(done)
                    }
                    RunUntilHalt => Action::compute(std::mem::take(&mut remaining)),
                };
                if reverse {
                    lane.ops.push_front(action);
                } else {
                    lane.ops.push_back(action);
                }
            }
            lane
        })
        .collect()
}

/// The public inverse returns the complete state but no schedule. Recover its
/// issue order from reversed local actions, ring readiness and the emulator's
/// rotating tie break. No register values or instruction results are inferred.
fn record_inverse(
    trace: &mut Trace,
    mut lanes: Vec<Lane>,
    policy: ClusterPolicy,
) -> Result<(), VizError> {
    trace.begin_reverse();
    let n = lanes.len();
    let mut cursor = 0;
    let count = lanes.iter().map(|lane| lane.ops.len()).sum::<usize>();
    for _ in 0..count {
        let mut best = None;
        for offset in 0..n {
            let k = (cursor + offset) % n;
            let i = if policy == ClusterPolicy::ReverseRoundRobin {
                n - 1 - k
            } else {
                k
            };
            let Some(&action) = lanes[i].ops.front() else {
                continue;
            };
            if trace.blocked(action) {
                continue;
            }
            let priority = match policy {
                ClusterPolicy::ConsumerFirst => match action.op {
                    RegionOp::Unsend => 2,
                    RegionOp::Compute => 1,
                    _ => 0,
                },
                ClusterPolicy::HighestChannelFirst => {
                    action.channel.map_or(0, |id| u64::from(id) + 1)
                }
                _ => 0,
            };
            if best.is_none_or(|(rank, _, _)| priority > rank) {
                best = Some((priority, i, k));
            }
        }
        let (_, index, k) = best.ok_or_else(|| invalid("schedule", "blocked inverse"))?;
        trace.issue(&mut lanes, index)?;
        cursor = (k + 1) % n;
    }
    Ok(())
}

/// Execute the cluster and validate forward timing against the dynamic profile.
/// A requested round trip requires exact machine, memory and ring restoration.
/// Committed runs are explicitly forward only. Compute ticks exclude HALT.
pub fn capture_emu_cluster(
    spec: &SpatialClusterSpec,
    policy: ClusterPolicy,
    roundtrip: bool,
) -> Result<LiveClusterDashboard, VizError> {
    let actions = spec.islands.iter().map(|i| i.actions.len()).sum();
    bounds(spec.islands.len(), spec.channels.len(), actions)?;
    validate_cluster(spec).map_err(error)?;
    for proc in spec.islands.iter().flat_map(|i| &i.procedures) {
        if proc
            .name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
        {
            return Err(invalid("procedure.name", "expected printable XML text"));
        }
    }
    let mut horizons = std::collections::BTreeSet::new();
    let mut minimum_ticks = 0_usize;
    for action in spec.islands.iter().flat_map(|i| &i.actions) {
        minimum_ticks = minimum_ticks.saturating_add(match action {
            IslandAction::Commit { channel } => {
                horizons.insert(ChannelId(channel.0));
                1
            }
            IslandAction::Send { .. } | IslandAction::Recv { .. } => 1,
            IslandAction::RunPisa { steps } => usize::try_from(*steps).unwrap_or(usize::MAX),
            IslandAction::RunPisaSegment { .. } | IslandAction::RunUntilHalt => 0,
        });
    }
    let restored = roundtrip && horizons.is_empty();
    let legs = if restored { 2 } else { 1 };
    limit(minimum_ticks.saturating_mul(legs), MAX_TIMELINE_STEPS)?;
    let topology = topology::cluster(spec, &horizons)?;
    let run = exec_forward(spec, policy).map_err(error)?;
    let profile = run.profile();
    let transfers: u64 = profile
        .links
        .values()
        .map(|l| l.sends + l.receives + l.commits)
        .sum();
    let ticks = usize::try_from(profile.total_steps() + transfers).unwrap_or(usize::MAX);
    limit(ticks.saturating_mul(legs), MAX_TIMELINE_STEPS)?;
    let initial = spec
        .channels
        .iter()
        .map(|ch| (ch.id.0, 0))
        .collect::<Vec<_>>();
    let mut trace = Trace::new(&topology, initial.iter().copied(), true);
    let mut forward = lanes(spec, profile, false);
    let index: BTreeMap<_, _> = spec
        .islands
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id, i))
        .collect();
    for id in run.schedule() {
        trace.issue(&mut forward, index[id])?;
    }
    for (id, row) in &profile.islands {
        if forward[index[id]].finish != row.finish_ps {
            return Err(invalid("island.finish_ps", "profile and trace disagree"));
        }
    }
    for (id, ring) in &run.state().channels {
        trace.verify(id.0, ring.len)?;
    }
    if restored {
        let inverse = exec_backward(&run, policy).map_err(error)?;
        if inverse != ClusterState::initial(spec).map_err(error)? {
            return Err(invalid(
                "spatial.cluster",
                "inverse did not restore initial state",
            ));
        }
        record_inverse(&mut trace, lanes(spec, profile, true), policy)?;
        for (id, ring) in &inverse.channels {
            trace.verify(id.0, ring.len)?;
        }
    }
    let flamegraph_svg = profile.to_flamegraph_svg();
    let capture = render(
        topology,
        trace.finish(),
        LiveRun {
            policy: &format!("{policy:?}"),
            forward_ticks: ticks,
            restored,
            initial,
            cluster: Some((profile, &flamegraph_svg)),
        },
    )?;
    Ok(LiveClusterDashboard {
        capture,
        flamegraph_svg,
    })
}
