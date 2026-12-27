use super::{BufferMode, SpatialMirOptError, SpatialOptConfig};
use crate::spatial_opt::buffer::{BufferSizing, minimum_live, size_by_replay};
use recant_mir::spatial::{
    ChannelOp, SchedulePolicy, SpatialProgram, SpatialState, exec_forward, wf,
};
use std::collections::BTreeMap;

type Error = SpatialMirOptError;

#[derive(Default)]
struct Times {
    pushes: Vec<u128>,
    pops: Vec<u128>,
}

/// With unlimited credit each trace depends only on earlier producers.
/// A pop waits for its numbered launch unless the word is already present.
/// Both data and credit become visible strictly after the supplying edge.
/// Thus a simultaneous pop cannot pay for a push on that same edge.
fn clock_peaks(p: &SpatialProgram, order: &[usize], resident: &[usize]) -> Result<Vec<u64>, Error> {
    use ChannelOp::*;
    let traces: BTreeMap<_, _> = p.regions.iter().map(|r| (r.region, r)).collect();
    let ids: BTreeMap<_, _> = p
        .topology
        .channels
        .iter()
        .enumerate()
        .map(|(i, ch)| (ch.id, i))
        .collect();
    let mut times: Vec<_> = ids.values().map(|_| Times::default()).collect();
    for &index in order {
        let r = &p.topology.regions[index];
        let period = u128::from(r.clock_period_ps);
        let mut now = 0_u128;
        for &op in &traces[&r.id].ops {
            let events = match op {
                Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
                    let i = ids[&channel];
                    let stream = &mut times[i];
                    if let Some(j) = stream.pops.len().checked_sub(resident[i]) {
                        now = now.max(stream.pushes[j]);
                    }
                    Some(&mut stream.pops)
                }
                Send { channel, .. } | Unrecv { channel, .. } => {
                    Some(&mut times[ids[&channel]].pushes)
                }
                _ => None,
            };
            now = (now / period + 1) * period;
            if let Some(events) = events {
                events.push(now);
            }
        }
    }
    times
        .iter()
        .zip(resident)
        .map(|(times, &initial)| {
            let mut peak = initial;
            for (j, &send) in times.pushes.iter().enumerate() {
                let returned = times.pops.partition_point(|&pop| pop < send);
                let used = initial.checked_add(j + 1).ok_or(Error::Overflow)? - returned;
                peak = peak.max(used);
            }
            Ok(peak as u64)
        })
        .collect()
}

fn live(p: &SpatialProgram, initial: Option<&SpatialState>) -> bool {
    match initial {
        Some(s) => exec_forward(p, s, SchedulePolicy::RoundRobin).is_ok(),
        None => wf::check(p).is_ok(),
    }
}

fn uniform(p: &mut SpatialProgram, depth: u64) {
    for ch in &mut p.topology.channels {
        ch.capacity = depth as usize;
    }
}

/// Minimize the common depth first. Then minimize each individual FIFO
/// with all other depths fixed. Later reductions cannot make a previously
/// deadlocked configuration live, so the result is componentwise tight.
/// Declaration order breaks ties between incomparable depth vectors.
pub(super) fn size(
    p: &mut SpatialProgram,
    order: &[usize],
    config: &SpatialOptConfig,
) -> Result<BufferSizing, Error> {
    let initial = config.initial.as_ref();
    let mut floor = vec![config.min_capacity as u64; p.topology.channels.len()];
    let mut peaks = clock_peaks(p, order, &vec![0; floor.len()])?;
    if let Some(state) = initial {
        exec_forward(p, state, SchedulePolicy::RoundRobin)?;
        let counts: Vec<_> = p
            .topology
            .channels
            .iter()
            .map(|ch| state.channels[&ch.id].len())
            .collect();
        for (i, peak) in clock_peaks(p, order, &counts)?.into_iter().enumerate() {
            floor[i] = floor[i].max(counts[i] as u64);
            peaks[i] = peaks[i].max(peak);
        }
    }
    let sizing = size_by_replay(peaks, &floor, |depth| {
        uniform(p, depth);
        live(p, initial)
    });
    match config.buffer_mode {
        BufferMode::MinLive => {
            uniform(p, sizing.n_min_live);
            for (i, min) in floor.into_iter().enumerate() {
                let depth = minimum_live(min, sizing.n_min_live, |depth| {
                    p.topology.channels[i].capacity = depth as usize;
                    live(p, initial)
                });
                p.topology.channels[i].capacity = depth as usize;
            }
        }
        BufferMode::ZeroStall => {
            for (ch, &peak) in p.topology.channels.iter_mut().zip(&sizing.peaks) {
                ch.capacity = peak as usize;
            }
        }
    }
    if let Some(state) = initial {
        exec_forward(p, state, SchedulePolicy::RoundRobin)?;
    }
    Ok(sizing)
}
