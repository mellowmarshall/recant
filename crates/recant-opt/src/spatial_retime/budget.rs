use super::trace::{Replay, Trace};
use super::{Error, Timing, minimum_capacities};
use recant_mir::spatial::{SpatialError, SpatialProgram, SpatialState};

#[doc = "Allocate a FIFO word budget without changing instruction order.
The greedy path depends only on the current allocation. Each step compares
one-word extensions. Prefer improvements without regressions, then rank
by makespan, send stalls, total stalls and channel ID.
Retain the last non-regressing prefix, including across plateaus where
accelerating a producer can temporarily increase downstream send stalls.
The budget is an upper bound. Stop once all sends have credit."]
pub fn allocate(
    program: &SpatialProgram,
    initial: &SpatialState,
    max_fifo_words: usize,
) -> Result<SpatialProgram, Error> {
    let mut p = minimum_capacities(program, initial)?;
    grow(&mut p, initial, max_fifo_words)?;
    Ok(p)
}

fn score(trace: &Trace, caps: &[usize]) -> Result<Timing, Error> {
    match trace.replay(caps)? {
        Replay::Live(timing) => Ok(timing),
        Replay::Blocked(_) => Err(SpatialError::Deadlock.into()),
    }
}

pub(super) fn grow(
    p: &mut SpatialProgram,
    initial: &SpatialState,
    max_fifo_words: usize,
) -> Result<Timing, Error> {
    let trace = Trace::new(p, initial);
    let mut caps = trace.capacities(p);
    let minimum = caps.iter().sum();
    if max_fifo_words < minimum {
        return Err(Error::Budget {
            minimum,
            available: max_fifo_words,
        });
    }
    let mut best = score(&trace, &caps)?;
    for _ in minimum..max_fifo_words {
        if best.send_stalls == 0 {
            break;
        }
        let mut choice = None;
        for i in 0..caps.len() {
            if trace.saturated(i, caps[i]) {
                continue;
            }
            caps[i] += 1;
            let timing = score(&trace, &caps)?;
            let candidate = (!timing.improves(best), timing, trace.ids[i], i);
            caps[i] -= 1;
            if choice.is_none_or(|c| candidate < c) {
                choice = Some(candidate);
            }
        }
        let Some((_, timing, _, i)) = choice else {
            break;
        };
        caps[i] += 1;
        if timing.improves(best) {
            trace.install(p, &caps);
            best = timing;
        }
    }
    Ok(best)
}
