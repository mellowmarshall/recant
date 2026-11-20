//! The harmonic margins on steady cycles (issue #517, item 3).
//!
//! [`crate::bank_margin`]'s runs measure the old window, which ends with
//! the run and so carries the end effect of the ideal helper clamp on the
//! bank's wave ([`crate::bank_steady`]). [`measure`] makes the same runs
//! (the 2LAL buffer of [`crate::lal2_sweep`] at fan-out `Buffer`, the
//! trapezoid and every [`Error`]) through the steady entry point
//! ([`crate::cell_steady::measure`]) and returns them as
//! [`crate::bank_margin::Point`]s whose outcome is the steady window's, so
//! #383's rule as coded ([`crate::bank_margins::set_at`],
//! [`crate::bank_margins::joint_share`]) derives the margins from them
//! unchanged.

use crate::bank_margin::{Error, Point};
use crate::bank_step::Step;
use crate::cell_steady::{self, Steady};
use crate::clocks::{Shape, Timing};
use crate::lal2_sweep::CELL;
use crate::s2lal_sweep::Bench;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// ngspice runs at once.
pub const WORKERS: usize = 2;

/// The timing of a job at supply `vdd`: the trapezoid (`None`) or the bank
/// with `e`.
pub fn timing(vdd: f64, (ramp, e): (f64, Option<Error>)) -> Timing {
    Timing::new(vdd, ramp).with_shape(e.map_or(Shape::Trapezoid, Error::shape))
}

/// The steady runs of `jobs` (ramp, error; `None` the trapezoid) on the
/// bench `b` at supply `vdd` and `step`, metered or not, through
/// `dir/steady.tsv`, [`WORKERS`] at once: each as a margin [`Point`] and its
/// [`Steady`] run.
pub fn measure(
    b: &Bench,
    (vdd, meter): (f64, bool),
    dir: &Path,
    jobs: &[(f64, Option<Error>)],
    step: Step,
) -> Result<Vec<(Point, Steady)>, String> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&j) = jobs.get(i) else {
                        break;
                    };
                    let t = timing(vdd, j);
                    let r = cell_steady::measure(b, (CELL, meter), dir, (&t, &t), step);
                    out.lock().expect("the runs")[i] = Some(r);
                }
            }));
        }
    });
    out.into_inner()
        .expect("the runs")
        .into_iter()
        .zip(jobs)
        .map(|(r, &(ramp, error))| {
            let s = r.expect("every job ran")?;
            Ok((
                Point {
                    ramp,
                    error,
                    outcome: s.outcome.clone(),
                },
                s,
            ))
        })
        .collect()
}

/// The points alone.
pub fn points(runs: &[(Point, Steady)]) -> Vec<Point> {
    runs.iter().map(|r| r.0.clone()).collect()
}

/// The `2°` cost (the 3rd's `+2°` rise) on the picks' own device, steady
/// window, `tick/3200`, points of `D`: `10 MHz` (`SRAM 0.70 V`), `1 MHz`
/// (`SRAM 0.60 V`). The old window's (#506): `+0.0177` / `+0.0555`.
pub const COST: [f64; 2] = [0.0389, 0.0766];

/// #269's `LVT 0.70 V` `2°` rise (reading (d)'s anchor), steady window,
/// `tick/3200`, points of `D`, at the `10 MHz` and `1 MHz` ramps. The old
/// window's: `+1.2746` / `+5.0354`.
pub const LVT_ANCHOR: [f64; 2] = [1.2905, 5.0422];

/// Reading (c) on the old window (issue #506; replaced by steady
/// [`crate::bank_margins::READING_C`] in issue #524).
pub const END_EFFECT_C: [crate::bank_margins::Device; 2] = [
    crate::bank_margins::Device {
        set: [
            (3, 11.1, 0.05),
            (5, 21.2, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.332,
        even: 0.668,
        ..crate::bank_margins::SRAM_070
    },
    crate::bank_margins::Device {
        set: [
            (3, 13.9, 0.05),
            (5, 25.3, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20),
        ],
        joint: 0.15,
        worst: 0.146,
        even: 0.854,
        ..crate::bank_margins::SRAM_060
    },
];

/// The rises at the smallest measured error of each sign (`+2`, `−2`) per
/// harmonic (3rd, 5th, 7th, 9th) and kind (phase in degrees, amplitude in
/// percent), on the picks' own device, steady window, `tick/3200`, points
/// of `D` (rule R4: the premise holds on an axis where both are positive
/// and above the resolution). Per pick: `[3rd phase, 3rd amplitude, 5th
/// phase, …]`, each `[+2, −2]`.
pub const PREMISE: [[[f64; 2]; 8]; 2] = [
    [
        [0.0389, 0.0392],
        [-0.0164, 0.0450],
        [0.0077, 0.0078],
        [0.0203, -0.0151],
        [0.0011, 0.0011],
        [0.0081, -0.0072],
        [0.0001, 0.0001],
        [-0.0015, 0.0016],
    ],
    [
        [0.0766, 0.0768],
        [0.0259, 0.0431],
        [0.0173, 0.0174],
        [0.0272, -0.0156],
        [0.0018, 0.0018],
        [0.0152, -0.0134],
        [0.0002, 0.0002],
        [-0.0024, 0.0025],
    ],
];

/// The resolution of #506's probe (`EVEN × 0.01 .. 0.05`, the residual
/// from its line through 0), steady window, `tick/3200`, fraction of `D`.
pub const RESOLUTION: [f64; 2] = [7.83e-7, 1.42e-6];

/// #510's 4 "energy-lowering" single errors (the 7th at `+20°`, the 3rd
/// at `+5 %`, the 5th at `−5°`, the 9th at `+50 %`) on the steady window at
/// `tick/3200` (`tests/steady_recentre.rs`), points of `D` over nominal:
/// `[the rise, the rail alone, the gate drives alone]`, per pick. On the old
/// window all 4 lowered the energy, by the end effect in the gate drives.
pub const SINGLE: [[[f64; 3]; 4]; 2] = [
    [
        [0.1197, 0.1195, -0.0022],
        [0.0179, 0.0089, 0.0054],
        [0.0494, 0.0473, 0.0002],
        [-0.0234, -0.0250, 0.0017],
    ],
    [
        [0.2202, 0.2555, -0.0127],
        [0.2054, 0.0862, 0.0893],
        [0.1136, 0.0981, 0.0005],
        [-0.0334, -0.0578, 0.0276],
    ],
];

/// The `Evens` budget on every rail (#486's 12 sets at `10 MHz`, #494's 4
/// at `1 MHz`; `tests/bank_margin_rails.rs`, the steady window): per pick,
/// the largest rise of a set's worst single rail or rotated 3-clock vector
/// over the pick's own `2°` cost at `tick/3200` (`tick/400`: `0.4986×`,
/// `0.4440×`), the sets over the own even budget, the largest over
/// reading (d)'s `A` (at `tick/400`) and the sets over `A`. Under the
/// owner-adopted `SPLIT_ANCHOR` budgets (`0.50×` at `10 MHz`, `0.45×` at
/// `1 MHz`; #586 / #663), `0` of 12 and `0` of 4 sets exceed the own budget
/// (under #520's prior residual budgets `0.272×` / `0.393×`, `12` and `2`
/// exceeded; under the rule as written, `0.005 ×`:
/// [`crate::steady_lvt::EVENS_AS_WRITTEN_D`]).
pub const EVENS: [(f64, usize, f64, usize); 2] = [(0.4977, 0, 0.0414, 0), (0.4436, 0, 0.0186, 0)];

/// The worst sign pattern at the equal share `0.25` on the `1 MHz` pick's
/// device (one step past #383's ladder, whose top `0.2` holds there at
/// `0.956×`, not firm: issue #520's band), × the `2°` cost, `tick/3200` (`tests/steady_margins.rs`).
pub const PAST_LADDER: f64 = 1.376;

/// Whether the premise holds on axis `i` of pick `p` ([`PREMISE`]): both
/// rises above the resolution.
pub fn minimum(p: usize, i: usize) -> bool {
    PREMISE[p][i].iter().all(|r| *r / 100.0 > RESOLUTION[p])
}

/// The sum, the index-weighted sum and the count of `v`: a pinned table's
/// Tier 1 guard (a change of one value by `1e-4` moves a sum).
pub fn sums(v: &[f64]) -> (f64, f64, usize) {
    let w = v.iter().enumerate().map(|(i, x)| (i + 1) as f64 * x).sum();
    (v.iter().sum(), w, v.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pinned_figure_is_guarded_in_tier_1() {
        let near = |a: (f64, f64, usize), b: (f64, f64, usize)| {
            (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-8 && a.2 == b.2
        };
        let flat: Vec<f64> = PREMISE.iter().flatten().flatten().copied().collect();
        assert!(near(sums(&flat), (0.4054, 5.5645, 32)), "{:?}", sums(&flat));
        assert!(near(sums(&COST), (0.1155, 0.1921, 2)), "{:?}", sums(&COST));
        assert!(
            near(sums(&LVT_ANCHOR), (6.3327, 11.3749, 2)),
            "{:?}",
            sums(&LVT_ANCHOR)
        );
        let res = RESOLUTION.map(|x| x * 1e6);
        assert!(near(sums(&res), (2.203, 3.623, 2)), "{:?}", sums(&res));
        assert_eq!(sums(&[1.0, 2.0]), (3.0, 5.0, 2));
        // Evens: every measured trap-trim set sits within the owner-adopted
        // SPLIT_ANCHOR even budget (0 of 12 at 10 MHz <= 0.50×, 0 of 4 at
        // 1 MHz <= 0.45×; #586 / #663) and within the steady A
        let sram = [
            crate::bank_margins::SRAM_070.even,
            crate::bank_margins::SRAM_060.even,
        ];
        assert!(
            EVENS
                .iter()
                .zip(sram)
                .all(|(e, b)| e.0 <= b && e.1 == 0 && e.2 < 1.0 && e.3 == 0)
        );
        assert_eq!(
            EVENS.map(|e| ((e.0 * 1e4).round(), e.1, (e.2 * 1e4).round(), e.3)),
            [(4977.0, 0, 414.0, 0), (4436.0, 0, 186.0, 0)]
        );
        // at 1 MHz (issue #520's band): the adopted 0.15 is firm, 0.2 holds at
        // 0.956× but is not firm (recorded), 0.25 fails
        assert_eq!((PAST_LADDER * 1e3).round(), 1376.0);
        let (firm, edge) = (
            crate::bank_margins::SRAM_060,
            crate::steady_lvt::AS_WRITTEN[1],
        );
        assert!(
            firm.joint == 0.15 && firm.worst <= crate::bank_margins::FIRM,
            "{firm:?}"
        );
        assert!(edge.joint == 0.2 && edge.worst > crate::bank_margins::FIRM && edge.worst <= 1.0);
        let past = PAST_LADDER;
        assert!(past > 1.0 && edge.worst < past, "{past}");
        let single: Vec<f64> = SINGLE.iter().flatten().flatten().copied().collect();
        assert!(
            near(sums(&single), (1.3119, 16.0754, 24)),
            "{:?}",
            sums(&single)
        );
        // 3 of the 4 raise the energy at both picks; the gate drives alone
        // move it by at most 0.0893 points
        for p in SINGLE {
            assert_eq!(p.map(|e| e[0] > 0.0), [true, true, true, false]);
            assert!(p.iter().all(|e| e[2].abs() <= 0.0893));
        }
    }

    #[test]
    fn on_steady_cycles_every_phase_is_a_minimum_and_most_amplitudes_are_not() {
        // the phase axes (even in sign) at both picks; of the amplitudes,
        // only the 3rd's at 1 MHz
        for p in 0..2 {
            for k in 0..4 {
                assert!(minimum(p, 2 * k), "pick {p}, harmonic {k} phase");
                assert_eq!(
                    minimum(p, 2 * k + 1),
                    p == 1 && k == 0,
                    "pick {p}, harmonic {k} amplitude"
                );
            }
        }
        // the 3rd's ±2° phase: even within 0.00035 points (the old window: +0.0177 / −0.0420)
        assert!((PREMISE[0][0][0] - PREMISE[0][0][1]).abs() <= 3.5e-4);
        assert_eq!([PREMISE[0][0][0], PREMISE[1][0][0]], COST);
        // the resolution is under 1/400 of the cost (#506's: 1/234, 1/395)
        assert!((0..2).all(|p| COST[p] / 100.0 > 400.0 * RESOLUTION[p]));
        assert_eq!(
            (
                crate::bank_margins::READING_C[0].worst,
                crate::bank_margins::READING_C[1].worst
            ),
            (0.193, 0.108)
        );
        assert_eq!(
            (END_EFFECT_C[0].worst, END_EFFECT_C[1].worst),
            (0.332, 0.146)
        );
    }
}
