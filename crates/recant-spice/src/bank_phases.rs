//! All eight phases banked in one ngspice deck (issue #295, the 8-phase
//! item): each phase's rail is #18's bank (the same design, shifted to its
//! phase), the real block's stages draw from and return to their own
//! phases, and the rest of each rail is #18's R–C. The energy the block
//! takes from one rail and gives back on another now flows through the
//! banks inside the simulation.
//!
//! **The split.** One set of `R` block copies carries every rail
//! ([`crate::bank_cosim::Split::new`] on [`crate::bank_cosim::PHASE`], the
//! busiest rail); each copy is the whole block, so on
//! each other phase it is the same `R` copies of that phase's measured load
//! ([`crate::bank_cosim::Split::sharing`]) and the rest of the rail is
//! #18's R–C, `C_REF − R·C_blk,p` (`C_blk,p` the block's equivalent
//! capacitance on phase `p`: its reactive current at the fundamental, for
//! the random pattern). So every bank sees #18's load at the fundamental;
//! the real cells are half of φ3's rail and less of the others.
//!
//! **The drives** are each phase's settled drive for the pattern's measured
//! mean current on that phase ([`crate::bank_cosim::Drive::locked`]).
//!
//! **η** ([`of_rails`]): per phase, #18's account: motional loss plus the
//! driver's loss on the energy that phase's sustainer replaces (the
//! motional loss plus the rail load's net energy), plus the controller;
//! summed over the eight phases, over eight `C_T V²` (#142's basis) and
//! over the energy delivered to all eight rail loads. No net energy is
//! counted twice or dropped: what leaves one rail and returns on another
//! lowers the second rail's replaced energy. Three driver conventions
//! ([`Drivers`]): one driver per phase charged `(1/e − 1)|x|` both ways
//! (#304's, the conservative one), one driver per phase that takes energy
//! back at `(1 − e)|x|`, and one driver shared by all phases (the phases'
//! exchange is free: `(1/e − 1)|Σ x|`).
//!
//! **Traps** (issue #398, [`crate::bank_even::with_traps`]): a bank with
//! even-harmonic traps starts each rail at the rail model's even steady
//! state ([`crate::bank_cosim_deck::Rail::even`]).
//!
//! **Ideal parts.** The helper clamps and the slice's inputs stay ideal
//! sources on the bank's target wave.

use crate::bank::{C_REF, Design};
use crate::bank_cosim::{self as bc, CoCycle, Drive, Pattern, Split};
use crate::bank_cosim_coupled::{Banked, cosim_job};
use crate::bank_cosim_jobs::{Block, Ctx, block_of, through_with};
use crate::bank_cosim_run::Eta;
use crate::bank_even::{self as be, EVENS};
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
    rails_with(d, blocks, p, tau, None)
}

/// [`rails`] with the replicas set to `replicas` if given (issue #754
/// Gate 2: a block of another load at the pre-registered replicas).
pub fn rails_with(
    d: &Design,
    blocks: &[Block],
    p: Pattern,
    tau: f64,
    replicas: Option<usize>,
) -> Result<Vec<Banked>, String> {
    let random = block_of(blocks, Pattern::Random);
    let mut lead = Split::new(d, bc::mean_current(&random.cycles)[1], tau);
    if let Some(r) = replicas {
        lead.replicas = r;
    }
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
            // a bank with traps starts at the rail model's even steady state
            // (issue #398; the traps' envelope is hundreds of cycles)
            let even = d.res.iter().any(|r| r.k % 2 == 0).then(|| {
                EVENS.map(|k| {
                    be::voltage(be::rail_y(d, &split, tau, &[], k), split.replicas, mean[k])
                })
            });
            Ok(Banked {
                ph,
                drive: Drive::locked(d, &split, &mean),
                split,
                control: None,
                even,
            })
        })
        .collect()
}

/// The 8-phase co-simulations of `patterns` over `waves` waves at the
/// pick of `cx`, through the run store `dir`: the code's window, cycles
/// `1 … waves`, which ends with the run ([`measure_window`] with `0`).
pub fn measure(
    cx: &Ctx,
    dir: &Path,
    blocks: &[Block],
    patterns: &[Pattern],
    waves: usize,
) -> Result<Vec<Eight>, String> {
    measure_window(cx, dir, blocks, patterns, (waves, 0))
}

/// [`measure`] on a run `after` waves longer, over the same cycles
/// `1 … waves` (issue #520: with `1` the window ends one cycle before the
/// run, whose last cycle lacks two driven inputs' next pulse). The longer
/// run is the deck of a `waves + after` run, stored under that deck.
pub fn measure_window(
    cx: &Ctx,
    dir: &Path,
    blocks: &[Block],
    patterns: &[Pattern],
    (waves, after): (usize, usize),
) -> Result<Vec<Eight>, String> {
    let all: Vec<Vec<Banked>> = patterns
        .iter()
        .map(|&p| rails(&cx.design, blocks, p, cx.stage.tau))
        .collect::<Result<_, _>>()?;
    let jobs = patterns
        .iter()
        .zip(&all)
        .map(|(&p, r)| cosim_job(cx, r, (p, waves + after), "eight-phase locked"))
        .collect::<Result<Vec<_>, _>>()?;
    let runs = through_with(dir, cx.ro_store.as_deref(), jobs)?;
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

/// How the phases' sustainers are driven (module notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drivers {
    /// One per phase, charged `(1/e − 1)|x|` for what it supplies or takes
    /// back (#304's convention, the conservative one).
    Each,
    /// One per phase, taking energy back at `(1 − e)|x|`.
    TakeBack,
    /// One shared by all phases: their exchange is free.
    Shared,
}

/// The 8-phase account with `drivers` (module notes): the sums over the
/// phases of the motional loss, the delivered and the recovered energy per
/// cycle, and η over eight `C_T V²` and over the delivered energy.
pub fn of_rails(d: &Design, rails: &[Vec<CoCycle>], drivers: Drivers) -> Eta {
    let n = rails.len() as f64;
    let res: f64 = rails.iter().map(|c| mean(c, &|x| x.res)).sum();
    let del: f64 = rails.iter().map(|c| mean(c, &|x| x.delivered)).sum();
    let rec: f64 = rails.iter().map(|c| mean(c, &|x| x.recovered)).sum();
    let x = replaced(rails);
    let ctl = n * SUSTAINER.controller_per_cycle(d.res.len());
    let ct_v2 = n * (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
    let effs = [SUSTAINER.drive_eff.0, SUSTAINER.drive_eff.1];
    let driver = |e: f64| -> f64 {
        match drivers {
            Drivers::Each => (1.0 / e - 1.0) * x.iter().map(|v| v.abs()).sum::<f64>(),
            Drivers::TakeBack => x
                .iter()
                .map(|&v| {
                    if v >= 0.0 {
                        (1.0 / e - 1.0) * v
                    } else {
                        (1.0 - e) * -v
                    }
                })
                .sum(),
            Drivers::Shared => (1.0 / e - 1.0) * x.iter().sum::<f64>().abs(),
        }
    };
    let loss = effs.map(|e| res + driver(e) + ctl);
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
        let e = of_rails(&d, &rails, Drivers::Each);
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
        // taking back at (1 − e), and one shared driver: by hand
        let back = of_rails(&d, &rails, Drivers::TakeBack);
        let shared = of_rails(&d, &rails, Drivers::Shared);
        for (k, eff) in [0.5, 0.8].into_iter().enumerate() {
            let tb = 1.2e-13 + (1.0 / eff - 1.0) * 4.6e-13 + (1.0 - eff) * 2.4e-13 + ctl;
            let sh = 1.2e-13 + (1.0 / eff - 1.0) * 2.2e-13 + ctl;
            assert!((back.eta[k] - (1.0 - tb / ct_v2)).abs() < 1e-12, "{back:?}");
            assert!(
                (shared.eta[k] - (1.0 - sh / ct_v2)).abs() < 1e-12,
                "{shared:?}"
            );
            assert!(shared.eta[k] > back.eta[k] && back.eta[k] > e.eta[k]);
        }
    }

    fn outcome() -> Outcome {
        let flow = crate::energy::Flow::default();
        Outcome {
            cycles: 1,
            clocks: flow,
            clamps: flow,
            supply: flow,
            gated: flow,
            extra: flow,
            loads: 0.0,
            start: 0.0,
            points: 0,
            units: Vec::new(),
            by_cycle: Vec::new(),
        }
    }

    #[test]
    fn each_rail_carries_its_own_phases_load() {
        // a block that is an R–C of a different capacitance on each phase:
        // every rail's copies carry that phase's own load, and copies plus
        // rest make C_REF
        let stage = crate::bank_trace::Stage::of_data().unwrap();
        let d = crate::bank_cosim_run::design(1, &stage);
        let c = |ph: usize| (3.0 + ph as f64) * 1e-15;
        let cycles = |ph: usize| {
            let blk = crate::bank::Load {
                c: c(ph),
                tau: stage.tau,
            };
            let mut i = vec![Cx::default(); crate::bank::ORDER + 1];
            for k in d.bank.harmonics() {
                i[k] = blk.y(d.w(k)) * d.target(k);
            }
            vec![bc::BlockCycle {
                i,
                delivered: 0.0,
                recovered: 0.0,
            }]
        };
        let random = Block {
            pattern: Pattern::Random,
            outcome: outcome(),
            cycles: cycles(bc::PHASE),
            rails: (0..TICKS).map(cycles).collect(),
        };
        let r = rails(&d, &[random], Pattern::Random, stage.tau).unwrap();
        let copies = (0.5 * C_REF / c(bc::PHASE)).round() as usize;
        assert_eq!(r.len(), TICKS);
        for (ph, b) in r.iter().enumerate() {
            assert_eq!((b.ph, b.split.replicas), (ph, copies));
            let cb = b.split.c_block;
            assert!((cb / c(ph) - 1.0).abs() < 2e-3, "φ{ph}: {cb:e}");
            let total = b.split.replicas as f64 * c(ph) + b.split.rest.c;
            assert!((total / C_REF - 1.0).abs() < 2e-3, "φ{ph}: {total:e}");
        }
    }
}
