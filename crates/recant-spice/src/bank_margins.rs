//! The harmonic margins of each device (issue #506): [`crate::bank_margin`]'s
//! rule on the device the margins judge, not one constant.
//!
//! **Why.** [`crate::bank_margin::DERIVED`], #383's joint share (`0.15`)
//! and the `0.34×` even budget were derived on #269's cell bench: `LVT
//! 0.70 V` (`Bench::load`, LVT's threshold shifts). The bank's two picks
//! run on `SRAM`: `0.70 V` at `10 MHz` and `0.60 V` at `1 MHz`, on
//! [`crate::vdd_flavor::bench`]'s calibrated `SRAM` device (the block's
//! card).
//!
//! **The rule** ([`side`], [`derive`], [`joint_share`]) is #383's, written
//! as code: a harmonic's margin per kind and sign is the error at which the
//! rise of `ΔE/D` reaches the 3rd's `+2°` rise on the same bench and ramp
//! ([`crate::bank_margin::margin`]); a sign that never reaches it gives its
//! largest measured error; the margin is the smaller of the two signs,
//! rounded to `0.1` (`°` or `%`). The joint share is the largest equal
//! share of every margin (of `0.05`, `0.1`, `0.15`, `0.2`) whose worst sign
//! pattern costs at most the `2°` cost; on ladder-residual devices (`LVT_070`,
//! `READING_C`, `END_EFFECT`), the even budget is what that worst pattern
//! leaves of it (superseded on both `SRAM` picks by the owner-adopted
//! demand-driven `SPLIT_ANCHOR` budgets `[0.50, 0.45]×`, #586 / #663). On the
//! stored old-window `LVT` runs the rule gives
//! #383's `DERIVED` again ([`crate::bank_margin::END_EFFECT`]; the 3rd's
//! amplitude: `2.1 %`, #383 kept #18's `2 %`), and `0.15` / `0.655×` when a
//! share must hold at both ramps (#383's way). On steady cycles (issue
//! #520, [`crate::steady_lvt`]) it gives the 7th's phase `11.0°` and the
//! 9th's `36.4°`, and the share `0.15` at `0.637×` ([`LVT_070`]; `0.2`
//! holds at `0.995×`, not firm, recorded).
//!
//! **Results on steady cycles** (issue #517, `tests/steady_margins.rs`;
//! the steady window of [`crate::cell_steady`] at `tick/3200`, the
//! figures in [`crate::steady_margins`]). #506 derived [`SRAM_070`] and
//! [`SRAM_060`] on the old window, which ends with the run and holds the
//! ideal helper clamp's end jump; those sets are [`END_EFFECT`] now.
//! - Every phase error is even in sign (the 3rd's `±2°` at `10 MHz`:
//!   `+0.0389` / `+0.0392` points of `D`; the old window's `+0.0177` /
//!   `−0.0420` was the end effect). The `2°` cost is `0.0389` / `0.0766`
//!   points (`10` / `1 MHz`), `497×` / `540×` the resolution.
//! - Most amplitude errors have a first-order term (`+2 %` and `−2 %` of
//!   opposite signs): every harmonic at `10 MHz`, the 5th, 7th and 9th at
//!   `1 MHz`. On those axes the nominal wave is not an energy minimum
//!   (#383's premise fails there); the margin is the smaller sign's, as the
//!   rule is written.
//! - The joint share is `0.15` at `10 MHz` (`worst = 0.728×`, `#520` residual
//!   `0.272×`; `0.2` fails at `1.114×`) and `0.15` at `1 MHz` (`worst = 0.607×`,
//!   `#520` residual `0.393×`; issue #520's band [`FIRM`]: `0.2` holds at
//!   `0.956×`, not firm, recorded). Under the owner-adopted `SPLIT_ANCHOR`
//!   (#524 / #586 / #663, [`crate::bank_anchor`]), both `SRAM` picks keep
//!   [`crate::bank_anchor::PRIMARY_JOINT_SHARE`] (`0.15`) and take demand-driven
//!   even budgets [`crate::bank_anchor::FROZEN_EVEN_BUDGET`] (`0.50×` at
//!   `10 MHz`, `0.45×` at `1 MHz`, covering `#486`/`#494` trap trim while
//!   staying within `#142`'s `<= 5%` 8-phase block `G` admissibility).
//!
//! **Results on the old window** (#506, `tests/bank_margin_sram.rs`, `3,051`
//! cell runs; the end-effect figures, [`END_EFFECT`]): a first-order term on
//! every error; the `2°` cost `0.00018` / `0.00056` of `D`; joint share
//! `0.05` / `0.15`, even budget `0.392×` / `0.098×`; judged on these, every
//! loop, hold and `Evens` claim failed.
//!
//! **Where `LVT` stays:** prices on #269's bench (its `within`, on the old
//! window's budget), the loop's step scale ([`crate::bank_relock::STEPS`],
//! the old window's set) and the record of the model sweeps that chose the
//! hold law. A [`Design`] takes its pick's device
//! ([`of_design`]).

use crate::asap7::Flavor;
use crate::bank::Design;
use crate::bank_margin::{Error, Point};

/// One device's margins: per harmonic (the 3rd, 5th, 7th and 9th),
/// `(k, phase in degrees, amplitude as a fraction)`.
pub type Set = [(usize, f64, f64); 4];

/// The margins and budgets of one device at one supply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Device {
    /// The flavor.
    pub flavor: Flavor,
    /// The supply, V.
    pub vdd: f64,
    /// The harmonic margins.
    pub set: Set,
    /// The joint share: of every margin at once, at most the `2°` cost
    /// for every sign pattern.
    pub joint: f64,
    /// The worst pattern at [`Device::joint`], fraction of the `2°` cost.
    pub worst: f64,
    /// The even budget, fraction of the `2°` cost: `1 − worst` on
    /// ladder-residual devices ([`LVT_070`], [`READING_C`], [`END_EFFECT`]),
    /// `1.0` on [`READING_D`], and [`crate::bank_anchor::FROZEN_EVEN_BUDGET`]
    /// (`[0.50, 0.45]`) on the owner-adopted `SPLIT_ANCHOR` picks
    /// ([`SRAM_070`], [`SRAM_060`], #586 / #663).
    pub even: f64,
}

/// #383's device: #269's bench, `LVT 0.70 V`, the smaller of the two
/// ramps, on steady cycles (issue #520, [`crate::steady_lvt`]): `DERIVED`,
/// joint share `0.15` (`0.637×`, the largest firm step of the ladder,
/// [`FIRM`]), even budget `0.363×`. Recorded, not adopted: `0.2` holds at
/// `0.995×`, not firm (by the rule as written it would be the share, with
/// a `0.005×` budget: [`crate::steady_lvt::AS_WRITTEN`]); `0.25` fails at
/// `1.426×`. The old window's (#383):
/// [`crate::steady_lvt::END_EFFECT_LVT`] (`0.15`, `0.66×`, `0.34×`).
pub const LVT_070: Device = Device {
    flavor: Flavor::Lvt,
    vdd: 0.70,
    set: crate::bank_margin::DERIVED,
    joint: 0.15,
    worst: 0.637,
    even: 0.363,
};

/// The `10 MHz` pick's device: `SRAM 0.70 V` on the `10 MHz` ramp
/// ([`crate::vdd_flavor::bench`], the block's card), on steady cycles at
/// `tick/3200` (issue #517, owner-adopted `SPLIT_ANCHOR` on #586 / #663).
/// The `2°` cost is `0.000389` of `D` (`LVT 0.70 V` at this ramp: `0.012905`).
/// The joint share is [`crate::bank_anchor::PRIMARY_JOINT_SHARE`] (`0.15`,
/// worst `0.728×`; `0.2`: `1.114×`); the even budget is
/// [`crate::bank_anchor::FROZEN_EVEN_BUDGET`]`[0]` (`0.50×`, replacing #520's
/// `0.272×` residual; covers #486's `0.4977×` trap trim under #142 block-`G`
/// admissibility). The end-effect set: [`END_EFFECT`].
pub const SRAM_070: Device = Device {
    flavor: Flavor::Sram,
    vdd: 0.70,
    set: [
        (3, 2.0, 0.017),
        (5, 4.2, 0.034),
        (7, 11.1, 0.077),
        (9, 35.6, 0.20),
    ],
    joint: crate::bank_anchor::PRIMARY_JOINT_SHARE,
    worst: 0.728,
    even: crate::bank_anchor::FROZEN_EVEN_BUDGET[0],
};

/// The `1 MHz` pick's device: `SRAM 0.60 V` on the `1 MHz` ramp, on steady
/// cycles at `tick/3200` (issue #517, owner-adopted `SPLIT_ANCHOR` on #586 /
/// #663). The `2°` cost is `0.000766` of `D` (`LVT 0.70 V` at this ramp:
/// `0.050422`). The joint share is [`crate::bank_anchor::PRIMARY_JOINT_SHARE`]
/// (`0.15`, worst `0.607×`), the largest firm step (issue #520, [`FIRM`]); the
/// even budget is [`crate::bank_anchor::FROZEN_EVEN_BUDGET`]`[1]` (`0.45×`,
/// replacing #520's `0.393×` residual; covers #494's `0.4436×` trap trim under
/// #142 block-`G` admissibility). Recorded, not adopted: `0.2` holds at
/// `0.956×`, not firm (#517 adopted it, with a `0.044×` budget:
/// [`crate::steady_lvt::AS_WRITTEN`]); `0.25` fails at `1.376×`. The 9th's
/// amplitude `20 %` is the measured range's ceiling. The end-effect set:
/// [`END_EFFECT`].
pub const SRAM_060: Device = Device {
    flavor: Flavor::Sram,
    vdd: 0.60,
    set: [
        (3, 2.0, 0.026),
        (5, 3.8, 0.044),
        (7, 11.6, 0.081),
        (9, 38.5, 0.20),
    ],
    joint: crate::bank_anchor::PRIMARY_JOINT_SHARE,
    worst: 0.607,
    even: crate::bank_anchor::FROZEN_EVEN_BUDGET[1],
};

/// Reading (c) of the `SRAM` picks on steady cycles (issue #524; old
/// window [`crate::steady_margins::END_EFFECT_C`]; not used by the code):
/// #383's rule on the pick's device anchored to steady `LVT` `2°` rise
/// (`0.012905` / `0.050422` of `D`, `tick/3200`).
pub const READING_C: [Device; 2] = [
    Device {
        set: [
            (3, 10.8, 0.05),
            (5, 21.8, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.193,
        even: 0.807,
        ..SRAM_070
    },
    Device {
        set: [
            (3, 13.8, 0.05),
            (5, 25.6, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.108,
        even: 0.892,
        ..SRAM_060
    },
];

/// Reading (d) (issue #510, the owner's default on #1): the absolute
/// budget. `A` = [`ABSOLUTE_SHARE`] × #269's `LVT` `2°` rise at the pick's
/// ramp, a fraction of `D`; each harmonic's tolerance is the error whose
/// rise on the pick's device reaches `A`, the joint share the largest whose
/// worst pattern costs at most `A`, and the even budget is `A` itself.
/// `worst` is a fraction of `A`; `even` is `1` (a rail's even cost at most
/// `A`), so `worst + even` is not `1` here: the two budgets are separate.
/// Issue #520: both factors of `A` are steady (the `LVT` even budget
/// `0.363×` under the band [`FIRM`], the `LVT` `2°` rise `+1.2905` /
/// `+5.0422` points, `tick/3200`), so `A` is `0.4685` / `1.8303` points of
/// `D`: no hybrid. Every tolerance is at least the own unit's; the 3rd's
/// amplitude `5 %` and the 5th's `20 %` are function edges (the next
/// measured error breaks the cell; the 5th's `−` sign reaches `20 %`
/// without crossing) and the other `45°` / `20 %` entries are the measured
/// range's ceiling ([`crate::steady_lvt::marks`]);
/// the worst pattern at the `0.15` share costs `0.330×` / `0.195×` `A`
/// (`tick/3200`), firm.
/// #517's hybrid (`0.34` × the steady rise):
/// [`crate::steady_lvt::HYBRID_D`]; under the rule as written (`0.005×`):
/// [`crate::steady_lvt::AS_WRITTEN_D`]; #510's old window:
/// [`END_EFFECT_D`].
pub const READING_D: [Device; 2] = [
    Device {
        set: [
            (3, 6.4, 0.05),
            (5, 13.9, 0.20),
            (7, 34.6, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.330,
        even: 1.0,
        ..SRAM_070
    },
    Device {
        set: [
            (3, 9.0, 0.05),
            (5, 18.4, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.195,
        even: 1.0,
        ..SRAM_060
    },
];

/// Reading (d)'s anchor: #383's even budget on `LVT 0.70 V`, taken in
/// absolute terms: on steady cycles `0.363×` its `2°` rise under the band [`FIRM`] (issue #520; the
/// old window's `0.34`: [`crate::steady_lvt::END_EFFECT_LVT`]).
pub const ABSOLUTE_SHARE: f64 = LVT_070.even;

/// The end-effect figures (issue #517): #506's own-unit sets
/// ([`SRAM_070`], [`SRAM_060`] before #517) and #510's reading (d)
/// ([`READING_D`] before #517), derived on the old window, which ends with
/// the run and holds the ideal helper clamp's end jump
/// ([`crate::bank_steady`]). Kept so that the old-window replays
/// (`tests/bank_margin_sram.rs`, `tests/bank_recentre.rs`,
/// `tests/bank_margin_rails.rs`) still read their stored runs; never a
/// steady figure.
pub const END_EFFECT: [Device; 2] = [
    Device {
        flavor: Flavor::Sram,
        vdd: 0.70,
        set: [
            (3, 2.0, 0.003),
            (5, 2.5, 0.017),
            (7, 2.1, 0.20),
            (9, 5.7, 0.126),
        ],
        joint: 0.05,
        worst: 0.608,
        even: 0.392,
    },
    Device {
        flavor: Flavor::Sram,
        vdd: 0.60,
        set: [
            (3, 2.0, 0.011),
            (5, 3.1, 0.044),
            (7, 5.4, 0.123),
            (9, 15.4, 0.20),
        ],
        joint: 0.15,
        worst: 0.902,
        even: 0.098,
    },
];

/// #510's reading (d) on the old window ([`END_EFFECT`]'s reading (d)).
pub const END_EFFECT_D: [Device; 2] = [
    Device {
        set: [
            (3, 6.8, 0.05),
            (5, 12.7, 0.182),
            (7, 23.6, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.545,
        even: 1.0,
        ..END_EFFECT[0]
    },
    Device {
        set: [
            (3, 8.9, 0.05),
            (5, 17.2, 0.20),
            (7, 43.5, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.266,
        even: 1.0,
        ..END_EFFECT[1]
    },
];

/// The devices with derived margins.
pub const DEVICES: [Device; 3] = [LVT_070, SRAM_070, SRAM_060];

/// The device of `flavor` at `vdd` (within `1 mV`), if derived.
pub fn of(flavor: Flavor, vdd: f64) -> Option<&'static Device> {
    DEVICES
        .iter()
        .find(|d| d.flavor == flavor && (d.vdd - vdd).abs() < 1e-3)
}

/// The device of design `d`: its pick's flavor and supply
/// ([`crate::lal2_prefix::PICKS`]).
pub fn of_design(d: &Design) -> &'static Device {
    let p = d.pick;
    crate::lal2_prefix::PICKS
        .iter()
        .find(|k| (k.hz - p.f).abs() <= 1e-6 * k.hz && (k.vdd - p.vdd).abs() < 1e-9)
        .and_then(|k| of(k.flavor, k.vdd))
        .unwrap_or_else(|| panic!("no derived margins for the pick {}", p.name))
}

/// The amplitude (fraction) and phase (degrees) margins of harmonic `k`
/// in `set`, else #18's `2 %` and `2°`.
pub fn margin_in(set: &Set, k: usize) -> (f64, f64) {
    use crate::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG};
    set.iter()
        .find(|m| m.0 == k)
        .map_or((AMP_MARGIN, PHASE_MARGIN_DEG), |m| (m.2, m.1))
}

/// One sign's margin: where the rise of the curve (`(|error|, rise)`,
/// ascending) reaches `cost`, else its largest measured error.
pub fn side(curve: &[(f64, f64)], cost: f64) -> f64 {
    crate::bank_margin::margin(curve, cost).unwrap_or_else(|| curve.last().map_or(0.0, |c| c.0))
}

/// `x` rounded to the nearest `0.1`.
pub fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Harmonic `k`'s margins from its four curves (phase `+`, `−`; amplitude
/// `+`, `−`, in degrees and percent) at `cost`: `(k, phase °, amplitude
/// fraction)`.
pub fn derive(k: usize, curves: [&[(f64, f64)]; 4], cost: f64) -> (usize, f64, f64) {
    let m = curves.map(|c| side(c, cost));
    (k, round1(m[0].min(m[1])), round1(m[2].min(m[3])) / 100.0)
}

/// The smaller of two sets, harmonic by harmonic.
pub fn smaller(a: &Set, b: &Set) -> Set {
    std::array::from_fn(|i| (a[i].0, a[i].1.min(b[i].1), a[i].2.min(b[i].2)))
}

/// The band of #383's ladder (issue #520, the coordinator's default for
/// the owner question, chosen after the results, 2026-11-14; the same `5 %`
/// as #517's rule R2 (c)): a share counts as holding only when its worst
/// pattern costs at most `FIRM` of the `2°` cost. A share whose worst lies
/// in `(FIRM, 1]` holds, not firm: it is recorded ([`not_firm`]), not
/// adopted. The band (`0.05×`) is `50×` the step error measured at the
/// edge (`LVT 0.70 V`, share `0.2`: `0.996×` at `tick/100`, `0.995×` at
/// `tick/3200`): a design margin, not an error bar.
pub const FIRM: f64 = 0.95;

/// The joint share from `(equal share, worst pattern)` pairs (worst in
/// units of the `2°` cost): the largest share whose worst is at most
/// [`FIRM`] (a firm step), with its worst.
pub fn joint_share(cases: &[(f64, f64)]) -> Option<(f64, f64)> {
    cases
        .iter()
        .filter(|c| c.1 <= FIRM)
        .copied()
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// The steps of `cases` that hold, not firm: worst in `(FIRM, 1]`.
pub fn not_firm(cases: &[(f64, f64)]) -> Vec<(f64, f64)> {
    cases
        .iter()
        .filter(|c| c.1 > FIRM && c.1 <= 1.0)
        .copied()
        .collect()
}

/// Per harmonic of [`crate::bank_margin::HARMONICS`], its four curves:
/// phase `+`, `−`, amplitude `+`, `−` (`(|error|, rise)`, by |error|).
pub type Curves = [[Vec<(f64, f64)>; 4]; 4];

/// The rise of `e` at `ramp` in `pts` (fraction of `D`), `+∞` where the
/// cell fails its logic check; `None` where a run is missing.
pub fn rise_of(pts: &[Point], ramp: f64, e: Error) -> Option<f64> {
    let p = pts.iter().find(|p| p.ramp == ramp && p.error == Some(e))?;
    if p.outcome.functional() {
        crate::bank_margin::rise(pts, ramp, e)
    } else {
        Some(f64::INFINITY)
    }
}

/// The curve of the errors `errs` of sign `sign` with rises `f`, by |error|.
pub fn curve(errs: &[f64], sign: f64, f: &dyn Fn(f64) -> f64) -> Vec<(f64, f64)> {
    let mut c: Vec<(f64, f64)> = errs
        .iter()
        .filter(|e| **e * sign > 0.0)
        .map(|&e| (e.abs(), f(e)))
        .collect();
    c.sort_by(|a, b| a.0.total_cmp(&b.0));
    c
}

/// Every harmonic's curves at `ramp` from the runs of
/// [`crate::bank_margin::Error::all`] in `pts`; `None` if a run is missing.
pub fn curves(pts: &[Point], ramp: f64) -> Option<Curves> {
    use crate::bank_margin::{AMP_ERRORS, HARMONICS, PHASE_ERRORS};
    if HARMONICS.iter().any(|&k| {
        PHASE_ERRORS
            .iter()
            .map(|&e| Error::Phase(k, e))
            .chain(AMP_ERRORS.iter().map(|&e| Error::Amp(k, e)))
            .any(|e| rise_of(pts, ramp, e).is_none())
    }) {
        return None;
    }
    let r = |e: Error| rise_of(pts, ramp, e).unwrap_or(f64::NAN);
    Some(HARMONICS.map(|k| {
        let ph = |s: f64| curve(&PHASE_ERRORS, s, &|e| r(Error::Phase(k, e)));
        let am = |s: f64| curve(&AMP_ERRORS, s, &|e| r(Error::Amp(k, e)));
        [ph(1.0), ph(-1.0), am(1.0), am(-1.0)]
    }))
}

/// The margin set of the curves `cs` at `cost` ([`derive`] per harmonic).
pub fn set_at(cs: &Curves, cost: f64) -> Set {
    std::array::from_fn(|i| {
        let c = &cs[i];
        derive(
            crate::bank_margin::HARMONICS[i],
            [&c[0], &c[1], &c[2], &c[3]],
            cost,
        )
    })
}

/// The largest residual of the rises `y` at scales `x` from their
/// least-squares line through 0 (issue #506: the cell bench's resolution
/// where the probe has a first-order response).
pub fn fit_residual(x: &[f64], y: &[f64]) -> f64 {
    let slope =
        x.iter().zip(y).map(|(a, b)| a * b).sum::<f64>() / x.iter().map(|a| a * a).sum::<f64>();
    x.iter()
        .zip(y)
        .map(|(a, b)| (b - slope * a).abs())
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_margin_is_the_crossing_else_the_largest_error() {
        let c = [(2.0, 0.001), (5.0, 0.004), (20.0, 0.03)];
        assert!((side(&c, 0.0025) - 3.5).abs() < 1e-12);
        assert_eq!(side(&c, 0.05), 20.0);
        assert_eq!(side(&[], 0.05), 0.0);
    }

    #[test]
    fn a_margin_is_the_smaller_sign_rounded_to_a_tenth() {
        let up = [(2.0, 0.001), (5.0, 0.004)];
        let down = [(2.0, 0.002), (5.0, 0.005)];
        // phase: + crosses 0.003 at 4.0, − at 3.0 (+3 × 1/3 → 3.0)
        let (k, p, a) = derive(5, [&up, &down, &up, &[(2.0, 0.0), (20.0, 0.0)]], 0.003);
        assert_eq!(k, 5);
        assert!((p - 3.0).abs() < 1e-12, "{p}");
        assert!((a - 0.04).abs() < 1e-12, "{a}");
        // rounding to the nearest tenth, not down
        assert_eq!(round1(2.0 - 1e-12), 2.0);
        assert_eq!(round1(4.26), 4.3);
        assert_eq!(round1(4.24), 4.2);
    }

    #[test]
    fn the_smaller_set_takes_each_margin_alone() {
        let a: Set = [
            (3, 2.0, 0.03),
            (5, 4.0, 0.05),
            (7, 9.0, 0.1),
            (9, 30.0, 0.2),
        ];
        let b: Set = [
            (3, 1.5, 0.04),
            (5, 5.0, 0.04),
            (7, 9.0, 0.1),
            (9, 35.0, 0.1),
        ];
        let s = smaller(&a, &b);
        assert_eq!(
            s,
            [
                (3, 1.5, 0.03),
                (5, 4.0, 0.04),
                (7, 9.0, 0.1),
                (9, 30.0, 0.1)
            ]
        );
    }

    #[test]
    fn the_joint_share_is_the_largest_firm_step() {
        // issue #520's band: 0.949× is adopted, 0.951× holds but is not firm
        let cases = [(0.05, 0.2), (0.1, 0.949), (0.15, 0.951), (0.2, 1.01)];
        assert_eq!(joint_share(&cases), Some((0.1, 0.949)));
        assert_eq!(not_firm(&cases), vec![(0.15, 0.951)]);
        assert_eq!(joint_share(&[(0.05, 1.2)]), None);
        // at the band itself: adopted, not "not firm"
        assert_eq!(joint_share(&[(0.05, FIRM)]), Some((0.05, 0.95)));
        assert_eq!(FIRM, 0.95);
        // not the first that holds
        assert_eq!(joint_share(&[(0.2, 0.9), (0.1, 0.3)]), Some((0.2, 0.9)));
        assert!(not_firm(&[(0.2, 0.9), (0.25, 1.0001), (0.3, FIRM)]).is_empty());
        // the band is 50× the step error measured at the LVT edge (0.996× at
        // tick/100 against 0.995× at tick/3200)
        assert!(((1.0 - FIRM) / (0.996 - 0.995) - 50.0).abs() < 1e-6);
    }

    #[test]
    fn a_curve_keeps_one_sign_by_size_and_a_set_takes_each_harmonics_curves() {
        let c = curve(&[-5.0, -2.0, 2.0, 5.0, 10.0], 1.0, &|e| e * 1e-3);
        assert_eq!(c, vec![(2.0, 2e-3), (5.0, 5e-3), (10.0, 1e-2)]);
        let m = curve(&[-5.0, -2.0, 2.0], -1.0, &|e| -e * 1e-3);
        assert_eq!(m, vec![(2.0, 2e-3), (5.0, 5e-3)]);
        // harmonic i's phase curves rise 10^-i per degree, its amplitude
        // curves never reach the cost (their largest error is the margin)
        let cs: Curves = std::array::from_fn(|i| {
            let s = 10f64.powi(-(i as i32));
            let ph = vec![(2.0, 2.0 * s), (10.0, 10.0 * s)];
            let am = vec![(5.0, 0.0), (20.0, 0.0)];
            [ph.clone(), ph, am.clone(), am]
        });
        let set = set_at(&cs, 0.5);
        assert_eq!(set[0], (3, 0.5, 0.2));
        assert_eq!(set[1], (5, 5.0, 0.2));
        assert_eq!(set[2], (7, 10.0, 0.2));
    }

    #[test]
    fn the_resolution_is_the_residual_from_the_line() {
        let x = [0.01, 0.02, 0.03, 0.04];
        // on the line: no residual
        assert!(fit_residual(&x, &x.map(|a| -3.0 * a)) < 1e-15);
        // one point off by 1e-6
        let mut y = x.map(|a| -3.0 * a);
        y[2] += 1e-6;
        let r = fit_residual(&x, &y);
        assert!(r > 0.5e-6 && r < 1e-6, "{r}");
    }

    fn design(p: crate::bank::Pick) -> Design {
        use crate::bank::{C_REF, Load, QModel};
        let l = |c| Load { c, tau: 1e-11 };
        Design::new(p, (l(C_REF), l(0.0)), QModel::Equal)
    }

    #[test]
    fn each_pick_takes_its_own_device_not_lvt() {
        use crate::bank::PICKS;
        assert_eq!(of_design(&design(PICKS[0])), &SRAM_070);
        assert_eq!(of_design(&design(PICKS[1])), &SRAM_060);
        assert_eq!(of(Flavor::Sram, 0.70), Some(&SRAM_070));
        assert_eq!(of(Flavor::Sram, 0.6005), Some(&SRAM_060));
        assert!(of(Flavor::Sram, 0.65).is_none() && of(Flavor::Sram, 0.702).is_none());
        // ladder-residual devices keep `even == 1 - worst`
        for d in [LVT_070].iter().chain(&READING_C) {
            assert!((d.even + d.worst - 1.0).abs() < 1e-12, "{d:?}");
            assert!(d.worst <= 1.0 && d.joint > 0.0, "{d:?}");
        }
        // owner-adopted SPLIT_ANCHOR SRAM picks (#586 / #663) use
        // PRIMARY_JOINT_SHARE and FROZEN_EVEN_BUDGET under #142 block-G admissibility
        for (i, d) in [SRAM_070, SRAM_060].iter().enumerate() {
            assert_eq!(d.joint, crate::bank_anchor::PRIMARY_JOINT_SHARE);
            assert_eq!(d.even, crate::bank_anchor::FROZEN_EVEN_BUDGET[i]);
            assert!(d.worst <= FIRM && d.even + d.worst > 1.0, "{d:?}");
        }
    }

    #[test]
    fn reading_d_is_looser_than_the_own_unit_and_its_budgets_are_separate() {
        // issue #520: A (0.363 × the LVT rise) is above each pick's own 2°
        // cost, so every tolerance at A is at least the own-unit margin and
        // at least #517's hybrid's (0.34 × the rise); the rule as written
        // (0.005×) was tighter on every entry
        for (((d, own), hybrid), edge) in READING_D
            .iter()
            .zip([&SRAM_070, &SRAM_060])
            .zip(crate::steady_lvt::HYBRID_D)
            .zip(crate::steady_lvt::AS_WRITTEN_D)
        {
            assert_eq!((d.flavor, d.vdd), (own.flavor, own.vdd));
            for (((a, b), h), e) in d.set.iter().zip(own.set).zip(hybrid.set).zip(edge.set) {
                assert!(a.0 == b.0 && a.1 >= b.1 && a.2 >= b.2, "{a:?} {b:?}");
                assert!(
                    a.1 >= h.1 && a.2 >= h.2 && e.1 < b.1 && e.2 < b.2,
                    "{a:?} {h:?}"
                );
            }
            assert!(d.joint == 0.15 && d.worst <= FIRM && d.even == 1.0, "{d:?}");
        }
        // pinned: tests/steady_margins.rs derives exactly these from the
        // steady runs at the steady A
        assert_eq!(
            READING_D[0].set,
            [
                (3, 6.4, 0.05),
                (5, 13.9, 0.20),
                (7, 34.6, 0.20),
                (9, 45.0, 0.20)
            ]
        );
        assert_eq!(
            READING_D[1].set,
            [
                (3, 9.0, 0.05),
                (5, 18.4, 0.20),
                (7, 45.0, 0.20),
                (9, 45.0, 0.20)
            ]
        );
        assert_eq!((READING_D[0].worst, READING_D[1].worst), (0.330, 0.195));
        assert_eq!(ABSOLUTE_SHARE, LVT_070.even);
        assert_eq!(crate::steady_lvt::END_EFFECT_LVT.even, 0.34);
    }

    #[test]
    fn the_steady_sets_are_pinned_and_the_end_effect_kept() {
        // tests/steady_margins.rs derives exactly these (issue #517)
        let pin = |d: &Device| (d.set, d.joint, d.worst, d.even);
        assert_eq!(
            pin(&SRAM_070),
            (
                [
                    (3, 2.0, 0.017),
                    (5, 4.2, 0.034),
                    (7, 11.1, 0.077),
                    (9, 35.6, 0.20)
                ],
                0.15,
                0.728,
                0.50
            )
        );
        assert_eq!(
            pin(&SRAM_060),
            (
                [
                    (3, 2.0, 0.026),
                    (5, 3.8, 0.044),
                    (7, 11.6, 0.081),
                    (9, 38.5, 0.20)
                ],
                0.15,
                0.607,
                0.45
            )
        );
        // #506's and #510's old-window figures, kept for their replays
        assert_eq!(
            pin(&END_EFFECT[0]),
            (
                [
                    (3, 2.0, 0.003),
                    (5, 2.5, 0.017),
                    (7, 2.1, 0.20),
                    (9, 5.7, 0.126)
                ],
                0.05,
                0.608,
                0.392
            )
        );
        assert_eq!(
            pin(&END_EFFECT[1]),
            (
                [
                    (3, 2.0, 0.011),
                    (5, 3.1, 0.044),
                    (7, 5.4, 0.123),
                    (9, 15.4, 0.20)
                ],
                0.15,
                0.902,
                0.098
            )
        );
        assert_eq!(
            (END_EFFECT_D[0].set[2], END_EFFECT_D[1].set[2]),
            ((7, 23.6, 0.20), (7, 43.5, 0.20))
        );
        assert_eq!(
            (END_EFFECT_D[0].worst, END_EFFECT_D[1].worst),
            (0.545, 0.266)
        );
        assert_eq!(
            (END_EFFECT_D[0].set[1], END_EFFECT_D[1].set[0]),
            ((5, 12.7, 0.182), (3, 8.9, 0.05))
        );
        assert!(
            END_EFFECT
                .iter()
                .chain(&END_EFFECT_D)
                .all(|d| d.flavor == Flavor::Sram)
        );
        assert_eq!(END_EFFECT.map(|d| d.vdd), [0.70, 0.60]);
    }

    #[test]
    #[should_panic(expected = "no derived margins")]
    fn a_pick_without_a_device_is_refused() {
        let p = crate::bank::Pick {
            name: "5 MHz, SRAM 0.65 V",
            f: 5e6,
            vdd: 0.65,
        };
        of_design(&design(p));
    }

    #[test]
    fn lvt_is_383s_set_and_budget() {
        let d = of(Flavor::Lvt, 0.70).unwrap();
        assert_eq!(d.set, crate::bank_margin::DERIVED);
        assert_eq!((d.joint, d.worst, d.even), (0.15, 0.637, 0.363));
        assert!((d.even + d.worst - 1.0).abs() < 1e-12);
        assert!(of(Flavor::Lvt, 0.60).is_none());
        assert_eq!(margin_in(&d.set, 7), (0.099, 11.0));
        assert_eq!(margin_in(&d.set, 1), (0.02, 2.0));
    }
}
