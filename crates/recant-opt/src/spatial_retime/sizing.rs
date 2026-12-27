use super::trace::{Replay, Trace};
use super::{Error, Timing, validate};
use recant_mir::spatial::{
    SchedulePolicy, SpatialError, SpatialProgram, SpatialState, exec_forward,
};
use std::collections::BTreeSet;

#[doc = "Maximum number of replayed states and distinct candidates in the next layer combined."]
pub const MAX_SEARCH_STATES: usize = 65_536;

#[doc = "Find the least total FIFO storage for both empty queues and the supplied
input. Equal totals favor the smallest maximum depth, then forward timing,
then the depth vector in ascending channel ID order. If the search exceeds
[`MAX_SEARCH_STATES`], it returns [`Error::SearchLimit`].

Each deadlock supplies a dependency cycle. Every live extension must
increase at least one FIFO whose credit edge lies on that cycle. Branching
only on those FIFOs preserves every minimal solution.
Each breadth-first layer spends exactly one more word."]
pub fn minimum_capacities(
    program: &SpatialProgram,
    initial: &SpatialState,
) -> Result<SpatialProgram, Error> {
    validate(program, initial)?;
    let trace = Trace::new(program, initial);
    let mut explored = 0usize;
    let mut layer = BTreeSet::from([trace.floor()]);
    while !layer.is_empty() {
        let mut next = BTreeSet::new();
        let mut best: Option<(usize, Timing, Vec<usize>)> = None;
        for caps in layer {
            explored += 1;
            if explored > MAX_SEARCH_STATES {
                return Err(Error::SearchLimit {
                    limit: MAX_SEARCH_STATES,
                });
            }
            match trace.replay(&caps)? {
                Replay::Live(timing) => {
                    let peak = caps.iter().copied().max().unwrap_or(0);
                    let candidate = (peak, timing, caps);
                    if best.as_ref().is_none_or(|b| candidate < *b) {
                        best = Some(candidate);
                    }
                }
                Replay::Blocked(blocked) if best.is_none() => {
                    for i in blocked {
                        let mut larger = caps.clone();
                        larger[i] += 1;
                        if next.insert(larger) && explored + next.len() > MAX_SEARCH_STATES {
                            return Err(Error::SearchLimit {
                                limit: MAX_SEARCH_STATES,
                            });
                        }
                    }
                }
                Replay::Blocked(_) => {}
            }
        }
        if let Some((_, _, caps)) = best {
            let mut p = program.clone();
            trace.install(&mut p, &caps);
            verify_minimum(&mut p, initial)?;
            return Ok(p);
        }
        layer = next;
    }
    Err(SpatialError::Deadlock.into())
}

fn verify_minimum(p: &mut SpatialProgram, initial: &SpatialState) -> Result<(), Error> {
    validate(p, initial)?;
    for i in 0..p.topology.channels.len() {
        let channel = &mut p.topology.channels[i];
        let id = channel.id;
        if channel.capacity == 1 {
            continue;
        }
        channel.capacity -= 1;
        let result = exec_forward(p, initial, SchedulePolicy::RoundRobin);
        p.topology.channels[i].capacity += 1;
        match result {
            Err(SpatialError::Deadlock) => {}
            Err(SpatialError::CapacityExceeded(ch)) if ch == id => {}
            _ => return Err(Error::NotTight(id)),
        }
    }
    Ok(())
}
