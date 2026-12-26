//! Bounded observations of the checked pipeline. A cycle owns its stage
//! latches once and lists the active load in phase order. The four 2LAL
//! phases group consecutive pairs of the model's eight ticks [I]. Neither
//! view changes issue timing, ledger prices or the peak data rail.
//!
//! Stage energies are dynamic event charges at the recovery pick (10 MHz,
//! first η, median wire). They exclude held bits and idle logic. The full
//! ledger and the uncalibrated [I] tank diagnostic are separate accounts.

mod export;
mod stages;
mod symmetry;

use recant_emu::machine::PEAK;
pub use recant_spice::lal2::Family;

use crate::energy::Prices;
use crate::events::Bits;
use crate::pipeline::{Core, CycleView};
use crate::stop::breakeven;
use crate::tank::{Recovery, TankBalance, core_bits, cycle_op_stages, reference_prices};
pub use stages::{Attribution, Occupancy, Operation, Provenance};
pub use symmetry::{Comparison, LegTrace, Symmetry, verify_forward_reverse_symmetry};
pub(crate) use symmetry::{drained, verify_forward_reverse_with_telemetry};

/// Memory ceiling for one leg, including when the requested limit is larger.
pub const MAX_CYCLES: usize = 16_384;

/// The number of complete cycles to retain per run or direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceConfig {
    /// Eight phases for S2LAL, four for 2LAL.
    pub family: Family,
    /// Capped at [`MAX_CYCLES`]. Zero keeps only the summary.
    pub max_cycles: usize,
}

impl Default for TraceConfig {
    fn default() -> Self {
        Self {
            family: Family::S2lal,
            max_cycles: 1024,
        }
    }
}

/// Dynamic stage-equivalent pulses from [`cycle_op_stages`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    /// Zero-based phase within this cycle.
    pub index: usize,
    /// Sum of active stages over this phase's ticks [I].
    pub active_se: f64,
}

/// Latches and counters at the end of one cycle, including that cycle's WB.
#[derive(Clone, Debug, PartialEq)]
pub struct Cycle {
    /// Absolute cycle, starting at one.
    pub cycle: u64,
    /// Scheduled IF slot, even for a bubble.
    pub thread: usize,
    /// IF, ID, each EX and MEM sub-cycle, then WB. Empty stages are retained.
    pub stages: Vec<Occupancy>,
    /// In clock order.
    pub phases: Vec<Phase>,
    /// Registers retained at the peak after WB, excluding NullZero.
    pub parked_peak: usize,
    /// Loaded threads that have hit an architectural stop.
    pub stopped_threads: usize,
    /// Released contexts stopped under #301 at the median break-even.
    pub stopped_contexts: usize,
    /// A runnable IF slot waited for its launch offset.
    pub stall: bool,
    /// ID rejected a second word under the bundle rule.
    pub hazard: bool,
    /// Verified cumulative balance through this cycle.
    pub tank: TankBalance,
}

/// A retained prefix plus verified balances for the entire run.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    /// Clock family of the phase view.
    pub family: Family,
    /// Complete cycles in execution order.
    pub cycles: Vec<Cycle>,
    /// True exactly when at least one cycle was omitted.
    pub truncated: bool,
    /// Balance just before the first cycle.
    pub opening: TankBalance,
    /// Balance after drain, including cycles beyond the cap.
    pub closing: TankBalance,
}

impl Trace {
    /// Count including omitted cycles.
    pub fn total_cycles(&self) -> u64 {
        self.closing.cycle - self.opening.cycle
    }
}

struct TraceCollector {
    trace: Trace,
    cap: usize,
    prices: &'static Prices,
    bits: Bits,
}

impl TraceCollector {
    fn new(core: &Core, config: TraceConfig, opening: TankBalance) -> Result<Self, String> {
        Ok(Self {
            trace: Trace {
                family: config.family,
                cycles: Vec::new(),
                truncated: false,
                opening,
                closing: opening,
            },
            cap: config.max_cycles.min(MAX_CYCLES),
            prices: reference_prices()?,
            bits: core_bits(core),
        })
    }

    fn push(&mut self, view: CycleView<'_>, tank: TankBalance) {
        let trace = &mut self.trace;
        trace.closing = tank;
        if trace.cycles.len() == self.cap {
            trace.truncated = true;
            return;
        }
        let core = view.core;
        let cycle = view.snap.cycle;
        let thread = (cycle % core.timing.threads as u64) as usize;
        let width = match trace.family {
            Family::S2lal => 1,
            Family::Lal2 => 2,
        };
        let phases = cycle_op_stages(view.snap)
            .chunks_exact(width)
            .enumerate()
            .map(|(index, ticks)| Phase {
                index,
                active_se: ticks.iter().sum(),
            })
            .collect();
        let parked_peak = core
            .threads
            .iter()
            .flat_map(|t| &t.m.park)
            .filter(|&&f| f == PEAK)
            .count();
        trace.cycles.push(Cycle {
            cycle,
            thread,
            stages: stages::capture(&view, self.prices, &self.bits),
            phases,
            parked_peak,
            stopped_threads: core.threads.iter().filter(|t| t.stop.is_some()).count(),
            stopped_contexts: 0,
            stall: core
                .threads
                .get(thread)
                .is_some_and(|t| t.runnable() && !t.ready_at(cycle)),
            hazard: view.pair_blocked,
            tank,
        });
    }

    /// Only take, load and direction changes alter release status, all
    /// between runs. The final interval length prices the entire prefix,
    /// including a short retained prefix of a long stopped interval.
    fn finish(mut self, core: &Core) -> Trace {
        let p = self.prices;
        let threshold = breakeven(&p.restart, p.hold_at(p.etas()[0]).0);
        let stopped = core
            .events
            .released_open
            .iter()
            .filter(|&&n| n > 0 && n as f64 >= threshold)
            .count();
        for cycle in &mut self.trace.cycles {
            cycle.stopped_contexts = stopped;
        }
        self.trace
    }
}

/// Execute up to `limit` instructions per thread, starting with an empty
/// tank. The cap limits storage only. All cycles still run and are checked.
pub fn trace_core(core: &mut Core, limit: u64, config: TraceConfig) -> Result<Trace, String> {
    let mut recovery = Recovery::new(core)?;
    let mut collector = TraceCollector::new(core, config, recovery.balance())?;
    core.run_checked(
        limit,
        |_, _| {},
        |view| {
            recovery.push(view.snap)?;
            collector.push(view, recovery.balance());
            Ok(())
        },
    )
    .map_err(|v| v.to_string())?;
    Ok(collector.finish(core))
}
