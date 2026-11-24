//! The closed-loop co-simulations (issue #295; the controller:
//! [`crate::bank_loop`]): #18's bank on [`crate::bank_cosim::PHASE`]'s rail
//! with the real block and the R–C rest ([`crate::bank_cosim_run`]'s
//! split), its sustainer's controller in the ngspice loop from the settled
//! drive of the pattern's measured mean current.

use crate::bank::{C_REF, Design};
use crate::bank_cosim::{self as bc, CoCycle, Drive, Pattern, Split};
use crate::bank_cosim_coupled::{Banked, cosim_job};
use crate::bank_cosim_jobs::{Block, Ctx, block_of, through_with};
use crate::bank_cosim_run::Eta;
use crate::bank_lock::SUSTAINER;
use crate::bank_loop::{self as bl, Estimate, Gains};
use crate::lal2_chain_run::Outcome;
use std::path::Path;

/// One closed-loop co-simulation.
#[derive(Debug, Clone)]
pub struct Looped {
    /// The pattern.
    pub pattern: Pattern,
    /// The chain checks.
    pub outcome: Outcome,
    /// The rail (its drive: the controller's start).
    pub rail: Banked,
    /// Per cycle from cycle 1.
    pub cycles: Vec<CoCycle>,
    /// The controller's estimate per update.
    pub estimates: Vec<Estimate>,
}

/// The closed-loop co-simulations `runs` (pattern, pattern waves) at the
/// pick of `cx` with gains `g`, through the run store `dir`.
pub fn measure(
    cx: &Ctx,
    dir: &Path,
    blocks: &[Block],
    runs: &[(Pattern, usize)],
    g: Gains,
) -> Result<Vec<Looped>, String> {
    let d = &cx.design;
    let mean = |p: Pattern| bc::mean_current(&block_of(blocks, p).cycles);
    let split = Split::new(d, mean(Pattern::Random)[1], cx.stage.tau);
    let rails: Vec<[Banked; 1]> = runs
        .iter()
        .map(|&(p, _)| {
            [Banked {
                ph: bc::PHASE,
                split,
                drive: Drive::locked(d, &split, &mean(p)),
                control: Some(g),
                even: None,
            }]
        })
        .collect();
    let jobs = runs
        .iter()
        .zip(&rails)
        .map(|(&run, r)| cosim_job(cx, r, run, "closed-loop"))
        .collect::<Result<Vec<_>, _>>()?;
    let done = through_with(dir, cx.ro_store.as_deref(), jobs)?;
    runs.iter()
        .zip(rails)
        .zip(done)
        .map(|((&(pattern, waves), [rail]), (outcome, tab))| {
            let cycles = bc::cosim_cycles(&tab, &cx.timing, d, (rail.ph, &rail.split), waves + 1)?;
            let estimates = bl::estimates(&tab, d, &cx.timing, rail.ph)?;
            Ok(Looped {
                pattern,
                outcome,
                rail,
                cycles,
                estimates,
            })
        })
        .collect()
}

/// The controller's estimates against the run's own cycles (each update
/// that measured a cycle from 1): the largest distance of a harmonic's
/// estimate from the waveform's, fraction of its target, and of the mean,
/// fraction of `Vdd`.
pub fn estimate_error(d: &Design, est: &[Estimate], cycles: &[CoCycle]) -> (f64, f64) {
    est.iter()
        .filter(|e| e.cycle >= 1 && e.cycle <= cycles.len())
        .fold((0.0f64, 0.0f64), |acc, e| {
            let c = &cycles[e.cycle - 1];
            let h = d
                .bank
                .harmonics()
                .zip(&e.v)
                .map(|(k, v)| (*v - c.v[k]).abs() / d.target(k).abs())
                .fold(0.0, f64::max);
            (
                acc.0.max(h),
                acc.1.max((e.mean - c.v[0].re).abs() / d.pick.vdd),
            )
        })
}

/// The per-cycle means of the motional loss, the delivered and the
/// recovered energy of `c`.
fn sums(c: &[CoCycle]) -> (f64, f64, f64) {
    let n = c.len() as f64;
    let m = |f: &dyn Fn(&CoCycle) -> f64| c.iter().map(f).sum::<f64>() / n;
    (m(&|x| x.res), m(&|x| x.delivered), m(&|x| x.recovered))
}

/// The controller's energy per cycle of this loop: #18's model at one
/// update per cycle, J.
pub fn controller(d: &Design) -> f64 {
    SUSTAINER.controller.per_update(d.res.len())
}

/// The closed loop's account: #18's (one phase as run), its controller at
/// one update per cycle ([`controller`]).
pub fn eta(d: &Design, c: &[CoCycle]) -> Eta {
    Eta::with_controller(d, sums(c), controller(d))
}

/// The controller energy per update that a per-cycle controller may spend
/// for the closed loop's η to equal `open`'s (at the driver's two
/// efficiencies), J: arithmetic from the measured sums, `C_T V² (1 − η) −`
/// the motional and the driver's loss of the closed-loop run.
pub fn budget(d: &Design, c: &[CoCycle], open: &Eta) -> [f64; 2] {
    let without = Eta::with_controller(d, sums(c), 0.0);
    let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
    [0, 1].map(|k| ct_v2 * ((1.0 - open.eta[k]) - (1.0 - without.eta[k])))
}
