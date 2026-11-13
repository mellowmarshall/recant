//! The `1 MHz` pick's stored switched-`C_L` runs on all 8 rails (issue
//! #494) as one set of inputs: the two `G` cases of #491, the run of one
//! case, rail and source order, and the 8-rail SPICE even vectors of a case
//! (issue #502 reads them again for the block's positive control).
//!
//! The runs: `3072` cycles each, the steady window the last `512`, source
//! orders `0x478 + seed`. `φ2` and `φ5` have 2 source orders per case, the
//! other 6 rails 1 ([`seeds`]).

use crate::bank_relock::READING_ERROR;
use crate::bank_trap_cap::{self as tc, BIAS_12_PCT, PREBIAS_PPM};
use crate::bank_trap_cap_run::{self as tcr, CapTrapped, TrapCapCycle};
use crate::bank_trap_corners::{self as tco, TrappedEnv};
use crate::bank_trap_rails::{self as rl, Steady};
use crate::bank_trap_run::{self as tr, TrapCycle, Trapped};
use crate::bank_trap_trim::Trim;
use crate::clocks::TICKS;
use crate::harmonic::Even;
use std::path::Path;

/// The traps' motional capacitance, F.
pub const CM: f64 = 100e-15;
/// Cycles per run.
pub const CYCLES: usize = 3072;
/// The steady window: the last cycles of a run.
pub const STEADY: usize = 512;
/// The first source order's seed.
pub const SEED_BASE: u64 = 0x478;
/// The `−286 ppm` case's tag.
pub const NEG1: &str = "1MHz -286+25%";
/// The `+286 ppm` directional case's tag.
pub const POS1: &str = "1MHz +286+25% dir";

/// The two `G` cases of #491 at `1 MHz`: `(tag, drift ppm, trim)`.
pub fn cases() -> [(&'static str, f64, tc::CapTrim); 2] {
    let (b, p) = (BIAS_12_PCT, PREBIAS_PPM);
    [
        (NEG1, -286.0, tco::directional_trim(-286.0, 0.25, b, 0.0)),
        (POS1, 286.0, tco::directional_trim(286.0, 0.25, b, p)),
    ]
}

/// The stored source orders of rail `ph` per case: 2 on `φ2` and `φ5`,
/// else 1.
pub fn seeds(ph: usize) -> u64 {
    if ph == 2 || ph == 5 { 2 } else { 1 }
}

/// The switched-`C_L` run of case `ci` on rail `ph` with source order
/// `seed`, through the store `store`.
pub fn cap_run(
    e: &TrappedEnv,
    (ci, ph, seed): (usize, usize, u64),
    store: &Path,
) -> Result<Vec<TrapCapCycle>, String> {
    let (_, ppm, trim) = cases()[ci];
    let r = CapTrapped {
        tools: e.ctx.bench.tools(),
        nmos: &e.ctx.bench.setup.pair.nmos,
        sw: &e.sw,
        temp: e.ctx.bench.setup.temp,
        design: &e.trapped,
        timing: &e.ctx.timing,
        ph,
        split: &e.reduced[ph],
        source: &e.sources[ph],
        bank: e.bank,
        trim,
    };
    let seq = tr::order(e.sources[ph].len(), CYCLES, SEED_BASE + seed);
    tcr::run(&r, e.ctx.cond, ppm, &seq, store)
}

/// The `0 ppm` ideal-trap run of rail `ph` with source order `seed` (the
/// `1 MHz` SPICE base), through the store `store`.
pub fn ideal_run(
    e: &TrappedEnv,
    ph: usize,
    seed: u64,
    store: &Path,
) -> Result<Vec<TrapCycle>, String> {
    let r = Trapped {
        tools: e.ctx.bench.tools(),
        temp: e.ctx.bench.setup.temp,
        design: &e.trapped,
        timing: &e.ctx.timing,
        ph,
        split: &e.reduced[ph],
        source: &e.sources[ph],
        trim: Some(Trim {
            err: READING_ERROR,
            rs: 0.0,
        }),
    };
    let seq = tr::order(e.sources[ph].len(), CYCLES, 0x426 + seed);
    tr::run(&r, 0.0, &seq, store)
}

/// The steady vectors of `cy` (a switched-`C_L` run).
pub fn steady_of(cy: &[TrapCapCycle]) -> Steady {
    let tcy: Vec<_> = cy.iter().map(TrapCapCycle::as_trap_cycle).collect();
    rl::steady(&tcy, STEADY)
}

/// The 8-rail even vectors of one case from its steady vectors `st` (per
/// rail, per source order): per rail the largest `k = 2` over the source
/// orders, of the window means or (`worst`) of the worst-`k = 2` cycles,
/// as fractions of `vdd`.
pub fn vectors(st: &[Vec<Steady>], worst: bool, vdd: f64) -> [Even; TICKS] {
    std::array::from_fn(|p| {
        let v: Vec<_> = st[p]
            .iter()
            .map(|x| if worst { x.worst } else { x.mean })
            .collect();
        crate::bank_even::even_of(rl::largest(&v), vdd)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phi2_and_phi5_have_two_source_orders_and_the_rest_one() {
        let n: Vec<u64> = (0..TICKS).map(seeds).collect();
        assert_eq!(n, [1, 1, 2, 1, 1, 2, 1, 1]);
        assert_eq!(cases()[0].0, NEG1);
        assert_eq!((cases()[0].1, cases()[1].1), (-286.0, 286.0));
    }
}
