#![doc = "Standalone ISO C99 for finite Law L13 networks."]

pub(crate) mod tables;

use recant_mir::spatial::{ChannelOp, RegionId, SpatialError, SpatialProgram, cost, wf};
use std::fmt;

/// A rejected spatial program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialCgenError {
    /// MIR topology, trace or scheduling error.
    Invalid(SpatialError),
    /// The C backend requires a swap to address two distinct words.
    AliasedSwap(RegionId, usize),
}

impl fmt::Display for SpatialCgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(e) => e.fmt(f),
            Self::AliasedSwap(id, reg) => write!(f, "aliased swap in {id:?} at register {reg}"),
        }
    }
}

impl std::error::Error for SpatialCgenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Invalid(e) => Some(e),
            Self::AliasedSwap(..) => None,
        }
    }
}

impl From<SpatialError> for SpatialCgenError {
    fn from(e: SpatialError) -> Self {
        Self::Invalid(e)
    }
}

/// Validate a closed network and emit a complete translation unit with a CLI.
///
/// Seed decimal register prefixes with `--input 'r0:1,2;r7:42'` (stable region
/// IDs, unspecified words zero). For a single traversal, `--queue 'c3:5,6'`
/// supplies resident words in FIFO order. Use `--backward` to run the inverse
/// or `--roundtrip` to check both directions from empty queues. Either mode
/// rejects any trace with a commit, even before the first forward step.
///
/// `--policy` and optional `--backward-policy` select `round_robin` (default),
/// `producer_first`, `consumer_first` (also `drain_consumer`), or `clock_driven`.
/// Two additional orders are `reverse_round_robin` (start at the last trace)
/// and `highest_channel` (largest channel ID first, then local operations).
/// Priority ties use trace order. The backward policy defaults to the forward one.
///
/// `--json` reports state, issue order, per-channel pop logs, ordered receipts
/// and the MIR analytical cost of one traversal. A round trip reports both
/// traversals separately. Costs count launches, including words equal to zero.
pub fn emit_spatial(program: &SpatialProgram) -> Result<String, SpatialCgenError> {
    let mut out = String::from(include_str!("spatial/types.h"));
    write_tables(&mut out, program, Runtime::Scheduled)?;
    out.push_str(include_str!("spatial/common.c"));
    out.push_str(include_str!("spatial/local.c"));
    out.push_str(include_str!("spatial/runtime.c"));
    out.push_str(include_str!("spatial/io.c"));
    out.push_str(include_str!("spatial/cli.c"));
    Ok(out)
}

pub(crate) enum Runtime {
    Scheduled,
    Threaded,
    Library,
}

pub(crate) fn write_tables(
    out: &mut String,
    program: &SpatialProgram,
    runtime: Runtime,
) -> Result<(), SpatialCgenError> {
    let costs = checked_costs(program)?;
    tables::write(out, program, &costs, runtime)?;
    Ok(())
}

pub(crate) fn checked_costs(
    program: &SpatialProgram,
) -> Result<cost::CostReport, SpatialCgenError> {
    wf::check(program)?;
    for body in &program.regions {
        for &op in &body.ops {
            if let ChannelOp::SwapReg { a, b } = op
                && a == b
            {
                return Err(SpatialCgenError::AliasedSwap(body.region, a));
            }
        }
    }
    Ok(cost::report(program)?)
}
