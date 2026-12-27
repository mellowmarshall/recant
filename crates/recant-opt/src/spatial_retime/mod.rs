#![doc = "Exact minimum storage and reversible latency hiding for finite Edition 2028
spatial traces. Feedback is legal only when the MIR token and credit graph
can complete. All proofs use the supplied register files and FIFO marking.
Clock timing follows MIR ClockDriven, without additional link flight delays."]

mod budget;
mod report;
mod schedule;
mod sizing;
mod trace;
mod verify;

pub use budget::allocate;
pub use report::{Report, Row, run_suite};
pub use schedule::retime;
pub use sizing::{MAX_SEARCH_STATES, minimum_capacities};
pub use verify::verify;

use crate::spatial_mir_opt::RewriteProof;
use recant_mir::spatial::{
    ChannelId, SchedulePolicy, SpatialError, SpatialProgram, SpatialState, exec_forward, wf,
};
use std::collections::BTreeMap;
use trace::{Replay, Trace};

#[doc = "Validation, resource or equivalence failure."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    #[doc = "An invalid trace, state, or cyclic token and credit dependency."]
    Mir(SpatialError),
    #[doc = "The SRAM limit cannot support the original traces."]
    Budget {
        #[doc = "Exact minimum in words."]
        minimum: usize,
        #[doc = "Requested upper bound in words."]
        available: usize,
    },
    #[doc = "Exact FIFO sizing exceeded the search state limit."]
    SearchLimit {
        #[doc = "Maximum number of capacity states allowed."]
        limit: usize,
    },
    #[doc = "A smaller assignment was unexpectedly executable."]
    NotTight(ChannelId),
    #[doc = "Clock timing exceeds the integer range."]
    Overflow,
    #[doc = "An unsupported change to an island, register dependency or FIFO."]
    Structure,
    #[doc = "Forward or backward execution differs between programs."]
    Mismatch,
}

impl From<SpatialError> for Error {
    fn from(value: SpatialError) -> Self {
        Self::Mir(value)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SearchLimit { limit } => {
                write!(f, "exact FIFO search exceeded the limit of {limit} states")
            }
            _ => write!(f, "spatial retiming {self:?}"),
        }
    }
}

impl std::error::Error for Error {}

#[doc = "Timing of a finite forward batch. Stalls count missed local clock edges."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timing {
    #[doc = "Time of the last issued instruction."]
    pub makespan_ps: u128,
    #[doc = "Cycles waiting for FIFO space."]
    pub send_stalls: u128,
    #[doc = "Cycles waiting for FIFO space or data, summed over islands."]
    pub stalls: u128,
}

impl Timing {
    fn improves(self, other: Self) -> bool {
        self != other
            && self.makespan_ps <= other.makespan_ps
            && self.send_stalls <= other.send_stalls
            && self.stalls <= other.stalls
    }
}

fn validate(program: &SpatialProgram, initial: &SpatialState) -> Result<(), Error> {
    wf::check(program)?;
    exec_forward(program, initial, SchedulePolicy::ClockDriven)?;
    Ok(())
}

#[doc = "Check the input and compute exact clocked timing from data and credit dependencies."]
pub fn measure(program: &SpatialProgram, initial: &SpatialState) -> Result<Timing, Error> {
    validate(program, initial)?;
    let trace = Trace::new(program, initial);
    match trace.replay(&trace.capacities(program))? {
        Replay::Live(timing) => Ok(timing),
        Replay::Blocked(_) => Err(SpatialError::Deadlock.into()),
    }
}

#[doc = "One checked optimization, including the original trace's storage minimum."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Optimization {
    #[doc = "Critical FIFO depths before retiming, in channel ID order."]
    pub minimum: BTreeMap<ChannelId, usize>,
    #[doc = "Original timing at the declared depths."]
    pub before: Timing,
    #[doc = "Timing under the requested word budget."]
    pub after: Timing,
    #[doc = "Executable result with the same registers, endpoints and links."]
    pub optimized: SpatialProgram,
    #[doc = "Concrete forward and inverse execution matrix."]
    pub proof: RewriteProof,
}

#[doc = "Retime at the minimum before spending extra words. This fixes the schedule
independently of the requested limit and preserves allocation monotonicity."]
pub fn optimize(
    program: &SpatialProgram,
    initial: &SpatialState,
    max_fifo_words: usize,
) -> Result<Optimization, Error> {
    let sized = minimum_capacities(program, initial)?;
    let minimum: BTreeMap<_, _> = sized
        .topology
        .channels
        .iter()
        .map(|c| (c.id, c.capacity))
        .collect();
    let words = minimum.values().sum();
    if max_fifo_words < words {
        return Err(Error::Budget {
            minimum: words,
            available: max_fifo_words,
        });
    }
    let mut optimized = retime(&sized, initial)?;
    let after = budget::grow(&mut optimized, initial, max_fifo_words)?;
    let proof = verify(program, &optimized, initial)?;
    Ok(Optimization {
        minimum,
        before: measure(program, initial)?,
        after,
        optimized,
        proof,
    })
}
