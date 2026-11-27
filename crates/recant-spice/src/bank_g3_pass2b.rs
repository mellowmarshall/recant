//! Gate 3b's Pass 2b (issue #774): the coupled finite-bank calibration
//! of each rail's DC and odd-harmonic drive from two short legs on the
//! seg0 deck, its diagnosis gate and `new_seg0`'s closure bars. No
//! ngspice here; the runs: [`crate::bank_g3_pass2b_run`].
//!
//! **The reading** ([`Reading`]). Per rail and cycle, with
//! `ΔV_k = v_k − V_tgt,k` (the even targets are `0`) and
//! `α_k = cos(3πk/4)`: `dV0 = v_0 − Vdd/2`,
//! `H_odd = Σ_{k odd} α_k Re ΔV_k`, `V_L = dV0 + H_odd`, the even sum
//! `H_even` (a diagnostic, never in `V_L`: vs `0` and vs Pass 2's ideal
//! `SIN` evens) and the single-edge term
//! `S_sin = Σ_{k odd} sin(3πk/4) Im ΔV_k`.
//!
//! **The legs.** Leg A runs the Pass 2 drive `(I_p2, J_p2)`; Leg B the
//! same moved by [`DI_STEP`] on DC and `2 α_k DI_STEP` on each odd
//! harmonic ([`stepped`]). Each is [`LEG_CYCLES`] cycles at a flat
//! ballast code on the streams [`LEG_STREAMS`]. Over cycles
//! [`LEG_WINDOW`], `V_A` and `V_B` give `G_fast = ΔI / (V_B − V_A)`, the
//! step `ΔI_cal = −G_fast V_A` and the drive `I_exact = I_p2 + ΔI_cal`,
//! `J_exact,k = J_p2,k + 2 α_k ΔI_cal` ([`calibrate`]).
//!
//! **The diagnosis** ([`diagnose`], Gate 3c) must pass before
//! `new_seg0` runs: its `G_fast` band, `C_DC` fit and C1a tail are
//! fitted, retrospective checks on the stored legs. **The closure**
//! ([`closure`]) reads `new_seg0`: 6a is linearity only (the shift from
//! `old_seg0` is `−V_A`), 6b and 6c are absolute zeros, and the
//! eigenvector bar holds 32 values to their prediction ([`predict`]).

use crate::bank::{Cx, Design};
use crate::bank_cosim::{Drive, Pattern};
use crate::bank_g3_replay_mc::{ODD, THETA_C, alpha};
use crate::bank_slow_block_seg::PhaseCycle;
use crate::clocks::TICKS;
use std::ops::Range;

/// Leg B's DC step, A.
pub const DI_STEP: f64 = -500e-9;

/// Cycles of a leg.
pub const LEG_CYCLES: usize = 8;

/// The cycles each leg is averaged over.
pub const LEG_WINDOW: Range<usize> = 4..8;

/// The legs' streams: disjoint from Gate 3's `Random`, `Seeded(1..3)`.
pub const LEG_STREAMS: [Pattern; 4] = [
    Pattern::Seeded(101),
    Pattern::Seeded(102),
    Pattern::Seeded(103),
    Pattern::Seeded(104),
];

/// The legs' flat ballast code (no toggles).
pub const LEG_CODE: u64 = 255;

/// The even harmonics of `H_even`.
pub const EVEN: [usize; 4] = [2, 4, 6, 8];

/// One rail cycle's reading (module notes), V.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// `v_0 − Vdd/2`.
    pub dv0: f64,
    /// `Σ_{k odd} α_k Re ΔV_k`.
    pub h_odd: f64,
    /// `Σ_{k even} α_k Re v_k`.
    pub h_even: f64,
    /// `Σ_{k even} α_k Re (v_k − Pass 2's v_k)`.
    pub h_even_p2: f64,
    /// `Σ_{k odd} sin(3πk/4) Im ΔV_k`.
    pub s_sin: f64,
}

impl Reading {
    /// `V_L = dV0 + H_odd`.
    pub fn v_l(&self) -> f64 {
        self.dv0 + self.h_odd
    }

    /// `V_H = dV0 − H_odd`.
    pub fn v_h(&self) -> f64 {
        self.dv0 - self.h_odd
    }
}

/// `ΔV_k` of the phasors `v` (the even targets are `0`).
pub fn delta(d: &Design, v: &[Cx], k: usize) -> Cx {
    match k % 2 {
        1 => v[k] - d.target(k),
        _ => v[k],
    }
}

/// The reading of the phasors `v` with Pass 2's phasors `p2`.
pub fn reading(d: &Design, v: &[Cx], p2: &[Cx]) -> Reading {
    let odd = |f: &dyn Fn(usize) -> f64| ODD.iter().map(|k| f(*k)).sum::<f64>();
    let even = |r: &dyn Fn(usize) -> Cx| EVEN.iter().map(|k| alpha(*k) * r(*k).re).sum();
    Reading {
        dv0: v[0].re - 0.5 * d.pick.vdd,
        h_odd: odd(&|k| alpha(k) * delta(d, v, k).re),
        h_even: even(&|k| v[k]),
        h_even_p2: even(&|k| v[k] - p2[k]),
        s_sin: odd(&|k| (k as f64 * THETA_C).sin() * delta(d, v, k).im),
    }
}

/// Per rail, per cycle, the readings of a segment's `cycles` with Pass
/// 2's phasors `p2[p]`.
pub fn readings(d: &Design, cycles: &[Vec<PhaseCycle>], p2: &[Vec<Cx>]) -> Vec<Vec<Reading>> {
    let r = cycles.iter().zip(p2);
    r.map(|(c, q)| c.iter().map(|y| reading(d, &y.co.v, q)).collect())
        .collect()
}

/// The mean of `f` over the cycles `w` of each rail's readings `r`.
pub fn window(r: &[Vec<Reading>], w: Range<usize>, f: fn(&Reading) -> f64) -> [f64; TICKS] {
    let n = w.len() as f64;
    std::array::from_fn(|p| r[p][w.clone()].iter().map(f).sum::<f64>() / n)
}

/// Per rail, the mean `V_L` over the cycles `w`, V.
pub fn v_mean(r: &[Vec<Reading>], w: Range<usize>) -> [f64; TICKS] {
    window(r, w, Reading::v_l)
}

/// The odd-harmonic drive of a DC change `di` (A): `2 α_k di` per odd
/// harmonic, in drive order.
pub fn step_j(di: f64) -> Vec<Cx> {
    ODD.iter()
        .map(|k| Cx::new(2.0 * alpha(*k) * di, 0.0))
        .collect()
}

/// `drive` moved by `di` (A) on DC and [`step_j`] on its harmonics.
///
/// Panics unless `drive` has one entry per odd harmonic ([`ODD`]).
pub fn stepped(drive: &Drive, di: f64) -> Drive {
    assert_eq!(drive.j.len(), ODD.len(), "a drive of the odd harmonics");
    let j = drive.j.iter().zip(step_j(di)).map(|(a, b)| *a + b);
    Drive {
        j: j.collect(),
        dc: drive.dc + di,
    }
}

/// Pass 2b's calibration of each rail (module notes).
#[derive(Debug, Clone, PartialEq)]
pub struct Cal {
    /// `G_fast = DI_STEP / (V_B − V_A)`, S.
    pub g_fast: [f64; TICKS],
    /// `ΔI_cal = −G_fast V_A`, A.
    pub di_cal: [f64; TICKS],
    /// The calibrated drives `(I_exact, J_exact)`.
    pub exact: Vec<Drive>,
    /// `I_p2 − G_fast dV0_A` (logged only), A.
    pub raw: [f64; TICKS],
}

/// [`Cal`] from the Pass 2 drives `p2`, the legs' window means `v_a`,
/// `v_b` and Leg A's window mean `dV0` `dv0_a` (V).
pub fn calibrate(
    p2: &[Drive],
    (v_a, v_b): (&[f64; TICKS], &[f64; TICKS]),
    dv0_a: &[f64; TICKS],
) -> Cal {
    let g_fast = std::array::from_fn(|p| DI_STEP / (v_b[p] - v_a[p]));
    let di_cal: [f64; TICKS] = std::array::from_fn(|p| -g_fast[p] * v_a[p]);
    Cal {
        g_fast,
        di_cal,
        exact: p2.iter().zip(di_cal).map(|(x, i)| stepped(x, i)).collect(),
        raw: std::array::from_fn(|p| p2[p].dc - g_fast[p] * dv0_a[p]),
    }
}

/// What the diagnosis gate reads (module notes).
#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    /// Every leg within `[50 %, 100 %]` of its estimate, at most 6 GiB.
    pub budget: bool,
    /// Each leg's wall time, s.
    pub wall: [f64; 2],
    /// Each leg's logic on all four slices.
    pub logic: [bool; 2],
    /// `V_A`, V.
    pub v_a: [f64; TICKS],
    /// `G_fast`, S.
    pub g_fast: [f64; TICKS],
    /// `(V_B − V_A)` at cycle 7 less at cycle 4, V.
    pub recip_v: [f64; TICKS],
    /// The same of `H_odd`, V.
    pub recip_h: [f64; TICKS],
    /// The settling fit's `C_DC` per parity (even, odd), F ([`c_dc_fit`]).
    pub c_dc: [f64; 2],
    /// Clock cycle period (`Timing::cycle`), s.
    pub cycle: f64,
}

/// A leg's largest wall time, s.
pub const WALL: f64 = 1680.0;

/// `V_A`'s band per parity (even, odd rails), V.
pub const V_A_BAND: [(f64, f64); 2] = [(0.34e-3, 0.44e-3), (0.39e-3, 0.49e-3)];

/// `G_fast`'s band per parity, S: Gate 3c's fitted retrospective check
/// on the stored Leg A and Leg B (±10 % of 0.542 / 0.612 mS).
pub const G_BAND: [(f64, f64); 2] = [(0.488e-3, 0.596e-3), (0.551e-3, 0.673e-3)];

/// The largest `G_fast` spread within a parity, `(max − min) / max`.
pub const G_SPREAD: f64 = 0.05;

/// The reciprocity bars: C1a on `V_L` (less [`tail`]), C1b on `H_odd`, V.
pub const RECIP: (f64, f64) = (0.011e-3, 0.020e-3);

/// The rail node's DC capacitance in the netlist, F
/// (`c0 + C_REF + Σ c_m`; Gate 3c's C1a tail).
pub const C_DC_NET: f64 = 57.0303e-12;

/// The settling fit's `C_DC` band (57.03 pF ± 15 %), F.
pub const C_DC_BAND: (f64, f64) = (48.5e-12, 65.6e-12);

/// `(V_B − V_A)` at cycle 7 less at cycle 4 per rail, of `f`.
pub fn recip(a: &[Vec<Reading>], b: &[Vec<Reading>], f: fn(&Reading) -> f64) -> [f64; TICKS] {
    let at = |p: usize, c: usize| f(&b[p][c]) - f(&a[p][c]);
    std::array::from_fn(|p| at(p, 7) - at(p, 4))
}

/// C1a's first-order `RC` tail of a rail of `G_fast` `g` (S) at clock
/// period `cycle` (`Timing::cycle`, s): what the cycle means of the step
/// still settle from cycle 4 to 7, V.
pub fn tail(g: f64, cycle: f64) -> f64 {
    if !(cycle.is_finite() && cycle > 0.0) {
        return f64::NAN;
    }
    let tau = C_DC_NET / (g * cycle);
    let decay = |c: f64| (-c / tau).exp();
    (DI_STEP / g) * tau * (1.0 - decay(1.0)) * (decay(4.0) - decay(7.0))
}

/// The fit `y(c) = y_∞ (1 − A e^{−c/τ})` on `c = 1 .. 8` (τ on a grid
/// of 0.001 cycles in `[0.1, 8)`, least squares at each τ): `(τ, y_∞, A,
/// residual sum of squares)`.
pub fn fit_settle(y: &[f64]) -> (f64, f64, f64, f64) {
    let mut best = (f64::MAX, 0.0, 0.0, 0.0);
    for i in 100..8000 {
        let tau = f64::from(i) * 0.001;
        let x: Vec<f64> = (1..8).map(|c| (-(c as f64) / tau).exp()).collect();
        let (mx, my) = (mean(x.iter().copied()), mean(y[1..8].iter().copied()));
        let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
        let sxy: f64 = x
            .iter()
            .zip(&y[1..8])
            .map(|(a, b)| (a - mx) * (b - my))
            .sum();
        let b = sxy / sxx;
        let a0 = my - b * mx;
        let r: f64 = x
            .iter()
            .zip(&y[1..8])
            .map(|(v, w)| (w - a0 - b * v).powi(2))
            .sum();
        if r < best.0 {
            best = (r, tau, a0, -b / a0);
        }
    }
    (best.1, best.2, best.3, best.0)
}

/// Per parity, the legs' `C_DC = τ (DI_STEP / ΔV_∞) T` at clock period
/// `cycle` (`Timing::cycle`, s) from [`fit_settle`] of the parity's mean
/// `ΔV_L(c)` over `c = 0 .. 8`, F.
pub fn c_dc_fit(a: &[Vec<Reading>], b: &[Vec<Reading>], cycle: f64) -> [f64; 2] {
    std::array::from_fn(|par| {
        let y: Vec<f64> = (0..LEG_CYCLES)
            .map(|c| {
                let d = (par..TICKS)
                    .step_by(2)
                    .map(|p| b[p][c].v_l() - a[p][c].v_l());
                d.sum::<f64>() / 4.0
            })
            .collect();
        let (tau, vinf, _, _) = fit_settle(&y);
        tau * (DI_STEP / vinf) * cycle
    })
}

/// `(max − min) / max` of `g` over the rails of parity `par`.
/// `NaN` (a failed spread) if any of them is not positive.
pub fn spread(g: &[f64; TICKS], par: usize) -> f64 {
    let x = || g.iter().skip(par).step_by(2).copied();
    if x().any(|v| v.is_nan() || v <= 0.0) {
        return f64::NAN;
    }
    let (hi, lo) = (x().fold(f64::MIN, f64::max), x().fold(f64::MAX, f64::min));
    (hi - lo) / hi
}

/// Whether `d`'s driven harmonics are [`ODD`] (a leg's step covers them).
pub fn check_odd(d: &Design) -> Result<(), String> {
    let h: Vec<usize> = d.bank.harmonics().collect();
    match h == ODD {
        true => Ok(()),
        false => Err(format!("driven harmonics {h:?}, not {ODD:?}")),
    }
}

/// Whether `x` is past `bar` (a `NaN` is).
fn past(x: f64, bar: f64) -> bool {
    x.is_nan() || x > bar
}

/// The diagnosis gate's failures (none: run `new_seg0`).
pub fn diagnose(x: &Diag) -> Vec<String> {
    let mut f = Vec::new();
    let mv = |v: f64| v * 1e3;
    if !x.budget {
        f.push("a leg outside [50 %, 100 %] of its estimate or over 6 GiB".into());
    }
    for (leg, (w, ok)) in ["A", "B"].iter().zip(x.wall.iter().zip(x.logic)) {
        if *w > WALL {
            f.push(format!("Leg {leg} took {w:.0} s > 1,680 s"));
        }
        if !ok {
            f.push(format!("Leg {leg}'s logic failed"));
        }
    }
    for p in 0..TICKS {
        let ((vl, vh), (gl, gh)) = (V_A_BAND[p % 2], G_BAND[p % 2]);
        if !(vl..=vh).contains(&x.v_a[p]) {
            let (v, l, h) = (mv(x.v_a[p]), mv(vl), mv(vh));
            f.push(format!("φ{p} V_A {v:.4} mV outside [{l:.2}, {h:.2}]"));
        }
        if !(gl..=gh).contains(&x.g_fast[p]) {
            let (g, l, h) = (mv(x.g_fast[p]), mv(gl), mv(gh));
            f.push(format!("φ{p} G_fast {g:.4} mS outside [{l:.3}, {h:.3}]"));
        }
        let c1a = (x.recip_v[p] - tail(x.g_fast[p], x.cycle)).abs();
        if past(c1a, RECIP.0) {
            f.push(format!(
                "φ{p} C1a |ΔV_L(c7 − c4) − tail| {:.4} mV > 0.011",
                mv(c1a)
            ));
        }
        if past(x.recip_h[p].abs(), RECIP.1) {
            let h = mv(x.recip_h[p]);
            f.push(format!("φ{p} C1b ΔH_odd(c7 − c4) {h:.4} mV > 0.020"));
        }
    }
    for par in 0..2 {
        let s = spread(&x.g_fast, par);
        if past(s, G_SPREAD) {
            f.push(format!(
                "parity {par} G_fast spread {:.2} % > 5 %",
                100.0 * s
            ));
        }
        let c = x.c_dc[par];
        if !(C_DC_BAND.0..=C_DC_BAND.1).contains(&c) {
            f.push(format!(
                "parity {par} C_DC {:.2} pF outside [48.5, 65.6]",
                c * 1e12
            ));
        }
    }
    f
}

/// The eigenvector bar's windows: `new_seg0`'s (and `old_seg0`'s) cycles
/// and the legs' cycles whose step it adds.
pub const EIGEN: [(Range<usize>, Range<usize>); 2] = [(2..4, 2..4), (8..13, 4..8)];

/// The prospective eigenvector bar's line, V.
pub const EIGEN_BAR: f64 = 0.015e-3;

/// Per [`EIGEN`] window, per rail, a `dV0` and an `H_odd`, V.
pub type Pair = [[[f64; TICKS]; 2]; 2];

/// Each rail's share of the legs' step, `t_p = V_A / (V_A − V_B)`.
pub fn shares(v_a: &[f64; TICKS], v_b: &[f64; TICKS]) -> [f64; TICKS] {
    std::array::from_fn(|p| v_a[p] / (v_a[p] - v_b[p]))
}

/// `new_seg0`'s prediction (superposition): per window and rail,
/// `old + t_p (B − A)` of `dV0` and `H_odd` (`[window][dV0, H_odd]`).
pub fn predict(
    old: &[Vec<Reading>],
    (a, b): (&[Vec<Reading>], &[Vec<Reading>]),
    t: &[f64; TICKS],
) -> Pair {
    let fs: [fn(&Reading) -> f64; 2] = [|r| r.dv0, |r| r.h_odd];
    std::array::from_fn(|w| {
        let (wn, wl) = EIGEN[w].clone();
        std::array::from_fn(|i| {
            let (o, la, lb) = (
                window(old, wn.clone(), fs[i]),
                window(a, wl.clone(), fs[i]),
                window(b, wl.clone(), fs[i]),
            );
            std::array::from_fn(|p| o[p] + t[p] * (lb[p] - la[p]))
        })
    })
}

/// `new_seg0`'s measured `dV0` and `H_odd` per [`EIGEN`] window.
pub fn measured(new: &[Vec<Reading>]) -> Pair {
    let fs: [fn(&Reading) -> f64; 2] = [|r| r.dv0, |r| r.h_odd];
    std::array::from_fn(|w| std::array::from_fn(|i| window(new, EIGEN[w].0.clone(), fs[i])))
}

/// The closure bars: 6a; 6b mean; 6c mean, per rail (V).
pub const BARS: (f64, f64, (f64, f64)) = (0.030e-3, 0.020e-3, (0.020e-3, 0.035e-3));

/// The high loop's η line of `new_seg0`.
pub const ETA: (f64, f64) = (0.978, 0.9865);

/// What the closure verifier reads (module notes): `V_L` window means.
#[derive(Debug, Clone, PartialEq)]
pub struct Closure {
    /// `new_seg0` over `c = 8 .. 16`.
    pub new_8_16: [f64; TICKS],
    /// `old_seg0` over `c = 8 .. 16`.
    pub old_8_16: [f64; TICKS],
    /// Leg A's `V_A`.
    pub v_a: [f64; TICKS],
    /// `new_seg0` over `c = 2 .. 4`.
    pub new_2_4: [f64; TICKS],
    /// `new_seg0` over `c = 8 .. 13`.
    pub new_8_13: [f64; TICKS],
    /// `new_seg0`'s `dV0` and `H_odd` per window ([`measured`]).
    pub got: Pair,
    /// Their prediction ([`predict`]).
    pub pred: Pair,
    /// `new_seg0`'s logic on all four slices.
    pub logic: bool,
    /// The high loop's η `(slice, bank)`.
    pub eta: (f64, f64),
    /// Within `[50 %, 100 %]` of its estimate, at most 6 GiB.
    pub budget: bool,
    /// Wall time, s.
    pub wall: f64,
}

/// Arithmetic mean of `x` (`NaN` if empty).
pub fn mean(x: impl IntoIterator<Item = f64>) -> f64 {
    let (sum, n) = x
        .into_iter()
        .fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    sum / n as f64
}

fn worst(x: impl Iterator<Item = f64>) -> f64 {
    x.map(f64::abs).fold(0.0, f64::max)
}

/// The closure's failures, each labelled 6a (linearity only), 6b or 6c
/// (absolute), the eigenvector bar or its check (none: closed).
pub fn closure(x: &Closure) -> Vec<String> {
    let mut f = Vec::new();
    let (a, b, (c_mean, c_rail)) = BARS;
    let shift = (0..TICKS).map(|p| x.new_8_16[p] - x.old_8_16[p] + x.v_a[p]);
    let nan = shift.clone().any(f64::is_nan);
    let lin = worst(shift);
    if past(lin, a) || nan {
        f.push(format!(
            "6a (linearity only): max |shift + V_A| {:.4} mV > 0.030",
            lin * 1e3
        ));
    }
    let pre = mean(x.new_2_4).abs();
    if past(pre, b) {
        f.push(format!(
            "6b (absolute): |mean V(2..4)| {:.4} mV > 0.020",
            pre * 1e3
        ));
    }
    let post = mean(x.new_8_13).abs();
    if past(post, c_mean) {
        f.push(format!(
            "6c (absolute): |mean V(8..13)| {:.4} mV > 0.020",
            post * 1e3
        ));
    }
    let post_rail = worst(x.new_8_13.iter().copied());
    if past(post_rail, c_rail) || x.new_8_13.iter().any(|v| v.is_nan()) {
        f.push(format!(
            "6c (absolute): max |V(8..13)| {:.4} mV > 0.035",
            post_rail * 1e3
        ));
    }
    let names = [["2..4", "8..13"], ["dV0", "H_odd"]];
    for (w, wn) in names[0].iter().enumerate() {
        for (i, q) in names[1].iter().enumerate() {
            for p in 0..TICKS {
                let e = (x.got[w][i][p] - x.pred[w][i][p]).abs();
                if past(e, EIGEN_BAR) {
                    f.push(format!(
                        "eigenvector: φ{p} {q}({wn}) off by {:.4} mV > 0.015",
                        e * 1e3
                    ));
                }
            }
        }
    }
    if !x.logic {
        f.push("new_seg0's logic failed".into());
    }
    if x.eta.0 < ETA.0 || x.eta.1 < ETA.1 {
        f.push(format!(
            "η {:.5}/{:.5} under 0.978/0.9865",
            x.eta.0, x.eta.1
        ));
    }
    if !x.budget {
        f.push("new_seg0 outside [50 %, 100 %] of its estimate or over 6 GiB".into());
    }
    if x.wall > WALL {
        f.push(format!("new_seg0 took {:.0} s > 1,680 s", x.wall));
    }
    f
}
