//! Tank partitioning and the ballast budget of a configuration, with
//! `recant-sim`'s constant-capacitance tank model (#2 §4.1,
//! `recant_sim::ballast`).
//!
//! The schedule is static, so the clock load of every cycle is known when
//! the configuration is built: per PE, the operation of the cycle's slot
//! ([`crate::cells::op_load_f`]) plus its live registers
//! ([`crate::cells::register_load_f`]); constants are parked and unused
//! registers NullZero, so they add nothing. The tank is sized to the peak
//! and ballast fills the difference every cycle (`ballast_trace`). All
//! capacitances are ESTIMATES (they rest on the cell-count estimates of
//! [`crate::cells`]).

use crate::cells::{op_load_f, register_load_f};
use crate::config::{Config, Park};
use crate::op::Class;
use recant_sim::ballast::{ballast_trace, stays_locked, tank_for};
use recant_sim::tank::max_capacitance_variation;

/// The lock window parameters of #2 §4.1's example: tank Q and injection
/// ratio. ESTIMATES (no resonator is designed yet).
pub const Q_TANK: f64 = 100.0;
/// Injection current over oscillator current.
pub const INJECTION_RATIO: f64 = 0.2;

/// The ballast budget of one configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Budget {
    /// Cycles in the trace.
    pub cycles: usize,
    /// One tank for the whole array: its capacitance (the peak load), F.
    pub shared_tank_f: f64,
    /// Mean clock load over the run, F.
    pub mean_active_f: f64,
    /// Mean ballast of the shared tank, F.
    pub mean_ballast_f: f64,
    /// One tank per PE: the sum of the per-PE peaks, F.
    pub per_pe_tank_f: f64,
    /// Share of the mean load that is register refresh.
    pub register_share: f64,
    /// The lock window of the shared tank: the largest deviation from its
    /// capacitance that stays locked, `C_tank · I_inj / (I_osc · Q)`, F. A
    /// ballast switched to the nearest step stays locked with steps up to
    /// twice this.
    pub lock_window_f: f64,
    /// The most multiplies (`MAC`, `MSUB`, `MULHX`) issued in one cycle.
    pub peak_multiplies: usize,
    /// Whether a ballast built from steps of one 32-bit XOR's load,
    /// switched to the nearest step every cycle, stays locked.
    pub locks_with_xor_steps: bool,
}

/// Per-PE clock load in each cycle of the run: `trace[cycle][pe]`.
pub fn loads(cfg: &Config) -> Vec<Vec<f64>> {
    let n = cfg.topo.pes();
    let regs: Vec<f64> = (0..n)
        .map(|pe| {
            let live = cfg
                .park_flags(pe)
                .iter()
                .filter(|&&p| p == Park::Live)
                .count();
            live as f64 * register_load_f()
        })
        .collect();
    let mut trace = Vec::new();
    for seg in &cfg.segments {
        for _ in 0..seg.repeat {
            for slot in &seg.slots {
                trace.push(
                    slot.iter()
                        .zip(&regs)
                        .map(|(&op, r)| op_load_f(op) + r)
                        .collect(),
                );
            }
        }
    }
    trace
}

/// The ballast budget of `cfg` (module docs). `None` for an empty run.
pub fn budget(cfg: &Config) -> Option<Budget> {
    let per_pe = loads(cfg);
    let total: Vec<f64> = per_pe.iter().map(|c| c.iter().sum()).collect();
    let tank = tank_for(&total)?;
    let ballast = ballast_trace(&total, tank)?;
    let n = cfg.topo.pes();
    let per_pe_tank: f64 = (0..n)
        .map(|pe| per_pe.iter().map(|c| c[pe]).fold(0.0, f64::max))
        .sum();
    let live: usize = (0..n)
        .map(|pe| {
            cfg.park_flags(pe)
                .iter()
                .filter(|&&p| p == Park::Live)
                .count()
        })
        .sum();
    let cycles = total.len() as f64;
    let mean = total.iter().sum::<f64>() / cycles;
    let step = op_load_f(crate::op::Op::Xor {
        d: crate::op::Reg::r(1),
        s: crate::op::Reg::r(2),
    });
    let realized: Vec<f64> = total
        .iter()
        .zip(&ballast)
        .map(|(a, b)| a + (b / step).round() * step)
        .collect();
    Some(Budget {
        cycles: total.len(),
        shared_tank_f: tank,
        mean_active_f: mean,
        mean_ballast_f: ballast.iter().sum::<f64>() / cycles,
        per_pe_tank_f: per_pe_tank,
        register_share: live as f64 * register_load_f() / mean,
        lock_window_f: tank * max_capacitance_variation(Q_TANK, INJECTION_RATIO),
        peak_multiplies: cfg
            .segments
            .iter()
            .flat_map(|s| &s.slots)
            .map(|slot| {
                slot.iter()
                    .filter(|op| matches!(op.class(), Class::Mul | Class::MulHigh))
                    .count()
            })
            .max()
            .unwrap_or(0),
        locks_with_xor_steps: stays_locked(&realized, tank, Q_TANK, INJECTION_RATIO),
    })
}
