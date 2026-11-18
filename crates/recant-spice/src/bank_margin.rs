//! The harmonic margins, derived again (issue #370, item 1) by #269's
//! method: the waveform/crowbar loss `ΔE/D` of a 2LAL cell on the
//! harmonic clock ([`crate::lal2_sweep`]'s bench, cell, flavor and supply)
//! against one resonator's phase or amplitude error, and against the even
//! harmonics a real block puts on a rail.
//!
//! **The bank** is #18's: the plain series to the 9th harmonic
//! ([`crate::bank::ORDER`]), at the two #290 picks' cycles (10 and
//! 1 MHz). Each run gives harmonic `k` one error from [`PHASE_ERRORS`] or
//! [`AMP_ERRORS`] (both signs); the 3rd harmonic's runs are the reference.
//! The even runs add the measured even harmonics ([`EVEN`], [`evens`]).
//!
//! **The rule.** #18's 2° is #269's smallest measured step on the 3rd
//! harmonic (2° raised `ΔE/D` from 6.4 to 7.8% at N = 7). Here a
//! harmonic's margin, in phase and in amplitude and for each sign, is the
//! error that raises `ΔE/D` above the error-free bank by as much as the
//! 3rd harmonic's +2° does in the same runs ([`margin`]: linear between
//! the measured errors, from 0 at no error); none if no measured error
//! reaches it. A run that breaks the cell's function is past every margin.
//! The in-band wave margin ([`crate::bank_lock::WAVE_MARGIN`]) bounds an
//! error too: [`wave_bound`] gives the error that alone moves the wave by
//! it. The harness resolves `ΔE/D` to about ±5e-4 ([`crate::lal2_sweep`]).
//!
//! **The costs are per harmonic, and they add.** Each margin is for one
//! harmonic in error alone. With the 7th and the 9th each at its phase
//! margin at once ([`BOTH`]), the rise is 1.3–1.4 times the sum of the two
//! single rises: harmonics at their margins together cost more than the
//! 3rd's 2°.
//!
//! **The old window** (issue #517): [`measure`], [`measure_jobs`] and
//! [`measure_on`] measure the bench's second pass, which ends with the run
//! and holds the end effect on the bank's wave ([`crate::bank_steady`]):
//! their rows are the end-effect record. New code measures a
//! non-trapezoid wave through [`crate::cell_steady`] only
//! ([`crate::steady_margins`] for these runs on steady cycles).

use crate::asap7::Flavor;
use crate::bank::{Cx, Design};
use crate::clocks::{Shape, Timing};
use crate::deck::Tools;
use crate::harmonic::{self, Bank, Even};
use crate::lal2::Family;
use crate::lal2_sweep::{CELL, FLAVOR, VDD};
use crate::s2lal_bench::Outcome;
use crate::s2lal_cache::Cache;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use std::path::Path;
use std::sync::Mutex;

/// The margins this rule gives on #269's bench, `LVT 0.70 V`
/// (`Bench::load`; issue #506: the picks' own devices are
/// [`crate::bank_margins::DEVICES`]), on steady cycles at `tick/3200` (issue
/// #520, `tests/steady_lvt.rs`, [`crate::steady_lvt`]): per harmonic, phase
/// (degrees) and amplitude (fraction), the smaller of the two signs and of
/// the two picks' ramps (the same at both). The 3rd's phase is its own by
/// the rule (±2.0°) and its amplitude #18's 2 % (the rule gives 2.2 %, as
/// #383 kept 2 % against 2.1 %); the 9th's amplitude never reaches the
/// cost, and 20 % is the largest measured error (a ceiling). The 1st keeps
/// #18's 2° and 2% (not measured). The old window's: [`END_EFFECT`] (the
/// 7th's phase 10.7°, the 9th's 34.7°).
pub const DERIVED: [(usize, f64, f64); 4] = [
    (3, 2.0, 0.02),
    (5, 4.2, 0.042),
    (7, 11.0, 0.099),
    (9, 36.4, 0.20),
];

/// #383's [`DERIVED`] on the old window (issue #520): the margins of
/// #269's bench as merged before #520, whose window ends with the run and
/// holds the end effect ([`crate::bank_steady`]). The loop's step scale
/// ([`crate::bank_relock::STEPS`]) keeps them: they are keyed into its
/// stored runs.
pub const END_EFFECT: [(usize, f64, f64); 4] = [
    (3, 2.0, 0.02),
    (5, 4.2, 0.042),
    (7, 10.7, 0.099),
    (9, 34.7, 0.20),
];

/// The harmonics measured: the 3rd (the reference), the 5th, the 7th and
/// the 9th.
pub const HARMONICS: [usize; 4] = [3, 5, 7, 9];

/// Phase errors, degrees of the harmonic.
pub const PHASE_ERRORS: [f64; 10] = [-45.0, -20.0, -10.0, -5.0, -2.0, 2.0, 5.0, 10.0, 20.0, 45.0];

/// Amplitude errors, percent.
pub const AMP_ERRORS: [f64; 7] = [-20.0, -5.0, -2.0, 2.0, 5.0, 20.0, 50.0];

/// The even harmonics measured on a rail: the plain block's φ5 in the
/// 8-phase run of `tests/bank_balance.rs` (the largest; the mean over its
/// 20 cycles, printed): 8.664 mV ∠96.7°, 5.124 mV ∠−82.4° and 2.199 mV
/// ∠94.4° at harmonics 2, 4 and 6, fractions of its 0.7 V. The balanced
/// block's largest (φ5) is 0.79–0.85 of them.
pub const EVEN: Even = Even {
    amp: [8.664e-3 / 0.7, 5.124e-3 / 0.7, 2.199e-3 / 0.7],
    phase: [
        96.7 * std::f64::consts::PI / 180.0,
        -82.4 * std::f64::consts::PI / 180.0,
        94.4 * std::f64::consts::PI / 180.0,
    ],
};

/// The even-harmonic runs: each harmonic alone and all three, at 1× and
/// 2× [`EVEN`], and all three at 1× with every phase turned by 90°, 180°
/// and 270°.
pub fn evens() -> Vec<Even> {
    let mut v = Vec::new();
    for s in [1.0, 2.0] {
        v.extend((0..3).map(|i| EVEN.only(i).scale(s)));
        v.push(EVEN.scale(s));
    }
    v.extend([1.0, 2.0, 3.0].map(|q| EVEN.turned(q * std::f64::consts::FRAC_PI_2)));
    v
}

/// The errors of the combined run: the 7th and 9th harmonics at once, each
/// at its phase margin (do the costs add?).
pub const BOTH: [(usize, f64); 2] = [(7, 11.0), (9, 36.0)];

/// The ramps of the two #290 picks (10 and 1 MHz), seconds.
pub const RAMPS: [f64; 2] = [10e-9, 100e-9];

/// One resonator's error.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// None: the plain bank.
    None,
    /// Harmonic `k`'s phase, degrees.
    Phase(usize, f64),
    /// Harmonic `k`'s amplitude, percent.
    Amp(usize, f64),
    /// The plain bank plus even harmonics.
    Even(Even),
    /// The plain bank plus each phase's own even harmonics (`φ0..φ7`, issue #478).
    Evens([Even; crate::clocks::TICKS]),
    /// Several harmonics' phases at once, degrees ([`BOTH`]).
    Phases(&'static [(usize, f64)]),
    /// A whole waveform target (issue #510: a candidate of the search).
    Target(Bank),
    /// Every harmonic of the margin set `set` at once (issue #383, item
    /// 4; the set: issue #506): its phase at `phase` times its phase
    /// margin and its amplitude at `amp` times its amplitude margin (0:
    /// none), each sign turned for harmonic `n` where bit `n` of `pflip`
    /// (phase) or `aflip` (amplitude) is set (bit 0: the 3rd).
    Joint {
        /// The margins ([`DERIVED`] on #269's bench).
        set: crate::bank_margins::Set,
        /// The fraction of each phase margin.
        phase: f64,
        /// The fraction of each amplitude margin.
        amp: f64,
        /// The harmonics whose phase sign is turned.
        pflip: u8,
        /// The harmonics whose amplitude sign is turned.
        aflip: u8,
    },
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
        v.extend(evens().into_iter().map(Error::Even));
        v.push(Error::Phases(&BOTH));
        v
    }

    /// The clock shape with this error.
    pub fn shape(self) -> Shape {
        match self {
            Error::Even(e) => Shape::Even(self.bank(), e),
            Error::Evens(es) => Shape::Evens(self.bank(), es),
            _ => Shape::Harmonic(self.bank()),
        }
    }

    /// The bank with this error.
    pub fn bank(self) -> Bank {
        let b = Bank::ideal(crate::bank::ORDER);
        match self {
            Error::None => b,
            Error::Phase(k, e) => b.with_phase(k, e),
            Error::Amp(k, e) => b.with_amplitude(k, e),
            Error::Even(_) | Error::Evens(_) => b,
            Error::Phases(p) => p.iter().fold(b, |b, &(k, e)| b.with_phase(k, e)),
            Error::Target(t) => t,
            Error::Joint {
                set,
                phase,
                amp,
                pflip,
                aflip,
            } => set.iter().enumerate().fold(b, |b, (n, &(k, deg, a))| {
                let sg = |flip: u8, s: f64| if flip >> n & 1 == 1 { -s } else { s };
                let b = if phase != 0.0 {
                    b.with_phase(k, sg(pflip, phase) * deg)
                } else {
                    b
                };
                if amp != 0.0 {
                    b.with_amplitude(k, sg(aflip, amp) * 100.0 * a)
                } else {
                    b
                }
            }),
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

/// The cache key of a run at timing `t` on `flavor`.
fn key_on(flavor: Flavor, t: &Timing) -> String {
    format!(
        "margin {} {} {} {} {:e} {:?}{}",
        Family::Lal2.name(),
        CELL.name(),
        flavor.lib(),
        t.vdd,
        t.ramp,
        t.shape,
        crate::s2lal_bench::flat_suffix(t)
    )
}

/// The cache key of a run at timing `t` on the bench's card `card`:
/// [`key_on`] on [`FLAVOR`] and, for a card that is not kept, its fingerprint (issue #494).
pub fn card_key(t: &Timing, card: &str) -> String {
    card_key_on(FLAVOR, t, card)
}

/// [`card_key`] on `flavor` (issue #502: the bench on a pick's own flavor
/// and supply).
pub fn card_key_on(flavor: Flavor, t: &Timing, card: &str) -> String {
    key_on(flavor, t) + &crate::bank_card_key::suffix(card)
}

/// [`card_key_on`] with largest simulator step `tmax` (s) and bench suffix
/// `bench_sfx` (empty on [`crate::bank_card_key::KEPT_BENCHES`] and stored
/// steps, preserving key version 1; issue #586).
pub fn card_key_at(flavor: Flavor, t: &Timing, tmax: f64, bench_sfx: &str, card: &str) -> String {
    let tsfx = crate::s2lal_bench::tmax_suffix(crate::s2lal_bench::stored_tmax(t), tmax);
    format!(
        "{}{tsfx}{bench_sfx}{}",
        key_on(flavor, t),
        crate::bank_card_key::suffix(card)
    )
}

/// Every run at the ramps `ramps`: the trapezoid and each of
/// [`Error::all`], through the cache `dir/margin.tsv`; the runs that are
/// not cached run at once, each admitted by the process's ngspice budget.
pub fn measure(tools: &Path, dir: &Path, ramps: &[f64]) -> Result<Vec<Point>, String> {
    let mut jobs = Vec::new();
    for &ramp in ramps {
        jobs.push((ramp, None));
        jobs.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
    }
    measure_jobs(tools, dir, &jobs)
}

/// The runs `jobs` (ramp, error; `None` the trapezoid) through the cache
/// `dir/margin.tsv`, as [`measure`] (issue #383: the even residuals and
/// the joint errors).
pub fn measure_jobs(
    tools: &Path,
    dir: &Path,
    jobs: &[(f64, Option<Error>)],
) -> Result<Vec<Point>, String> {
    let b = Bench::load(tools, FLAVOR)?.of_family(Family::Lal2);
    measure_on(&b, (FLAVOR, VDD), dir, jobs)
}

/// The store keys of the runs `jobs` on a bench of `flavor` at supply
/// `vdd` whose tools are `tools`: each run's [`card_key_on`] with the
/// model text of `tools` (the card and, when it is not the kept one, the
/// BSIM-CMG binary: [`crate::bank_card_key::model_text`]).
pub fn bench_keys(
    tools: &Tools,
    (flavor, vdd): (Flavor, f64),
    jobs: &[(f64, Option<Error>)],
) -> Result<Vec<String>, String> {
    bench_keys_at(tools, (flavor, vdd), jobs, crate::s2lal_bench::tmax)
}

/// [`bench_keys`] with step rule `tmax_of`.
pub fn bench_keys_at(
    tools: &Tools,
    (flavor, vdd): (Flavor, f64),
    jobs: &[(f64, Option<Error>)],
    tmax_of: fn(&Timing) -> f64,
) -> Result<Vec<String>, String> {
    let card = crate::bank_card_key::model_text(tools)?;
    Ok(jobs
        .iter()
        .map(|&(ramp, error)| {
            let t = Timing::new(vdd, ramp).with_shape(error.map_or(Shape::Trapezoid, Error::shape));
            card_key_at(flavor, &t, tmax_of(&t), "", &card)
        })
        .collect())
}

/// Store keys of `jobs` on `b` (checked for 2LAL family and `flavor`),
/// including step `tmax_of` and [`crate::bank_card_key::bench_suffix`] (#586).
pub fn bench_keys_on_at(
    b: &Bench,
    (flavor, vdd): (Flavor, f64),
    jobs: &[(f64, Option<Error>)],
    tmax_of: fn(&Timing) -> f64,
) -> Result<Vec<String>, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    Ok(jobs
        .iter()
        .map(|&(ramp, error)| {
            let t = Timing::new(vdd, ramp).with_shape(error.map_or(Shape::Trapezoid, Error::shape));
            card_key_at(flavor, &t, tmax_of(&t), &bsfx, &card)
        })
        .collect())
}

/// [`measure_jobs`] on the bench `b` (a 2LAL bench: its cell is [`CELL`]
/// at fan-out [`Fanout::Buffer`]) of `flavor` at supply `vdd`. Issue
/// #502: the `1 MHz` pick's own bench, `SRAM 0.60 V` on the block's
/// calibrated devices and card ([`crate::vdd_flavor::bench`]). The even
/// amplitudes are fractions of the supply, so the same [`Even`] is the
/// same share of the swing on every supply.
pub fn measure_on(
    b: &Bench,
    (flavor, vdd): (Flavor, f64),
    dir: &Path,
    jobs: &[(f64, Option<Error>)],
) -> Result<Vec<Point>, String> {
    measure_on_at(b, (flavor, vdd), dir, jobs, crate::s2lal_bench::tmax)
}

/// [`measure_on`] with step rule `tmax_of` shared between the store key and
/// the transient run (#586).
pub fn measure_on_at(
    b: &Bench,
    (flavor, vdd): (Flavor, f64),
    dir: &Path,
    jobs: &[(f64, Option<Error>)],
    tmax_of: fn(&Timing) -> f64,
) -> Result<Vec<Point>, String> {
    let keys = bench_keys_on_at(b, (flavor, vdd), jobs, tmax_of)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let cache = Mutex::new(Cache::open(Some(dir.join("margin.tsv")))?);
    const MISS: &str = "not cached";
    std::thread::scope(|s| {
        let hs: Vec<_> = jobs
            .iter()
            .zip(&keys)
            .map(|(&(ramp, error), k)| {
                let cache = &cache;
                s.spawn(recant_meter::carry(move || {
                    let shape = error.map_or(Shape::Trapezoid, Error::shape);
                    let t = Timing::new(vdd, ramp).with_shape(shape);
                    let step = tmax_of(&t);
                    let k = k.clone();
                    let lock = || cache.lock().expect("the cache");
                    let hit = lock().outcome(&k, || Err(MISS.into()));
                    let outcome = match hit {
                        Ok(o) => o,
                        Err(e) if e == MISS => {
                            let su = b.setup.with_fanout(Fanout::Buffer);
                            let d = crate::s2lal_bench::deck(&su, CELL, &t, false, false);
                            let o = crate::s2lal_bench::run_deck_at(
                                b.tools(),
                                &su,
                                CELL,
                                &t,
                                &d,
                                &[],
                                step,
                            )?
                            .0;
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

/// Points per cycle of [`band`].
const BAND_POINTS: usize = 4096;

/// The in-band wave error of a cycle with harmonics `v` (`0 ..= ORDER`,
/// [`crate::bank_cosim::CoCycle::v`]) against the target, fraction of
/// `Vdd`: all harmonics, or (`odd`) the mean and the odd ones only. The
/// bank drives only the mean and the odd harmonics; the even ones on a
/// rail come from its load.
pub fn band(d: &Design, v: &[Cx], odd: bool) -> f64 {
    (0..BAND_POINTS)
        .map(|j| {
            let th = 2.0 * std::f64::consts::PI * j as f64 / BAND_POINTS as f64;
            let y: f64 = v
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(k, _)| !odd || k % 2 == 1)
                .map(|(k, h)| (*h * Cx::polar(1.0, k as f64 * th)).re)
                .sum();
            (v[0].re + y - d.target_at(th)).abs()
        })
        .fold(0.0, f64::max)
        / d.pick.vdd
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
    fn a_refit_card_moves_the_cell_bench_key() {
        use crate::bank_card_key::sample_card;
        let t = Timing::new(VDD, RAMPS[1]).with_shape(Shape::Trapezoid);
        let (a, b) = (sample_card(1.80), sample_card(1.81));
        assert_ne!(card_key(&t, &a), card_key(&t, &b));
        assert_ne!(card_key(&t, &a), key_on(FLAVOR, &t));
        assert!(card_key(&t, &a).starts_with(&key_on(FLAVOR, &t)));
    }

    #[test]
    fn the_bench_keys_carry_the_card_and_binary_of_the_tools_given() {
        use crate::bank_card_key::{fingerprint_bytes, model_text, sample_card, sample_tools};
        let dir = std::env::temp_dir().join(format!("recant-bench-keys-{}", std::process::id()));
        let (a, b) = (
            sample_tools(&dir, "a", &sample_card(1.80), b"osdi 1"),
            sample_tools(&dir, "b", &sample_card(1.80), b"osdi 2"),
        );
        let jobs = [(RAMPS[1], None), (RAMPS[1], Some(Error::None))];
        let ka = bench_keys(&a, (Flavor::Sram, 0.60), &jobs).unwrap();
        // the key ends in the fingerprint of the bench's own model text
        let fp = crate::lal2_chain_jobs::fingerprint(&model_text(&a).unwrap());
        assert!(
            ka.iter().all(|k| k.ends_with(&format!(" card {fp:016x}"))),
            "{ka:?}"
        );
        assert_ne!(fingerprint_bytes(b"osdi 1"), fingerprint_bytes(b"osdi 2"));
        // another binary under the same card: other keys (#502)
        let kb = bench_keys(&b, (Flavor::Sram, 0.60), &jobs).unwrap();
        assert!(ka.iter().zip(&kb).all(|(x, y)| x != y));
        assert!(ka[0].contains(" SRAM 0.6 ") && ka[0] != ka[1]);
    }

    #[test]
    fn the_bench_key_holds_the_flavor() {
        // the pick's SRAM bench never replays an LVT run at one timing (#502)
        let t = Timing::new(VDD, RAMPS[1]).with_shape(Shape::Trapezoid);
        let card = crate::bank_card_key::sample_card(1.80);
        assert_ne!(
            card_key_on(Flavor::Sram, &t, &card),
            card_key_on(Flavor::Lvt, &t, &card)
        );
        assert_eq!(card_key_on(FLAVOR, &t, &card), card_key(&t, &card));
    }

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
        assert_eq!(all.len(), 1 + HARMONICS.len() * (10 + 7) + 11 + 1);
        assert!(
            matches!(Error::Even(EVEN).shape(), Shape::Even(b, e) if b.is_ideal() && e == EVEN)
        );
        let es = [EVEN; crate::clocks::TICKS];
        assert!(
            matches!(Error::Evens(es).shape(), Shape::Evens(b, got) if b.is_ideal() && got == es)
        );
        let both = Error::Phases(&BOTH).bank();
        assert_eq!((both.phase_deg[3], both.phase_deg[4]), (11.0, 36.0));
        assert!(all[0].bank().is_ideal());
        let b = Error::Phase(9, 5.0).bank();
        assert_eq!(b.n, crate::bank::ORDER);
        assert_eq!(b.phase_deg[4], 5.0);
        assert_eq!(Error::Amp(7, -5.0).bank().amp_pct[3], -5.0);
        let t = Bank::ideal(crate::bank::ORDER).with_phase(7, 3.0);
        assert_eq!(Error::Target(t).bank(), t);
        assert!(matches!(Error::Target(t).shape(), Shape::Harmonic(x) if x == t));
    }

    #[test]
    fn a_joint_error_puts_every_harmonic_at_its_share_of_its_margin() {
        // by hand from END_EFFECT (#383's DERIVED): 2.0°, 4.2°, 10.7°,
        // 34.7°; 2%, 4.2%, 9.9%, 20%
        let ph = Error::Joint {
            set: END_EFFECT,
            phase: 0.5,
            amp: 0.0,
            pflip: 0b1010,
            aflip: 0,
        }
        .bank();
        assert_eq!(ph.phase_deg[0], 0.0);
        for (got, want) in ph.phase_deg[1..].iter().zip([1.0, -2.1, 5.35, -17.35]) {
            assert!((got - want).abs() < 1e-12, "{got} {want}");
        }
        assert!(ph.amp_pct.iter().all(|x| *x == 0.0));
        // both kinds at once, each with its own signs
        let both = Error::Joint {
            set: END_EFFECT,
            phase: 0.25,
            amp: 0.5,
            pflip: 0b0001,
            aflip: 0b1001,
        }
        .bank();
        for (got, want) in both.phase_deg[1..].iter().zip([-0.5, 1.05, 2.675, 8.675]) {
            assert!((got - want).abs() < 1e-12, "{got} {want}");
        }
        for (got, want) in both.amp_pct[1..].iter().zip([-1.0, 2.1, 4.95, -10.0]) {
            assert!((got - want).abs() < 1e-12, "{got} {want}");
        }
        assert_eq!((both.phase_deg[0], both.amp_pct[0]), (0.0, 0.0));
        // another device's set: its own margins (issue #506)
        let sram = Error::Joint {
            set: crate::bank_margins::END_EFFECT[0].set,
            phase: 1.0,
            amp: 1.0,
            pflip: 0,
            aflip: 0,
        }
        .bank();
        assert_eq!((sram.phase_deg[3], sram.amp_pct[1]), (2.1, 0.3));
    }
}
