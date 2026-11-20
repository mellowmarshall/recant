//! #383's `LVT` margins, joint share and even budget on steady cycles
//! (issue #520, step 2; `tests/steady_lvt.rs`, run notes R6–R10).
//!
//! #383 derived [`crate::bank_margin::DERIVED`], the joint share `0.15`
//! and the `0.34×` even budget on #269's cell bench (`LVT 0.70 V`,
//! `Bench::load`) on the old window, which ends with the run and holds the
//! ideal helper clamp's end jump ([`crate::bank_steady`]). Here the same
//! rule ([`crate::bank_margins::set_at`], [`crate::bank_margins::smaller`],
//! [`crate::bank_margins::joint_share`]) runs on the steady window of
//! [`crate::cell_steady`] at `tick/3200`, both ramps.

use crate::bank_margin::{Error, Point};
use crate::bank_margins::{Curves, Device, Set, side};

/// How a margin entry was found: a crossing of the cost, the measured
/// range's ceiling (no error of the binding sign reaches the cost), or a
/// function edge (the next measured error breaks the cell).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A crossing of the cost between two measured errors.
    Crossing,
    /// The largest measured error: a ceiling of the margin.
    Ceiling,
    /// The last working error before one that breaks the cell.
    Edge,
}

impl Mark {
    /// The table mark: none, `^` or `!`.
    pub fn sign(self) -> &'static str {
        match self {
            Mark::Crossing => "",
            Mark::Ceiling => "^",
            Mark::Edge => "!",
        }
    }
}

/// The mark of one sign's curve at `cost`.
pub fn mark_of(curve: &[(f64, f64)], cost: f64) -> Mark {
    match curve.iter().find(|c| c.1 >= cost) {
        None => Mark::Ceiling,
        Some(c) if c.1.is_infinite() => Mark::Edge,
        Some(_) => Mark::Crossing,
    }
}

/// Per harmonic, the marks of its phase and amplitude margins: each of
/// the binding (smaller) sign.
pub fn marks(cs: &Curves, cost: f64) -> [[Mark; 2]; 4] {
    cs.each_ref().map(|c| {
        [0, 1].map(|kind| {
            let (up, down) = (&c[2 * kind], &c[2 * kind + 1]);
            let bind = if side(up, cost) <= side(down, cost) {
                up
            } else {
                down
            };
            mark_of(bind, cost)
        })
    })
}

/// The axes of [`premise`], in order.
pub const AXES: [&str; 8] = [
    "3rd phase",
    "3rd amplitude",
    "5th phase",
    "5th amplitude",
    "7th phase",
    "7th amplitude",
    "9th phase",
    "9th amplitude",
];

/// Per axis ([`AXES`]), the rises at `+2` and `−2` (° or %) at `ramp`,
/// fractions of `D`.
pub fn premise(pts: &[Point], ramp: f64) -> [(f64, f64); 8] {
    let r = |e: Error| crate::bank_margins::rise_of(pts, ramp, e).expect("the run");
    std::array::from_fn(|j| {
        let k = crate::bank_margin::HARMONICS[j / 2];
        if j % 2 == 0 {
            (r(Error::Phase(k, 2.0)), r(Error::Phase(k, -2.0)))
        } else {
            (r(Error::Amp(k, 2.0)), r(Error::Amp(k, -2.0)))
        }
    })
}

/// Whether the measured premise `got` (fractions of `D`) is the pinned
/// one `pin` (points, `[+2, −2]` per axis) within `6e-5` points, and each
/// axis holds or fails as pinned at resolution `res`.
pub fn same_premise(got: &[(f64, f64); 8], pin: &[[f64; 2]; 8], res: f64) -> bool {
    got.iter().zip(pin).all(|(g, p)| {
        let near = (100.0 * g.0 - p[0]).abs() <= 6e-5 && (100.0 * g.1 - p[1]).abs() <= 6e-5;
        near && (g.0 > res && g.1 > res) == holds(p, res)
    })
}

/// Whether the premise holds on a pinned axis (points) at resolution
/// `res` (a fraction of `D`): both rises positive and above it.
pub fn holds(p: &[f64; 2], res: f64) -> bool {
    p.iter().all(|r| r / 100.0 > res)
}

/// The 3rd's amplitude as #383 kept it: the smaller of the rule's value
/// and #18's `2 %`.
pub fn with_18s_amplitude(mut s: Set) -> Set {
    s[0].2 = s[0].2.min(crate::bank_lock::AMP_MARGIN);
    s
}

/// #383's 7 joint cases (`tests/bank_even.rs::the_joint_margin_budget`):
/// (phase share, amplitude share).
pub const CASES: [(f64, f64); 7] = [
    (0.5, 0.0),
    (1.0, 0.0),
    (0.17, 0.0),
    (0.0, 0.27),
    (0.17, 0.27),
    (0.15, 0.15),
    (0.2, 0.2),
];

/// Whether every entry of `a` is within `tol` of `b`'s (same length).
pub fn near_all(a: &[f64], b: &[f64], tol: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

/// #383's device as merged before #520 (the old window, which ends with
/// the run): [`crate::bank_margin::END_EFFECT`], joint share `0.15`, worst
/// `0.66×` (`0.655×` measured), even budget `0.34×`. It judges what was
/// measured on the old window with it: #510's reading (d) of the old
/// window (`tests/bank_recentre.rs`, `tests/bank_margin_rails.rs`'s merged
/// test) and the prices of #269's bench taken on the old window
/// ([`crate::bank_trap_rails::EVEN_BUDGET`]).
pub const END_EFFECT_LVT: Device = Device {
    flavor: crate::asap7::Flavor::Lvt,
    vdd: 0.70,
    set: crate::bank_margin::END_EFFECT,
    joint: 0.15,
    worst: 0.66,
    even: 0.34,
};

/// #517's reading (d) (the code's [`crate::bank_margins::READING_D`]
/// before #520): `A` = the old window's `0.34` × the steady `LVT` `2°`
/// rise, a hybrid of an old-window share and a steady rise.
pub const HYBRID_D: [Device; 2] = [
    Device {
        set: [
            (3, 6.2, 0.05),
            (5, 13.4, 0.20),
            (7, 33.3, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.341,
        even: 1.0,
        ..crate::bank_margins::SRAM_070
    },
    Device {
        set: [
            (3, 8.6, 0.05),
            (5, 17.7, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.201,
        even: 1.0,
        ..crate::bank_margins::SRAM_060
    },
];

/// The `2°` cost (the 3rd's `+2°` rise) of #269's bench on steady cycles
/// at `tick/3200`, points of `D`, at the `10 MHz` and `1 MHz` ramps (the old
/// window's: `+1.2746` / `+5.0354`). The same as
/// [`crate::steady_margins::LVT_ANCHOR`] (#517).
pub const COST: [f64; 2] = [1.2905, 5.0422];

/// The probe's resolution (`EVEN × 0.01 … 0.05`, the residual from its
/// line through 0) on #269's bench, steady, `tick/3200`, fraction of `D`.
pub const RESOLUTION: [f64; 2] = [2.63e-5, 1.03e-4];

/// #383's rule per ramp on steady cycles (`10 MHz`, `1 MHz`): the same
/// set at both ramps (the old window's: `2.0° / 2.1 %, 4.2° / 4.4 %, 10.7° /
/// 10.1 %, 34.7° / 20 %^` and `2.0° / 2.2 %, 4.2° / 4.2 %, 11.0° / 9.9 %,
/// 36.3° / 20 %^`).
pub const PER_RAMP: [Set; 2] = [
    [
        (3, 2.0, 0.022),
        (5, 4.2, 0.042),
        (7, 11.0, 0.099),
        (9, 36.4, 0.20),
    ],
    [
        (3, 2.0, 0.022),
        (5, 4.2, 0.042),
        (7, 11.0, 0.099),
        (9, 36.4, 0.20),
    ],
];

/// How each entry of [`PER_RAMP`] was found: every one a crossing of the
/// cost but the 9th's amplitude, the measured range's ceiling (`20 %`).
pub const MARKS: [[[Mark; 2]; 4]; 2] = [[
    [Mark::Crossing, Mark::Crossing],
    [Mark::Crossing, Mark::Crossing],
    [Mark::Crossing, Mark::Crossing],
    [Mark::Crossing, Mark::Ceiling],
]; 2];

/// The rises at `+2` and `−2` per axis ([`AXES`]), steady, `tick/3200`,
/// points of `D` (R8). Every phase axis is even in sign (the 9th's only
/// `1.3×` the resolution); every amplitude axis has a first-order term
/// (the two signs differ in sign): the premise fails there at both ramps.
pub const PREMISE: [[[f64; 2]; 8]; 2] = [
    [
        [1.2905, 1.2905],
        [-0.1121, 1.0875],
        [0.2614, 0.2614],
        [0.4999, -0.3223],
        [0.0378, 0.0378],
        [0.1710, -0.1402],
        [0.0035, 0.0035],
        [-0.0423, 0.0440],
    ],
    [
        [5.0422, 5.0421],
        [-0.4402, 4.2509],
        [1.0214, 1.0214],
        [1.9511, -1.2570],
        [0.1478, 0.1478],
        [0.6675, -0.5472],
        [0.0135, 0.0135],
        [-0.1653, 0.1718],
    ],
];

/// #383's equal-share ladder on steady cycles (R9, the cut of the run
/// notes): per share, the worst sign pattern × the `2°` cost, the larger
/// of the two ramps at `tick/3200` (the same at both to `0.001`; the worst
/// pattern `(12, 9)` at `0.15` and `0.2`, `(3, 9)` at `0.25`). By the band
/// ([`crate::bank_margins::FIRM`]) `0.15` is the largest firm step; `0.2`
/// holds at `0.995×`, `0.5 %` under the limit: not firm, recorded, not
/// adopted; `0.25` fails. The old window's: `0.15` at `0.655×`, `0.2` over.
pub const LADDER: [(f64, f64); 3] = [(0.15, 0.637), (0.2, 0.995), (0.25, 1.426)];

/// The ladders of the picks' `SRAM` devices (#517's stored rows,
/// `tick/3200`; worst × the own `2°` cost): `SRAM 0.60 V` at `1 MHz` (`0.2`
/// holds at `0.956×`, not firm) and `SRAM 0.70 V` at `10 MHz` (`0.2` fails).
pub const SRAM_LADDERS: [[(f64, f64); 3]; 2] = [
    [(0.15, 0.607), (0.2, 0.956), (0.25, 1.376)],
    [(0.1, 0.412), (0.15, 0.728), (0.2, 1.114)],
];

/// #383's rule as written: the largest share of `cases` whose worst holds
/// (at most `1`), with its worst; no band.
pub fn as_written(cases: &[(f64, f64)]) -> Option<(f64, f64)> {
    cases
        .iter()
        .filter(|c| c.1 <= 1.0)
        .copied()
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// [model] The share at which the worst pattern reaches `worst`, on the
/// quadratic through the three measured steps `steps` (the larger root).
pub fn share_at(steps: &[(f64, f64); 3], worst: f64) -> f64 {
    let [(x0, y0), (x1, y1), (x2, y2)] = *steps;
    let (d1, d2) = ((y1 - y0) / (x1 - x0), (y2 - y1) / (x2 - x1));
    let a = (d2 - d1) / (x2 - x0);
    let b = d1 - a * (x0 + x1);
    let c = y0 - a * x0 * x0 - b * x0 - worst;
    (-b + (b * b - 4.0 * a * c).sqrt()) / (2.0 * a)
}

/// [model] The largest firm share with a continuous share ([`share_at`] at
/// [`crate::bank_margins::FIRM`]): `LVT 0.70 V`, `SRAM 0.60 V`, `SRAM 0.70 V`.
/// There the band leaves the even harmonics exactly `0.05×`: `#520`'s prior
/// `0.15` ladder residuals (`0.363×` / `0.393×` / `0.272×`; superseded on
/// `SRAM` by owner-adopted `SPLIT_ANCHOR` `[0.50, 0.45]×`, #586 / #663) are
/// what #383's `0.05` ladder leaves, a design allocation [I], not a measured
/// optimum.
pub const INTERPOLATED: [f64; 3] = [0.194, 0.199, 0.180];

/// The devices #383's rule as written gives (every step that holds counts),
/// recorded, not adopted (issue #520: the band
/// [`crate::bank_margins::FIRM`], the coordinator's default, chosen after
/// the results): `LVT 0.70 V` share `0.2` at `0.995×`, even budget
/// `0.005×`; `SRAM 0.60 V` share `0.2` at `0.956×`, `0.044×` (#517's
/// merged figures). The code's: [`crate::bank_margins::LVT_070`],
/// [`crate::bank_margins::SRAM_060`].
pub const AS_WRITTEN: [Device; 2] = [
    Device {
        joint: 0.2,
        worst: 0.995,
        even: 0.005,
        ..crate::bank_margins::LVT_070
    },
    Device {
        joint: 0.2,
        worst: 0.956,
        even: 0.044,
        ..crate::bank_margins::SRAM_060
    },
];

/// Reading (d) under the rule as written (recorded, not adopted): `A` =
/// `0.005 ×` the steady `LVT` rise = `0.0065` / `0.0252` points of `D`, the
/// sets on the picks' `SRAM` device and the worst pattern at `0.15`
/// (`tick/3200`), every entry a crossing.
pub const AS_WRITTEN_D: [Device; 2] = [
    Device {
        set: [
            (3, 0.3, 0.003),
            (5, 1.7, 0.006),
            (7, 4.7, 0.016),
            (9, 14.2, 0.076),
        ],
        joint: 0.15,
        worst: 0.730,
        even: 1.0,
        ..crate::bank_margins::SRAM_070
    },
    Device {
        set: [
            (3, 0.7, 0.012),
            (5, 2.2, 0.019),
            (7, 6.8, 0.032),
            (9, 22.0, 0.17),
        ],
        joint: 0.15,
        worst: 0.677,
        even: 1.0,
        ..crate::bank_margins::SRAM_060
    },
];

/// The `Evens` sets on every rail under [`AS_WRITTEN_D`] (recorded): the
/// largest rise over `A` and the sets over `A` (`10 MHz`, `1 MHz`).
pub const EVENS_AS_WRITTEN_D: [(f64, usize); 2] = [(3.0083, 12), (1.3484, 3)];

/// The turned law (15 stored runs of `tests/bank_relock_turned.rs`) under
/// [`AS_WRITTEN_D`] (recorded): every run locks and leaves again; the
/// fewest and the most cycles out after the first lock
/// (`tests/steady_loop_records.rs`). Under the band's (d) every drift run
/// stays.
pub const TURNED_AS_WRITTEN_D: (usize, usize) = (599, 2552);

/// The stored loop runs of `tests/bank_relock_turned.rs` judged under
/// [`AS_WRITTEN_D`] (recorded; `tests/steady_loop_records.rs`): per test (#453's weights with #426's hold;
/// #465's weights with seed 9's comparisons; the guarded hold on seed 9;
/// the guarded hold on seeds 12–14), the cycles within the joint budget
/// over the last 1024, at the 9th's amplitude as derived and at `15 %`.
pub const LOOP_D_AS_WRITTEN: [[&[usize]; 2]; 4] = [
    [
        &[90, 2, 0, 76, 113, 0, 0, 0, 0, 0, 16, 71],
        &[110, 2, 0, 76, 113, 0, 0, 39, 0, 0, 16, 74],
    ],
    [
        &[74, 0, 31, 97, 29, 0, 0, 0, 10, 24, 0],
        &[74, 0, 37, 123, 29, 67, 1, 0, 10, 24, 0],
    ],
    [&[26, 0, 24], &[26, 0, 24]],
    [
        &[4, 0, 0, 0, 34, 0, 0, 36, 4, 53, 0, 0, 44, 35, 69],
        &[26, 0, 37, 0, 34, 0, 0, 36, 20, 53, 0, 0, 44, 35, 75],
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_tells_a_crossing_from_a_ceiling_and_an_edge() {
        let c = [(2.0, 0.001), (5.0, 0.004)];
        assert_eq!(mark_of(&c, 0.003), Mark::Crossing);
        assert_eq!(mark_of(&c, 0.01), Mark::Ceiling);
        let broken = [(2.0, 0.001), (20.0, f64::INFINITY)];
        assert_eq!(mark_of(&broken, 0.003), Mark::Edge);
        assert_eq!(
            [Mark::Crossing, Mark::Ceiling, Mark::Edge].map(Mark::sign),
            ["", "^", "!"]
        );
        // the binding sign's mark: phase + crosses, − never reaches (its
        // largest error 45° binds only when it is the smaller margin)
        let up = vec![(2.0, 0.001), (10.0, 0.01)];
        let down = vec![(2.0, 0.0), (45.0, 0.001)];
        let am = vec![(5.0, 0.0), (20.0, 0.0)];
        let cs: Curves =
            std::array::from_fn(|_| [up.clone(), down.clone(), am.clone(), am.clone()]);
        // + crosses 0.005 at about 5.6°, − reaches 45° without crossing
        assert_eq!(marks(&cs, 0.005)[0], [Mark::Crossing, Mark::Ceiling]);
        // at 0.0005 both cross: + at 1°, − at 22.5°: + binds
        assert_eq!(marks(&cs, 0.0005)[1][0], Mark::Crossing);
    }

    #[test]
    fn the_3rds_amplitude_keeps_18s_2_percent_at_most() {
        let s: Set = [
            (3, 2.0, 0.021),
            (5, 4.0, 0.05),
            (7, 9.0, 0.1),
            (9, 30.0, 0.2),
        ];
        assert_eq!(with_18s_amplitude(s)[0], (3, 2.0, 0.02));
        let t: Set = [
            (3, 2.0, 0.017),
            (5, 4.0, 0.05),
            (7, 9.0, 0.1),
            (9, 30.0, 0.2),
        ];
        assert_eq!(with_18s_amplitude(t), t);
        assert_eq!(with_18s_amplitude(s)[1..], s[1..]);
    }

    #[test]
    fn the_premise_holds_only_above_the_resolution_on_both_signs() {
        assert!(holds(&[0.01, 0.02], 1e-5));
        assert!(!holds(&[0.01, -0.02], 1e-5));
        assert!(!holds(&[0.0005, 0.02], 1e-5));
        let got = [(1e-4, 2e-4); 8];
        let pin = [[0.01, 0.02]; 8];
        assert!(same_premise(&got, &pin, 1e-6));
        assert!(!same_premise(&got, &[[0.0101, 0.02]; 8], 1e-6));
        assert!(near_all(&[1.0, 2.0], &[1.0, 2.0004], 5e-4) && !near_all(&[1.0], &[1.0, 2.0], 1.0));
        assert_eq!(CASES.iter().filter(|c| c.0 == c.1).count(), 2);
        // the ladder: 0.15 and 0.2 hold, 0.25 fails; the budget is what 0.2 leaves
        assert_eq!(LADDER.map(|l| l.1 <= 1.0), [true, true, false]);
        let held = crate::bank_margins::joint_share(&LADDER).unwrap();
        let lvt = crate::bank_margins::LVT_070;
        assert_eq!((held.0, held.1), (lvt.joint, lvt.worst));
        assert!((lvt.even - (1.0 - held.1)).abs() < 1e-12 && lvt.even == 0.363);
        // the knife edges, recorded: 0.2 holds at 0.995× (LVT) and 0.956×
        // (SRAM 0.60 V), not firm; the rule as written would adopt them
        assert_eq!(crate::bank_margins::not_firm(&LADDER), vec![(0.2, 0.995)]);
        let w = AS_WRITTEN.map(|d| (d.joint, d.worst, d.even));
        assert_eq!(w, [(0.2, 0.995, 0.005), (0.2, 0.956, 0.044)]);
        assert!(
            AS_WRITTEN
                .iter()
                .all(|d| d.worst > crate::bank_margins::FIRM && d.worst <= 1.0)
        );
        assert_eq!(AS_WRITTEN_D.map(|d| d.worst), [0.730, 0.677]);
        assert_eq!(
            AS_WRITTEN_D.map(|d| d.set),
            [
                [
                    (3, 0.3, 0.003),
                    (5, 1.7, 0.006),
                    (7, 4.7, 0.016),
                    (9, 14.2, 0.076)
                ],
                [
                    (3, 0.7, 0.012),
                    (5, 2.2, 0.019),
                    (7, 6.8, 0.032),
                    (9, 22.0, 0.17)
                ]
            ]
        );
        // the rule as written on the ladders gives the records; the band the code's
        let ladders = [LADDER, SRAM_LADDERS[0], SRAM_LADDERS[1]];
        let aw = ladders.map(|l| as_written(&l).unwrap());
        assert_eq!(aw, [(0.2, 0.995), (0.2, 0.956), (0.15, 0.728)]);
        assert_eq!(AS_WRITTEN.map(|d| (d.joint, d.worst)), [aw[0], aw[1]]);
        let firm = ladders.map(|l| crate::bank_margins::joint_share(&l).unwrap());
        let ms = [
            &crate::bank_margins::LVT_070,
            &crate::bank_margins::SRAM_060,
            &crate::bank_margins::SRAM_070,
        ];
        assert!(
            firm.iter()
                .zip(ms)
                .all(|(f, d)| (f.0, f.1) == (d.joint, d.worst))
        );
        // [model] the continuous firm share: 0.194 / 0.199 / 0.180
        for (l, want) in ladders.iter().zip(INTERPOLATED) {
            let s = share_at(l, crate::bank_margins::FIRM);
            assert!((s - want).abs() < 6e-4 && s > 0.15 && s < 0.25, "{s}");
        }
        assert!((share_at(&LADDER, 1.0) - 0.2006).abs() < 1e-3);
        assert_eq!(EVENS_AS_WRITTEN_D, [(3.0083, 12), (1.3484, 3)]);
        assert_eq!(TURNED_AS_WRITTEN_D, (599, 2552));
        assert!((LADDER[1].1 * 1e3).round() == 995.0 && (LADDER[2].1 * 1e3).round() == 1426.0);
        assert_eq!(COST, crate::steady_margins::LVT_ANCHOR);
        assert_eq!(MARKS[0], MARKS[1]);
        assert_eq!(
            MARKS[0]
                .iter()
                .flatten()
                .filter(|m| **m == Mark::Ceiling)
                .count(),
            1
        );
        assert_eq!(PER_RAMP[0], PER_RAMP[1]);
        // the loop's step scale keeps #383's old-window set (its stored runs)
        let old = [
            (3, 2.0, 0.02),
            (5, 4.2, 0.042),
            (7, 10.7, 0.099),
            (9, 34.7, 0.20),
        ];
        assert_eq!(crate::bank_relock::STEPS, old);
        assert_eq!(crate::bank_margin::END_EFFECT, old);
        assert_eq!(END_EFFECT_LVT.set, old);
        assert_eq!((END_EFFECT_LVT.joint, END_EFFECT_LVT.worst), (0.15, 0.66));
        assert_eq!(RESOLUTION.map(|r| (r * 1e7).round()), [263.0, 1030.0]);
        let flat: Vec<f64> = PREMISE.iter().flatten().flatten().copied().collect();
        let (a, b, n) = crate::steady_margins::sums(&flat);
        assert!(
            (a - 21.4532).abs() < 1e-9 && (b - 335.9277).abs() < 1e-8 && n == 32,
            "{a} {b}"
        );
        assert_eq!(HYBRID_D.map(|d| d.worst), [0.341, 0.201]);
        assert_eq!(HYBRID_D[1].set[1], (5, 17.7, 0.20));
        // under the rule-as-written (d) no stored hold run keeps the joint budget
        let all: Vec<usize> = LOOP_D_AS_WRITTEN
            .iter()
            .flatten()
            .flat_map(|v| v.iter().copied())
            .collect();
        assert_eq!(
            (
                all.len(),
                all.iter().sum::<usize>(),
                *all.iter().max().unwrap()
            ),
            (82, 2167, 123)
        );
        assert_eq!(with_18s_amplitude(PER_RAMP[0]), crate::bank_margin::DERIVED);
        // the premise: every phase holds, every amplitude fails
        for (p, res) in PREMISE.iter().zip(RESOLUTION) {
            assert_eq!(
                p.map(|a| holds(&a, res)),
                [true, false, true, false, true, false, true, false]
            );
        }
    }
}
