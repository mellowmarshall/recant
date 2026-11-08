//! The 7th and 9th harmonics' margins, derived again (issue #370, item 1)
//! by #269's method: the waveform/crowbar loss `ΔE/D` of a 2LAL cell on
//! the harmonic clock ([`crate::lal2_sweep`]'s bench, cell, flavor and
//! supply) against one resonator's phase or amplitude error.
//!
//! **The bank** is #18's: the plain series to the 9th harmonic
//! ([`crate::bank::ORDER`]), at the two #290 picks' cycles (10 and
//! 1 MHz). Each run gives harmonic `k` one error from [`PHASE_ERRORS`] or
//! [`AMP_ERRORS`]; the 3rd harmonic's runs are the reference.
//!
//! **The rule.** #18's 2° is #269's smallest measured step on the 3rd
//! harmonic (2° raised `ΔE/D` from 6.4 to 7.8% at N = 7), and its 2% is
//! "the same 2%" (a +2% amplitude error on the 3rd lowers `ΔE/D` here, so
//! it is not a cost to match). Here a harmonic's margin, in phase and in
//! amplitude, is the error that raises `ΔE/D` above the error-free bank by
//! as much as the 3rd harmonic's 2° does in the same runs ([`margin`]:
//! linear between the measured errors, from 0 at no error); none if no
//! measured error reaches it. A run that breaks the cell's function is
//! past every margin. The
//! in-band wave margin ([`crate::bank_lock::WAVE_MARGIN`]) bounds an error
//! too: [`wave_bound`] gives the error that alone moves the wave by it.
//! The harness resolves `ΔE/D` to about ±5e-4 ([`crate::lal2_sweep`]).

use crate::clocks::{Shape, Timing};
use crate::harmonic::{self, Bank};
use crate::lal2::Family;
use crate::lal2_sweep::{CELL, FLAVOR, VDD};
use crate::s2lal_bench::Outcome;
use crate::s2lal_cache::Cache;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use std::path::Path;
use std::sync::Mutex;

/// The margins this rule gives the 7th and 9th harmonics at the 10 MHz
/// pick (`tests/bank_margin.rs`, printed; the 1 MHz pick's are within
/// 1°): harmonic, phase (degrees), amplitude (fraction). The 9th's
/// amplitude never reached the cost: 20% is the largest measured error
/// below it either way. The other harmonics keep #18's 2° and 2%.
pub const DERIVED: [(usize, f64, f64); 2] = [(7, 11.0, 0.10), (9, 36.0, 0.20)];

/// The harmonics measured: the 3rd (the reference), the 7th and the 9th.
pub const HARMONICS: [usize; 3] = [3, 7, 9];

/// Phase errors, degrees of the harmonic.
pub const PHASE_ERRORS: [f64; 5] = [2.0, 5.0, 10.0, 20.0, 45.0];

/// Amplitude errors, percent.
pub const AMP_ERRORS: [f64; 6] = [-20.0, -5.0, 2.0, 5.0, 20.0, 50.0];

/// The ramps of the two #290 picks (10 and 1 MHz), seconds.
pub const RAMPS: [f64; 2] = [10e-9, 100e-9];

/// One resonator's error.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// None: the plain bank.
    None,
    /// Harmonic `k`'s phase, degrees.
    Phase(usize, f64),
    /// Harmonic `k`'s amplitude, percent.
    Amp(usize, f64),
}

impl Error {
    /// Every error of one ramp: none, then per harmonic the phase and the
    /// amplitude errors.
    pub fn all() -> Vec<Error> {
        let mut v = vec![Error::None];
        for k in HARMONICS {
            v.extend(PHASE_ERRORS.map(|e| Error::Phase(k, e)));
            v.extend(AMP_ERRORS.map(|e| Error::Amp(k, e)));
        }
        v
    }

    /// The bank with this error.
    pub fn bank(self) -> Bank {
        let b = Bank::ideal(crate::bank::ORDER);
        match self {
            Error::None => b,
            Error::Phase(k, e) => b.with_phase(k, e),
            Error::Amp(k, e) => b.with_amplitude(k, e),
        }
    }
}

/// One run: the ramp, the error, the cell's outcome.
#[derive(Debug, Clone)]
pub struct Point {
    /// The ramp, s.
    pub ramp: f64,
    /// The error (`None` for the trapezoid, `Some(Error::None)` for the
    /// plain bank).
    pub error: Option<Error>,
    /// The outcome.
    pub outcome: Outcome,
}

/// The cache key of a run at timing `t`.
fn key(t: &Timing) -> String {
    format!(
        "margin {} {} {} {} {:e} {:?}",
        Family::Lal2.name(),
        CELL.name(),
        FLAVOR.lib(),
        t.vdd,
        t.ramp,
        t.shape
    )
}

/// Every run at the ramps `ramps`: the trapezoid and each of
/// [`Error::all`], through the cache `dir/margin.tsv`; the runs that are
/// not cached run at once, each admitted by the process's ngspice budget.
pub fn measure(tools: &Path, dir: &Path, ramps: &[f64]) -> Result<Vec<Point>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let cache = Mutex::new(Cache::open(Some(dir.join("margin.tsv")))?);
    let b = Bench::load(tools, FLAVOR)?.of_family(Family::Lal2);
    let mut jobs = Vec::new();
    for &ramp in ramps {
        jobs.push((ramp, None));
        jobs.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
    }
    const MISS: &str = "not cached";
    std::thread::scope(|s| {
        let hs: Vec<_> = jobs
            .iter()
            .map(|&(ramp, error)| {
                let (b, cache) = (&b, &cache);
                s.spawn(recant_meter::carry(move || {
                    let shape = error.map_or(Shape::Trapezoid, |e| Shape::Harmonic(e.bank()));
                    let t = Timing::new(VDD, ramp).with_shape(shape);
                    let k = key(&t);
                    let lock = || cache.lock().expect("the cache");
                    let hit = lock().outcome(&k, || Err(MISS.into()));
                    let outcome = match hit {
                        Ok(o) => o,
                        Err(e) if e == MISS => {
                            let o = b.run(CELL, &t, Fanout::Buffer, false, false)?;
                            lock().outcome(&k, || Ok(o))?
                        }
                        Err(e) => return Err(e),
                    };
                    Ok(Point {
                        ramp,
                        error,
                        outcome,
                    })
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a margin run"))
            .collect()
    })
}

/// `ΔE/D` of `p` against the trapezoid at its ramp in `pts` (#269's
/// [`crate::lal2_sweep::Results::loss`]).
pub fn loss(pts: &[Point], p: &Point) -> Option<f64> {
    let base = pts.iter().find(|x| x.ramp == p.ramp && x.error.is_none())?;
    let o = &base.outcome;
    let d = o.power_clock().delivered / o.ops as f64;
    Some((p.outcome.per_op() - o.per_op()) / d)
}

/// The rise of `ΔE/D` over the plain bank of the run with `e` at `ramp`.
pub fn rise(pts: &[Point], ramp: f64, e: Error) -> Option<f64> {
    let at = |e: Error| {
        pts.iter()
            .find(|x| x.ramp == ramp && x.error == Some(e))
            .and_then(|p| loss(pts, p))
    };
    Some(at(e)? - at(Error::None)?)
}

/// The smallest error at which the rise reaches `cost`, linear between the
/// measured `(error, rise)` points `curve` (sorted by |error|, the rise 0
/// at no error); `None` if no point reaches it.
pub fn margin(curve: &[(f64, f64)], cost: f64) -> Option<f64> {
    let mut prev = (0.0, 0.0);
    for &(e, r) in curve {
        if r >= cost {
            let f = (cost - prev.1) / (r - prev.1);
            return Some(prev.0 + f * (e - prev.0));
        }
        prev = (e, r);
    }
    None
}

/// The error of harmonic `k` alone that moves the wave by `wave` (fraction
/// of the swing), for ramp fraction `rc`: a phase error `φ` moves it by up
/// to `2 a_k sin(φ/2)`, an amplitude error `e` by `a_k e` (`a_k` the
/// trapezoid's coefficient, [`harmonic::coefficient`]). Degrees and
/// percent; `None` where no error does.
pub fn wave_bound(k: usize, rc: f64, wave: f64) -> (Option<f64>, f64) {
    let a = harmonic::coefficient(rc, k).abs();
    let s = wave / (2.0 * a);
    let phase = (s <= 1.0).then(|| 2.0 * s.asin().to_degrees());
    (phase, 100.0 * wave / a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_margin_is_where_the_rise_reaches_the_cost() {
        let curve = [(2.0, 0.001), (5.0, 0.004), (10.0, 0.02)];
        // between the first two points
        assert!((margin(&curve, 0.0025).unwrap() - 3.5).abs() < 1e-12);
        // below the first point, from 0 at no error
        assert!((margin(&curve, 0.0005).unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(margin(&curve, 0.05), None);
        // a rise that falls before it climbs: the first crossing
        let dip = [(2.0, -0.001), (5.0, 0.003)];
        let m = margin(&dip, 0.001).unwrap();
        assert!((m - (2.0 + 3.0 * 0.5)).abs() < 1e-12, "{m}");
    }

    #[test]
    fn the_wave_bound_inverts_the_harmonics_deviation() {
        let rc = 0.1;
        for k in [3, 9] {
            let (p, a) = wave_bound(k, rc, 0.011);
            let ak = harmonic::coefficient(rc, k).abs();
            assert!((ak * a / 100.0 - 0.011).abs() < 1e-12);
            let p = p.unwrap().to_radians();
            assert!((2.0 * ak * (p / 2.0).sin() - 0.011).abs() < 1e-12);
        }
        // a wave margin above twice the coefficient: no phase error alone
        assert!(wave_bound(9, rc, 0.5).0.is_none());
    }

    #[test]
    fn every_error_is_one_resonator_of_the_banks_order() {
        let all = Error::all();
        assert_eq!(all.len(), 1 + HARMONICS.len() * (5 + 6));
        assert!(all[0].bank().is_ideal());
        let b = Error::Phase(9, 5.0).bank();
        assert_eq!(b.n, crate::bank::ORDER);
        assert_eq!(b.phase_deg[4], 5.0);
        assert_eq!(Error::Amp(7, -5.0).bank().amp_pct[3], -5.0);
    }
}
