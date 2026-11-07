//! All eight phases banked in one ngspice deck (issue #295, the 8-phase
//! item): each phase's rail is #18's bank (the same design, shifted to its
//! phase), the real block's stages draw from and return to their own
//! phases, and the rest of each rail is #18's R–C. The energy the block
//! takes from one rail and gives back on another now flows through the
//! banks inside the simulation.
//!
//! **The split.** One set of `R` block copies carries every rail
//! ([`crate::bank_cosim::Split::new`] on [`crate::bank_cosim::PHASE`], the
//! busiest rail: half of it real cells); each copy is the whole block, so on
//! each other phase it is the same `R` copies of that phase's measured load
//! ([`crate::bank_cosim::Split::sharing`]) and the rest of the rail is
//! #18's R–C, `C_REF − R·C_blk,p`. Every bank sees #18's load in total.
//!
//! **The drives** are each phase's settled drive for the pattern's measured
//! mean current on that phase ([`crate::bank_cosim::Drive::locked`]).
//!
//! **η** ([`of_rails`]): per phase, #18's account: motional loss plus the
//! driver's loss on the energy that phase's sustainer replaces (the
//! motional loss plus the rail load's net energy, `|·|` per phase: a phase
//! that receives net energy needs its driver to take it back, at the same
//! efficiency), plus the controller; summed over the eight phases, over
//! eight `C_T V²` (#142's basis) and over the energy delivered to all eight
//! rail loads. No net energy is counted twice or dropped: what leaves one
//! rail and returns on another lowers the second rail's replaced energy.

use crate::bank::{C_REF, Design};
use crate::bank_cosim::{self as bc, CoCycle, Drive, Pattern, Split};
use crate::bank_cosim_jobs::{Banked, Block, Ctx, block_of, cosim_job, through};
use crate::bank_cosim_run::Eta;
use crate::bank_lock::SUSTAINER;
use crate::clocks::TICKS;
use crate::lal2_chain_run::Outcome;
use std::path::Path;

/// One 8-phase co-simulation.
#[derive(Debug, Clone)]
pub struct Eight {
    /// The pattern.
    pub pattern: Pattern,
    /// The chain checks.
    pub outcome: Outcome,
    /// Every banked rail (phase order).
    pub rails: Vec<Banked>,
    /// Per phase, per cycle from cycle 1.
    pub cycles: Vec<Vec<CoCycle>>,
}

/// The eight rails of pattern `p`: φ3's split sets the copies, each phase
/// its own rest and settled drive.
pub fn rails(d: &Design, blocks: &[Block], p: Pattern, tau: f64) -> Result<Vec<Banked>, String> {
    let random = block_of(blocks, Pattern::Random);
    let lead = Split::new(d, bc::mean_current(&random.cycles)[1], tau);
    (0..TICKS)
        .map(|ph| {
            let i1 = bc::mean_current(&random.rails[ph])[1];
            let split = Split::sharing(d, i1, tau, lead.replicas);
            if split.rest.c < 0.0 || split.rest.c > C_REF {
                return Err(format!(
                    "phase {ph}: the block's copies do not fit: {split:?}"
                ));
            }
            let mean = bc::mean_current(&block_of(blocks, p).rails[ph]);
            Ok(Banked {
                ph,
                drive: Drive::locked(d, &split, &mean),
                split,
                control: None,
            })
        })
        .collect()
}

/// The 8-phase co-simulations of `patterns` over `waves` waves at the
/// pick of `cx`, through the run store `dir`.
pub fn measure(
    cx: &Ctx,
    dir: &Path,
    blocks: &[Block],
    patterns: &[Pattern],
    waves: usize,
) -> Result<Vec<Eight>, String> {
    let all: Vec<Vec<Banked>> = patterns
        .iter()
        .map(|&p| rails(&cx.design, blocks, p, cx.stage.tau))
        .collect::<Result<_, _>>()?;
    let jobs = patterns
        .iter()
        .zip(&all)
        .map(|(&p, r)| cosim_job(cx, r, (p, waves), "eight-phase locked"))
        .collect::<Result<Vec<_>, _>>()?;
    let runs = through(dir, jobs)?;
    patterns
        .iter()
        .zip(all)
        .zip(runs)
        .map(|((&pattern, rails), (outcome, tab))| {
            let cycles = rails
                .iter()
                .map(|r| {
                    bc::cosim_cycles(&tab, &cx.timing, &cx.design, (r.ph, &r.split), waves + 1)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Eight {
                pattern,
                outcome,
                rails,
                cycles,
            })
        })
        .collect()
}

/// The per-cycle mean of `f` over `c`.
fn mean(c: &[CoCycle], f: &dyn Fn(&CoCycle) -> f64) -> f64 {
    c.iter().map(f).sum::<f64>() / c.len() as f64
}

/// The energy each phase's sustainer replaces per cycle, by the η account:
/// its motional loss plus its rail load's net energy, J.
pub fn replaced(rails: &[Vec<CoCycle>]) -> Vec<f64> {
    rails
        .iter()
        .map(|c| mean(c, &|x| x.res + x.delivered - x.recovered))
        .collect()
}

/// The 8-phase account (module notes): the sums over the phases of the
/// motional loss, the delivered and the recovered energy per cycle, and η
/// over eight `C_T V²` and over the delivered energy.
pub fn of_rails(d: &Design, rails: &[Vec<CoCycle>]) -> Eta {
    let n = rails.len() as f64;
    let res: f64 = rails.iter().map(|c| mean(c, &|x| x.res)).sum();
    let del: f64 = rails.iter().map(|c| mean(c, &|x| x.delivered)).sum();
    let rec: f64 = rails.iter().map(|c| mean(c, &|x| x.recovered)).sum();
    let moved: f64 = replaced(rails).iter().map(|x| x.abs()).sum();
    let ctl = n * SUSTAINER.controller_per_cycle(d.res.len());
    let ct_v2 = n * (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
    let effs = [SUSTAINER.drive_eff.0, SUSTAINER.drive_eff.1];
    let loss = effs.map(|e| res + (1.0 / e - 1.0) * moved + ctl);
    Eta {
        res,
        delivered: del,
        recovered: rec,
        eta: loss.map(|l| 1.0 - l / ct_v2),
        per_delivered: loss.map(|l| l / del),
    }
}

/// Per phase, the energy its sustainer put in per cycle less the bank's
/// stored-energy change, J: what [`replaced`] must equal.
pub fn sustained(rails: &[Vec<CoCycle>]) -> Vec<f64> {
    rails
        .iter()
        .map(|c| mean(c, &|x| x.sustained - (x.stored.1 - x.stored.0)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::Cx;

    fn cycle(res: f64, delivered: f64, recovered: f64) -> CoCycle {
        CoCycle {
            v: vec![Cx::default(); 10],
            wave: 0.0,
            band: 0.0,
            res,
            delivered,
            recovered,
            block: (0.0, 0.0),
            sustained: res + delivered - recovered,
            stored: (1.0, 1.0),
        }
    }

    #[test]
    fn energy_one_rail_returns_is_not_lost() {
        // two rails: one gives the other 3e-13 J back; by hand
        let stage = crate::bank_trace::Stage::of_data().unwrap();
        let d = crate::bank_cosim_run::design(1, &stage);
        let rails = vec![
            vec![cycle(6e-14, 4.4e-12, 4.0e-12)],
            vec![cycle(6e-14, 1.0e-12, 1.3e-12)],
        ];
        let e = of_rails(&d, &rails);
        let ctl = 2.0 * SUSTAINER.controller.per_update(5) / 4096.0;
        let ct_v2 = 2.0 * (d.c0() + 20e-12) * 0.36;
        // replaced: 6e-14 + 4e-13 and |6e-14 − 3e-13|
        let moved = 4.6e-13 + 2.4e-13;
        for (k, eff) in [0.5, 0.8].into_iter().enumerate() {
            let loss = 1.2e-13 + (1.0 / eff - 1.0) * moved + ctl;
            assert!((e.eta[k] - (1.0 - loss / ct_v2)).abs() < 1e-12, "{e:?}");
            assert!((e.per_delivered[k] - loss / 5.4e-12).abs() < 1e-12, "{e:?}");
        }
        // the account replaces what the sustainers supplied
        for (a, b) in replaced(&rails).iter().zip(sustained(&rails)) {
            assert!((a - b).abs() < 1e-24);
        }
    }
}
