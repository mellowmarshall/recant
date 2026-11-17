//! The waveform target of the harmonic bank and the search for a better
//! one on a pick's own device (issue #510, item 1).
//!
//! **A target** is the bank of order [`crate::bank::ORDER`] with offsets on
//! the 3rd, 5th, 7th and 9th harmonics ([`Params`]: phase in degrees of
//! the harmonic, amplitude in percent); the mean and the fundamental stay
//! nominal (they set the swing and the timing).
//!
//! **Equal function** ([`meets`], issue #510's run notes, written before
//! the search): beside the cell's own logic check (C1,
//! [`crate::s2lal_bench::Outcome::functional`]), the target's wave keeps
//! nominal's flat levels within [`LEVEL`] (C2), its flat ripple within
//! [`FLAT`] and its over/undershoot within [`OVERSHOOT`]× nominal's (C3),
//! and its 50 % crossings within [`MID_DEG`] and its 10–90 % time within
//! [`RISE`] of nominal's (C4).
//!
//! **The search** ([`search`]) is a coordinate search from nominal with
//! the steps [`STEPS`], a move kept when it gains at least [`GAIN`] of `D`.
//!
//! **Result** (`tests/bank_recentre.rs`, `tests/bank_recentre_block.rs`).
//! The search minimises the CELL BENCH: on each pick's bench it finds a
//! point within C1–C4 that lowers `ΔE/D` by `0.712` points of `D`
//! (`10 MHz`, [`SEARCHED_070`]) and `0.698` points (`1 MHz`,
//! [`SEARCHED_060`]); no coordinate step of `±1` / `±2` from it gains
//! `0.005` points ([`no_step_gains`]). The gain is in the gate drives (the
//! ideal helper clamps `č` and data drivers built from the wave), not in
//! the rail (the rail alone: `+0.076` / `−0.010` points). **The 8-phase
//! block rejects that point at both picks:** the block keeps more energy
//! on all 4 data patterns (3 new seeds and `Random`: `+0.040–0.041`
//! points at `1 MHz`, `+0.120–0.124` at `10 MHz`) and #142's block `G`
//! (from `Random`) falls, mostly through the larger 9th harmonic (the
//! block's delivered energy `×1.102` / `×1.085`). So the code keeps the
//! nominal target (`Bank::ideal(9)`) at both picks; the two points are a
//! record of the search, used by no design. Whether a better target exists
//! on the block was not tested.
//!
//! **Steady cycles (`tick/3200`, #524):** the split of `SEARCHED_070` /
//! `SEARCHED_060` vs nominal is `(t, nom)=+0.0763` / `−0.0140` pt,
//! `(nom, t)=+0.0188` / `+0.0572` pt, `(t, t)=+0.0912` / `−0.0055` pt.
//! Searching on the rail alone (`RAIL_SEARCHED_070` / `RAIL_SEARCHED_060`,
//! gates kept nominal) gains `−0.0302` pt (`+0.0315 → +0.0013` pt) at
//! `10 MHz` and `−0.0593` pt (`+0.0100 → −0.0493` pt) at `1 MHz`. On one
//! 8-phase steady block pattern (`Random`, `after_waves = 1`, `ramp/40`,
//! `< 3` seeds, block step not yet resolved), kept changes by
//! `−0.0427` / `−0.0423` pt (`del ×0.9989` / `×0.9948`, the same size as
//! the `ramp/40 → ramp/80` step difference of a shape change, `0.039–0.046 pt`).

use crate::harmonic::Bank;
use crate::harmonic_shape::Shape;

/// The 8 offsets: per harmonic of [`KS`], phase (°) then amplitude (%).
pub type Params = [f64; 8];

/// The harmonics a target moves.
pub const KS: [usize; 4] = [3, 5, 7, 9];

/// C2: the largest change of the flat-top and the flat-bottom means, V.
pub const LEVEL: f64 = 2e-3;

/// C3: the largest loss of the flat top's minimum or rise of the flat
/// bottom's maximum, V.
pub const FLAT: f64 = 10e-3;

/// C3: the largest overshoot and undershoot, times nominal's.
pub const OVERSHOOT: f64 = 2.0;

/// C4: the largest move of either 50 % crossing, degrees of the cycle.
pub const MID_DEG: f64 = 0.5;

/// C4: the largest change of the 10–90 % time, fraction of nominal's.
pub const RISE: f64 = 0.05;

/// The search's step levels (° and %), largest first.
pub const STEPS: [f64; 4] = [8.0, 4.0, 2.0, 1.0];

/// The smallest gain a move must make, fraction of `D` (`0.005` points).
pub const GAIN: f64 = 5e-5;

/// The search's run cap per pick.
pub const CAP: usize = 300;

/// The search's result on the `10 MHz` pick's bench (`SRAM 0.70 V`,
/// `tests/bank_recentre.rs`): `ΔE/D` `0.5214` points over the trapezoid,
/// nominal's `1.2331`.
pub const SEARCHED_070: Params = [2.0, 0.0, -8.0, 0.0, 9.0, 10.0, -16.0, 192.0];

/// The search's result on the `1 MHz` pick's bench (`SRAM 0.60 V`):
/// `0.4509` points, nominal's `1.1491`.
pub const SEARCHED_060: Params = [2.0, 0.0, 0.0, 8.0, 16.0, 0.0, -7.0, 136.0];

/// Rail-alone search (`tick/3200`, gates kept nominal) on `10 MHz SRAM 0.70 V`
/// (`tests/steady_benches.rs`): `ΔE/D = +0.0013` pt (nominal `+0.0315` pt).
pub const RAIL_SEARCHED_070: Params = [0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0];

/// Rail-alone search (`tick/3200`, gates kept nominal) on `1 MHz SRAM 0.60 V`
/// (`tests/steady_benches.rs`): `ΔE/D = −0.0493` pt (nominal `+0.0100` pt).
pub const RAIL_SEARCHED_060: Params = [0.0, -1.0, 0.0, -8.0, 0.0, 4.0, 0.0, 0.0];

/// The bank of the offsets `p`.
pub fn bank_of(p: &Params) -> Bank {
    KS.iter()
        .enumerate()
        .fold(Bank::ideal(crate::bank::ORDER), |b, (i, &k)| {
            let b = if p[2 * i] != 0.0 {
                b.with_phase(k, p[2 * i])
            } else {
                b
            };
            if p[2 * i + 1] != 0.0 {
                b.with_amplitude(k, p[2 * i + 1])
            } else {
                b
            }
        })
}

/// The constraints C2–C4 of bank `b` at ramp fraction `rc` and supply
/// `vdd`, against the nominal bank: `Err` names the first that fails.
pub fn meets(b: &Bank, rc: f64, vdd: f64) -> Result<(), String> {
    let (s, n) = (Shape::of(b, rc), Shape::of(&Bank::ideal(b.n), rc));
    let v = |x: f64| x * vdd;
    let checks = [
        (
            "C2 flat-top mean",
            v((s.top_mean - n.top_mean).abs()) <= LEVEL,
        ),
        (
            "C2 flat-bottom mean",
            v((s.bottom_mean - n.bottom_mean).abs()) <= LEVEL,
        ),
        ("C3 flat-top minimum", v(n.top_min - s.top_min) <= FLAT),
        (
            "C3 flat-bottom maximum",
            v(s.bottom_max - n.bottom_max) <= FLAT,
        ),
        ("C3 overshoot", s.peak - 1.0 <= OVERSHOOT * (n.peak - 1.0)),
        ("C3 undershoot", -s.trough <= OVERSHOOT * -n.trough),
        (
            "C4 rising 50 %",
            (s.mid - n.mid).abs().to_degrees() <= MID_DEG,
        ),
        (
            "C4 falling 50 %",
            (s.mid_fall - n.mid_fall).abs().to_degrees() <= MID_DEG,
        ),
        (
            "C4 10–90 %",
            ((s.rise_10_90 - n.rise_10_90) / n.rise_10_90).abs() <= RISE,
        ),
    ];
    match checks.iter().find(|c| !c.1) {
        Some(c) => Err(c.0.to_string()),
        None => Ok(()),
    }
}

/// One search's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The best offsets.
    pub best: Params,
    /// Its objective.
    pub value: f64,
    /// Points evaluated (runs).
    pub runs: usize,
    /// Whether the run cap stopped the search.
    pub capped: bool,
    /// The moves kept: (parameter, new value, objective).
    pub moves: Vec<(usize, f64, f64)>,
}

/// The coordinate search of the objective `eval` (a batch of points to
/// their objective, `None` where the cell fails its logic check) from
/// `start` (objective `v0`), over the points `ok` admits (C2–C4).
pub fn search(
    start: Params,
    v0: f64,
    ok: &dyn Fn(&Params) -> bool,
    eval: &mut dyn FnMut(&[Params]) -> Vec<Option<f64>>,
) -> Found {
    let mut f = Found {
        best: start,
        value: v0,
        runs: 0,
        capped: false,
        moves: Vec::new(),
    };
    let mut run = |f: &mut Found, pts: Vec<Params>| -> Vec<(Params, f64)> {
        let pts: Vec<Params> = pts.into_iter().filter(|p| ok(p)).collect();
        let pts: Vec<Params> = pts.into_iter().take(CAP.saturating_sub(f.runs)).collect();
        f.runs += pts.len();
        let vs = eval(&pts);
        pts.into_iter()
            .zip(vs)
            .filter_map(|(p, v)| v.map(|v| (p, v)))
            .collect()
    };
    for step in STEPS {
        loop {
            let mut moved = false;
            for i in 0..8 {
                let at = |p: &Params, d: f64| {
                    let mut q = *p;
                    q[i] += d;
                    q
                };
                let pts = vec![at(&f.best, step), at(&f.best, -step)];
                let got = run(&mut f, pts);
                let Some((p, v)) = got.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)) else {
                    continue;
                };
                if v > f.value - GAIN {
                    continue;
                }
                let dir = p[i] - f.best[i];
                (f.best, f.value) = (p, v);
                f.moves.push((i, p[i], v));
                moved = true;
                // keep going the same way while it gains
                loop {
                    let pts = vec![at(&f.best, dir)];
                    let next = run(&mut f, pts);
                    match next.first() {
                        Some(&(p, v)) if v <= f.value - GAIN => {
                            (f.best, f.value) = (p, v);
                            f.moves.push((i, p[i], v));
                        }
                        _ => break,
                    }
                }
            }
            if f.runs >= CAP {
                f.capped = true;
                return f;
            }
            if !moved {
                break;
            }
        }
    }
    f
}

/// The second-order points around `p`: `±1` and `±2` on each parameter.
pub fn around(p: &Params) -> Vec<(usize, f64, Params)> {
    let mut v = Vec::new();
    for i in 0..8 {
        for d in [-2.0, -1.0, 1.0, 2.0] {
            let mut q = *p;
            q[i] += d;
            v.push((i, d, q));
        }
    }
    v
}

/// Whether no coordinate step of [`around`] (with objective `values`,
/// `None` where not run) lowers `v` by [`GAIN`] or more. This is not a
/// minimum: a step may lower `v` by less than [`GAIN`], and only
/// coordinate steps of `±1` and `±2` are tried.
pub fn no_step_gains(v: f64, values: &[Option<f64>]) -> bool {
    values.iter().flatten().all(|x| *x > v - GAIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_searched_points_are_the_recorded_ones_and_meet_c2_to_c4() {
        // pinned: the replays of tests/bank_recentre.rs assert the search
        // returns exactly these
        assert_eq!(SEARCHED_070, [2.0, 0.0, -8.0, 0.0, 9.0, 10.0, -16.0, 192.0]);
        assert_eq!(SEARCHED_060, [2.0, 0.0, 0.0, 8.0, 16.0, 0.0, -7.0, 136.0]);
        assert_eq!(RAIL_SEARCHED_070, [0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            RAIL_SEARCHED_060,
            [0.0, -1.0, 0.0, -8.0, 0.0, 4.0, 0.0, 0.0]
        );
        for (p, vdd) in [
            (SEARCHED_070, 0.70),
            (SEARCHED_060, 0.60),
            (RAIL_SEARCHED_070, 0.70),
            (RAIL_SEARCHED_060, 0.60),
        ] {
            assert_eq!(meets(&bank_of(&p), 0.1, vdd), Ok(()), "{p:?}");
            // every value is on the search's 1-step grid
            assert!(p.iter().all(|x| x.fract() == 0.0));
        }
    }

    #[test]
    fn the_offsets_go_to_their_harmonics() {
        let b = bank_of(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(b.phase_deg[1..5], [1.0, 3.0, 5.0, 7.0]);
        assert_eq!(b.amp_pct[1..5], [2.0, 4.0, 6.0, 8.0]);
        assert_eq!((b.phase_deg[0], b.amp_pct[0]), (0.0, 0.0));
        assert!(bank_of(&[0.0; 8]).is_ideal());
    }

    #[test]
    fn nominal_meets_every_constraint_and_large_errors_do_not() {
        let rc = 0.1;
        assert_eq!(meets(&Bank::ideal(9), rc, 0.7), Ok(()));
        // #506's 4 single errors: 7th +20° raises the flat bottom's
        // maximum by 5.9 mV (within 10 mV) and moves the edges by 0.35°
        for p in [
            [0.0, 0.0, 0.0, 0.0, 20.0, 0.0, 0.0, 0.0],
            [0.0, 5.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -5.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 50.0],
        ] {
            assert_eq!(meets(&bank_of(&p), rc, 0.7), Ok(()), "{p:?}");
        }
        // the 3rd's amplitude +12 %: the flat top's mean moves 2.4 mV
        let up = bank_of(&[0.0, 12.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(meets(&up, rc, 0.7), Err("C2 flat-top mean".into()));
        // the 3rd's phase +10°: an edge moves more than 0.5°
        let ph = bank_of(&[10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!(meets(&ph, rc, 0.7).unwrap_err().starts_with("C"));
        // the 7th at +45°: more ripple than nominal's + 10 mV, or more overshoot
        let r = bank_of(&[0.0, 0.0, 0.0, 0.0, 45.0, 0.0, 0.0, 0.0]);
        assert!(meets(&r, rc, 0.7).is_err());
    }

    /// A quadratic bowl with its minimum at `m`, scaled per parameter.
    fn bowl(m: Params) -> impl Fn(&Params) -> f64 {
        move |p: &Params| {
            (0..8)
                .map(|i| 1e-5 * (p[i] - m[i]).powi(2) * (1.0 + i as f64))
                .sum::<f64>()
        }
    }

    #[test]
    fn the_search_walks_to_the_bowls_minimum_on_the_step_grid() {
        let m = [3.0, -5.0, 0.0, 12.0, 20.0, 0.0, -1.0, 7.0];
        let f = bowl(m);
        let mut eval = |pts: &[Params]| pts.iter().map(|p| Some(f(p))).collect();
        let got = search([0.0; 8], f(&[0.0; 8]), &|_| true, &mut eval);
        assert!(!got.capped);
        // every parameter where a 1-step gains at least GAIN is on m
        for (i, (b, w)) in got.best.iter().zip(m).enumerate() {
            assert!((b - w).abs() <= 1.0 + 1e-9, "{i}: {:?}", got.best);
        }
        assert!(got.value < f(&[0.0; 8]));
        assert!(got.moves.iter().all(|mv| mv.2 <= f(&[0.0; 8])));
    }

    #[test]
    fn the_search_keeps_out_of_points_the_constraints_refuse_and_cells_that_fail() {
        let m = [0.0, 0.0, 0.0, 0.0, 20.0, 0.0, 0.0, 0.0];
        let f = bowl(m);
        // C2–C4 stand-in: the 7th's phase at most 8; the cell fails at 16
        let ok = |p: &Params| p[4] <= 8.0;
        let mut eval = |pts: &[Params]| pts.iter().map(|p| (p[4] < 16.0).then(|| f(p))).collect();
        let got = search([0.0; 8], f(&[0.0; 8]), &ok, &mut eval);
        assert_eq!(got.best[4], 8.0);
        let mut eval = |pts: &[Params]| pts.iter().map(|p| (p[4] < 4.0).then(|| f(p))).collect();
        let got = search([0.0; 8], f(&[0.0; 8]), &|_| true, &mut eval);
        assert_eq!(got.best[4], 3.0);
    }

    #[test]
    fn a_gain_below_the_threshold_is_not_a_move() {
        // a bowl so shallow that the best step gains just under GAIN
        let f = |p: &Params| -0.99 * GAIN * (p[0] / 8.0).min(1.0);
        let mut eval = |pts: &[Params]| pts.iter().map(|p| Some(f(p))).collect();
        let got = search([0.0; 8], 0.0, &|_| true, &mut eval);
        assert_eq!(got.best, [0.0; 8]);
        assert!(got.moves.is_empty());
        // just over it: one move
        let g = |p: &Params| -1.01 * GAIN * (p[0] / 8.0).clamp(0.0, 1.0);
        let mut eval = |pts: &[Params]| pts.iter().map(|p| Some(g(p))).collect();
        let got = search([0.0; 8], 0.0, &|_| true, &mut eval);
        assert_eq!(got.best[0], 8.0);
    }

    #[test]
    fn the_cap_stops_the_search() {
        // a slope that never ends
        let f = |p: &Params| -p.iter().sum::<f64>();
        let mut eval = |pts: &[Params]| pts.iter().map(|p| Some(f(p))).collect();
        let got = search([0.0; 8], 0.0, &|_| true, &mut eval);
        assert!(got.capped && got.runs == CAP, "{}", got.runs);
    }

    #[test]
    fn no_step_gains_when_no_neighbour_is_lower_by_the_gain() {
        let pts = around(&[0.0; 8]);
        assert_eq!(pts.len(), 32);
        assert_eq!((pts[0].0, pts[0].1, pts[0].2[0]), (0, -2.0, -2.0));
        assert!(no_step_gains(
            1.0,
            &[Some(1.0), Some(1.0 - 0.99 * GAIN), None]
        ));
        assert!(!no_step_gains(1.0, &[Some(1.0), Some(1.0 - GAIN)]));
    }
}
