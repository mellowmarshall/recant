//! What the burst decks measured (issue #1068): the ring-up's settling,
//! the steady window's loss, a stop's decay, and the break-even of a burst
//! against ringing on, beside `apps_tank`'s bound ([`Bound`]).
//!
//! **Ring-up fractions.** Per cycle, the node's fundamental amplitude over
//! the target's (the slowest harmonic: the one [`Bound`]'s `τ` is of), and
//! the node's RMS swing over the target wave's (every harmonic). `N_x` is
//! the count of cycles until a fraction reaches `x` and stays
//! ([`settle`]).
//!
//! **Break-even.** A burst pays its ring-up: from cold to cycle `N`, the
//! sustainer's energy (the stored energy, none recovered at the stop, the
//! motional and the data load's loss). Ringing on pays the steady window's
//! energy per idle cycle. The bank's own scope, `apps_tank`'s, leaves out
//! the data load's resistive loss on both sides: the stored energy at `N`
//! plus the motional loss to `N`, against the steady motional loss per
//! cycle. Idle cycles past the break-even favour the burst; bursts repeat
//! at most at `f / N_be` for that.

use crate::bank_burst::{Bench, Bound};
use crate::bank_burst_trace::{CycleStat, Totals, crossing, fall, settle};

/// The 99.3 % level: `1 − e^{−5}`, [`crate::bank_burst::STARTUP_TAUS`]
/// time constants of an exponential ring-up.
pub fn level_993() -> f64 {
    1.0 - (-crate::bank_burst::STARTUP_TAUS).exp()
}

/// The target's fundamental amplitude and RMS swing of bench `b`, V.
pub fn targets(b: &Bench) -> (f64, f64) {
    let d = &b.d;
    let ms: f64 = d.bank.harmonics().map(|k| d.target(k).abs().powi(2)).sum();
    (d.target(1).abs(), (ms / 2.0).sqrt())
}

/// A ring-up's settling.
#[derive(Debug, Clone, PartialEq)]
pub struct Ringup {
    /// Per cycle, the fundamental's fraction of its target.
    pub fund: Vec<f64>,
    /// Per cycle, the RMS swing's fraction of the target's.
    pub rms: Vec<f64>,
    /// `N_95`, `N_99`, `N_99.3` of the fundamental, cycles.
    pub n: [Option<usize>; 3],
    /// `N_99.3` of the RMS swing, cycles.
    pub rms_n993: Option<usize>,
}

impl Ringup {
    /// The settling of `cycles` of bench `b`.
    pub fn of(b: &Bench, cycles: &[CycleStat]) -> Ringup {
        let (tf, tr) = targets(b);
        let fund: Vec<f64> = cycles.iter().map(|c| c.fund / tf).collect();
        let rms: Vec<f64> = cycles.iter().map(|c| c.rms / tr).collect();
        let n = [0.95, 0.99, level_993()].map(|x| settle(&fund, x));
        let rms_n993 = settle(&rms, level_993());
        Ringup {
            fund,
            rms,
            n,
            rms_n993,
        }
    }
}

/// A steady window's means per cycle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steady {
    /// The sustainer's energy, J.
    pub delivered: f64,
    /// Motional loss, J.
    pub motional: f64,
    /// Data load loss, J.
    pub load: f64,
    /// Stored energy above the DC (time average), J.
    pub stored_ac: f64,
}

impl Steady {
    /// The means over the last `window` of `cycles` of bench `b`.
    pub fn of(b: &Bench, cycles: &[CycleStat], window: usize) -> Steady {
        let w = &cycles[cycles.len() - window..];
        let mean = |f: fn(&CycleStat) -> f64| w.iter().map(f).sum::<f64>() / window as f64;
        Steady {
            delivered: mean(|c| c.delivered),
            motional: mean(|c| c.motional),
            load: mean(|c| c.load),
            stored_ac: mean(|c| c.stored_mean) - b.dc_stored(),
        }
    }
}

/// A stop's decay from the steady state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// The fundamental's time to `1/e`, cycles.
    pub tau: Option<f64>,
    /// Cycles until the RMS swing is within 5 % and 1 % of the target's.
    pub n5: Option<usize>,
    /// See [`Stop::n5`].
    pub n1: Option<usize>,
    /// The energies over the run.
    pub totals: Totals,
}

impl Stop {
    /// The decay of `cycles` of bench `b` from the stored energy `stored0`.
    pub fn of(b: &Bench, cycles: &[CycleStat], stored0: f64) -> Stop {
        let r = Ringup::of(b, cycles);
        Stop {
            tau: crossing(&r.fund, (-1.0f64).exp()),
            n5: fall(&r.rms, 0.05),
            n1: fall(&r.rms, 0.01),
            totals: Totals::of(cycles, stored0, cycles.len()),
        }
    }
}

/// The break-even of a burst that rings up for `cycles`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breakeven {
    /// The ring-up, cycles.
    pub cycles: usize,
    /// The sustainer's energy over the ring-up, J.
    pub ringup: f64,
    /// The bank's scope: stored above the DC plus motional loss, J.
    pub bank: f64,
    /// Idle cycles past which the burst wins, the bank's scope.
    pub idle: f64,
    /// The same with the data load's loss on both sides.
    pub idle_all: f64,
    /// The bank's scope's highest burst rate, Hz (`f / idle`).
    pub rate: f64,
}

impl Breakeven {
    /// The break-even of the cold ring-up `cycles` of bench `b` to cycle
    /// `n`, against the steady window `s`.
    pub fn of(b: &Bench, cycles: &[CycleStat], n: usize, s: &Steady) -> Breakeven {
        let t = Totals::of(cycles, 0.0, n);
        let bank = t.stored + t.motional;
        let idle = bank / s.motional;
        Breakeven {
            cycles: n,
            ringup: t.delivered,
            bank,
            idle,
            idle_all: t.delivered / s.delivered,
            rate: b.d.pick.f / idle,
        }
    }
}

/// The burst, measured and bounded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BurstSummary {
    /// `apps_tank`'s bound.
    pub bound: Bound,
    /// The steady window.
    pub steady: Steady,
    /// The break-even at `N_99` and at `N_99.3`.
    pub at: [Breakeven; 2],
}

impl BurstSummary {
    /// The summary of bench `b`'s cold ring-up `cycles` and steady window
    /// `s`; none unless the ring-up settled to 99.3 %.
    pub fn of(b: &Bench, cycles: &[CycleStat], s: Steady) -> Option<BurstSummary> {
        let r = Ringup::of(b, cycles);
        let (n99, n993) = (r.n[1]?, r.n[2]?);
        Some(BurstSummary {
            bound: Bound::of(&b.d),
            steady: s,
            at: [n99, n993].map(|n| Breakeven::of(b, cycles, n, &s)),
        })
    }
}
