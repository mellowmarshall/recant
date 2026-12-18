//! The slice-2 sweep of issue #269 (binary `recant-s2lal --slice2`): the
//! 2LAL functional table, energy per operation against ramp time for S2LAL
//! and 2LAL with the trapezoid and the harmonic clocks of
//! [`crate::harmonic`] (N = 5, 7, 9, 11) into #142's 1–10 MHz regime, the
//! leakage of each family, the waveform/crowbar loss per family and N, and
//! its sensitivity to one resonator's phase and amplitude error
//! ([`crate::lal2_report`] writes them out).
//!
//! **Loss.** For a family, shape and ramp: `ΔE = E(shape) − E(trapezoid)`
//! per operation at the same timing, and the fraction `ΔE / D`, where `D`
//! is the energy the power clock (the 8 phases and, in 2LAL, the helper
//! clamps) delivers per cycle with the trapezoid: the quantity of #142's
//! placeholder row. Harness uncertainty: ±5e-4 of the circulated energy
//! (the harmonic RC check), so fractions under about 0.05% are not
//! resolved.

use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::harmonic::{self, Bank};
use crate::lal2::Family;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Outcome};
use crate::s2lal_cache::Cache;
use crate::s2lal_leakage::{self, Leak};
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use crate::sweep_cache_key;

/// Ramp times of the energy sweep, seconds: 100 ps and 1 ns (the #88
/// range) and 10–100 ns, the reference design's cycles of 100 ns–1 µs
/// (10–1 MHz fundamental; five points for the loss split of
/// [`crate::lal2_split`]).
pub const RAMPS: [f64; 7] = [100e-12, 1e-9, 10e-9, 20e-9, 30e-9, 50e-9, 100e-9];

/// Supply of the energy sweep, volts.
pub const VDD: f64 = 0.7;

/// Flavor of the energy sweep (#88's lower-leakage flavor).
pub const FLAVOR: Flavor = Flavor::Lvt;

/// The cell of the energy sweep.
pub const CELL: Cell = Cell::Buffer;

/// The 2LAL functional table: (flavor, supply) at 1 ns ramps.
pub const FUNCTIONAL: [(Flavor, f64); 3] =
    [(Flavor::Lvt, 0.5), (Flavor::Lvt, 0.7), (Flavor::Slvt, 0.7)];

/// The ramp of the functional table, seconds.
pub const FUNCTIONAL_RAMP: f64 = 1e-9;

/// The order, harmonic and ramp of the error sensitivity (10 MHz).
pub const SENS: (usize, usize, f64) = (7, 3, 10e-9);

/// Phase errors of the sensitivity, degrees of the harmonic.
pub const PHASE_ERRORS: [f64; 4] = [2.0, 5.0, 10.0, 20.0];

/// Amplitude errors of the sensitivity, percent.
pub const AMP_ERRORS: [f64; 2] = [2.0, 5.0];

/// Orders of the windowed (Lanczos) bank.
pub const LANCZOS_ORDERS: [usize; 3] = [7, 9, 11];

/// The harmonic banks of the energy sweep: the plain truncated series at
/// each order, then the Lanczos-windowed bank ([`Bank::lanczos`]).
pub fn banks() -> Vec<Bank> {
    let mut v: Vec<Bank> = harmonic::ORDERS.map(Bank::ideal).to_vec();
    v.extend(LANCZOS_ORDERS.map(Bank::lanczos));
    v
}

/// The clock shapes of the energy sweep: the trapezoid, then [`banks`].
pub fn shapes() -> Vec<Shape> {
    let mut v = vec![Shape::Trapezoid];
    v.extend(banks().into_iter().map(Shape::Harmonic));
    v
}

/// One run.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The family.
    pub family: Family,
    /// The cell.
    pub cell: Cell,
    /// The flavor.
    pub flavor: Flavor,
    /// The clocks.
    pub timing: Timing,
    /// The result.
    pub outcome: Outcome,
}

/// Everything the slice-2 report shows.
#[derive(Debug, Default)]
pub struct Results {
    /// 2LAL functional runs.
    pub functional: Vec<Run>,
    /// The energy sweep.
    pub energy: Vec<Run>,
    /// The error sensitivity runs.
    pub errors: Vec<Run>,
    /// Leakage of [`CELL`] at [`VDD`], [`FLAVOR`], per family.
    pub leak: Vec<(Family, Leak)>,
}

impl Results {
    /// The energy run of `fam`, `shape` and `ramp`.
    pub fn energy_at(&self, fam: Family, shape: &Shape, ramp: f64) -> Option<&Run> {
        self.energy
            .iter()
            .find(|r| r.family == fam && r.timing.shape == *shape && r.timing.ramp == ramp)
    }

    /// The leakage of `fam`.
    pub fn leak_of(&self, fam: Family) -> Option<&Leak> {
        self.leak.iter().find(|l| l.0 == fam).map(|l| &l.1)
    }

    /// `(ΔE per op, ΔE / D)` of `run` against the trapezoid at its timing.
    pub fn loss(&self, run: &Run) -> Option<(f64, f64)> {
        let base = self.energy_at(run.family, &Shape::Trapezoid, run.timing.ramp)?;
        let o = &base.outcome;
        let d = o.power_clock().delivered / o.ops as f64;
        let de = run.outcome.per_op() - o.per_op();
        Some((de, de / d))
    }
}

/// The base cache key of a run (before appending deck and model fingerprints).
fn key(fam: Family, cell: Cell, f: Flavor, t: &Timing) -> String {
    format!(
        "slice2 {} {} {} {} {:e} {:?}{}",
        fam.name(),
        cell.name(),
        f.lib(),
        t.vdd,
        t.ramp,
        t.shape,
        s2lal_bench::flat_suffix(t)
    )
}

/// Run the slice-2 sweep, taking finished runs from `cache`; `log` gets a
/// line per run.
pub fn run_all(tools: &Path, cache: &mut Cache, log: impl Fn(&str)) -> Result<Results, String> {
    let mut r = Results::default();
    let one = |cache: &mut Cache, b: &Bench, cell: Cell, f: Flavor, t: Timing| {
        let fam = b.setup.family;
        let s = b.setup.with_fanout(Fanout::Buffer);
        let d = s2lal_bench::deck(&s, cell, &t, false, false);
        let k = sweep_cache_key::cell_deck_key(&key(fam, cell, f, &t), b.tools(), &s, &t, &d)?;
        let o = cache.outcome(&k, || s2lal_bench::run_deck(b.tools(), &s, cell, &t, &d))?;
        log(&format!(
            "{} {} {} {} {:e} {}: {:.4} aJ, swing {:.4}",
            fam.name(),
            cell.name(),
            f.lib(),
            t.vdd,
            t.ramp,
            t.shape.label(),
            o.per_op() * 1e18,
            o.swing_error
        ));
        Ok::<Run, String>(Run {
            family: fam,
            cell,
            flavor: f,
            timing: t,
            outcome: o,
        })
    };
    for (f, vdd) in FUNCTIONAL {
        let b = Bench::load(tools, f)?.of_family(Family::Lal2);
        for cell in Cell::ALL {
            let run = one(cache, &b, cell, f, Timing::new(vdd, FUNCTIONAL_RAMP))?;
            r.functional.push(run);
        }
    }
    for fam in Family::ALL {
        let b = Bench::load(tools, FLAVOR)?.of_family(fam);
        let lk = sweep_cache_key::cell_leak_key(
            &format!("slice2 leak {} {} {VDD}", fam.name(), CELL.name()),
            &b,
            CELL,
            VDD,
        )?;
        let leak = cache.leak(&lk, || s2lal_leakage::cell(b.tools(), &b.setup, CELL, VDD))?;
        r.leak.push((fam, leak));
        for ramp in RAMPS {
            for shape in shapes() {
                let t = Timing::new(VDD, ramp).with_shape(shape);
                r.energy.push(one(cache, &b, CELL, FLAVOR, t)?);
            }
        }
        let (n, k, ramp) = SENS;
        let banks = PHASE_ERRORS
            .map(|e| Bank::ideal(n).with_phase(k, e))
            .into_iter()
            .chain(AMP_ERRORS.map(|e| Bank::ideal(n).with_amplitude(k, e)));
        for bank in banks {
            let t = Timing::new(VDD, ramp).with_shape(Shape::Harmonic(bank));
            r.errors.push(one(cache, &b, CELL, FLAVOR, t)?);
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;

    fn outcome(phase_delivered: f64, net: f64) -> Outcome {
        let f = |d: f64, r: f64| Flow {
            delivered: d,
            returned: r,
        };
        let mut phases = vec![Flow::default(); 8];
        phases[1] = f(phase_delivered, phase_delivered - net);
        Outcome {
            ops: 2,
            phases,
            data: f(1e-18, 0.0),
            supply: f(0.0, 0.0),
            clamps: f(2e-17, 2e-17),
            swing_error: 0.0,
            worst: String::new(),
            track: None,
            devices: None,
            loads: 0.0,
            transistors: 0,
            points: 0,
        }
    }

    #[test]
    fn loss_against_the_trapezoid() {
        let run = |shape: Shape, o: Outcome| Run {
            family: Family::S2lal,
            cell: CELL,
            flavor: FLAVOR,
            timing: Timing::new(VDD, 1e-8).with_shape(shape),
            outcome: o,
        };
        let bank = Shape::Harmonic(Bank::ideal(9));
        let r = Results {
            energy: vec![
                run(Shape::Trapezoid, outcome(4e-16, 8e-18)),
                run(bank, outcome(4.4e-16, 1.1e-17)),
            ],
            ..Results::default()
        };
        // per op: trapezoid (8 + 1) / 2 = 4.5 aJ, bank (11 + 1) / 2 = 6 aJ;
        // D = (400 + 20) / 2 = 210 aJ of power clock (phases and clamps)
        let (de, f) = r.loss(&r.energy[1]).unwrap();
        assert!((de - 1.5e-18).abs() < 1e-30, "{de}");
        assert!((f - 1.5 / 210.0).abs() < 1e-12, "{f}");
        assert_eq!(r.loss(&r.energy[0]).unwrap().0, 0.0);
        let other = Run {
            timing: Timing::new(VDD, 2e-8).with_shape(bank),
            ..r.energy[1].clone()
        };
        assert!(r.loss(&other).is_none());
    }

    #[test]
    fn sweep_shapes_and_regime() {
        let s = shapes();
        assert_eq!(s.len(), 8);
        assert_eq!(s[0], Shape::Trapezoid);
        assert_eq!(s[4].label(), "N=11");
        assert_eq!(s[6].label(), "N=9 Lanczos");
        assert!(
            crate::lal2_split::FIT_RAMPS
                .iter()
                .all(|r| RAMPS.contains(r))
        );
        // the long ramps span the reference design's 1–10 MHz
        let f = |ramp: f64| 1.0 / Timing::new(VDD, ramp).cycle();
        assert!((f(RAMPS[2]) - 10e6).abs() < 1.0 && (f(RAMPS[6]) - 1e6).abs() < 1e-3);
        let k = key(Family::Lal2, CELL, FLAVOR, &Timing::new(VDD, 1e-8));
        assert!(
            k.starts_with("slice2 2LAL buffer LVT 0.7 1e-8 Trapezoid"),
            "{k}"
        );
    }
}
