//! Gate 3c's opt-in parity-mode controller (issue #774, Law (b), the
//! locked spec S1–S10): the eight rails' DC and odd-harmonic drive set
//! from the slow loop's counters ([`crate::bank_slow::Acc`]) by parity
//! modes in place of #370's per-rail sign-LMS update. No ngspice here; the
//! run: [`crate::bank_slow_parity_run`].
//!
//! **Units.** Counts are counter values (`±1` per strobe). The drive
//! ([`ParityCtl::drive`]) is per rail `[dc, re1, im1, …, re9, im9]`
//! relative to the run's start drive: `dc` in `d0` (the law's DC step,
//! [`crate::bank_relock::Law::steps`]) and each harmonic in steps of its
//! own `dh_k`, applied as [`crate::bank_slow::Slow::update_by`] applies a
//! step (`ΔJ_k = (re + j im) dh_k`, [`apply`]). The gains [`ROW`] are mV
//! per cycle per step (`d0` for the DC).
//!
//! **The modes.** The common mode of each parity group (φ0, φ2, φ4, φ6
//! and φ1, φ3, φ5, φ7) is a P+I step on the summed DC counters every
//! [`MC`] cycles ([`ParityCtl::common`]); the three differential modes of
//! each group ([`MODES`]) integrate the 32-cycle DC counters
//! ([`ParityCtl::window`]). Each moves the high plateau `V_H` along the
//! direction `DC + (−HARM_k)` steps, `HARM_k = 2 α_k d0 / |dh_k|`
//! ([`Law::new`]; `α_k = cos(3πk/4)`), whose gain is
//! `G_H = g_dc − Σ g_k HARM_k`. The harmonic counters step their own
//! harmonics past a dead band [`HDB`] (integral plus [`P_HARM`] ×
//! proportional), the cosines kept orthogonal to [`NPL`], and the DC
//! takes out their `V_H` share (`Σ g_k ah_k / G_H`).
//!
//! **The hold** (S4, [`hold_scale`]): the pick's guarded hold
//! ([`crate::bank_settle::guarded_for`], unchanged) fed the counters with
//! every `|count| <= HOLD_DB` zeroed and unit steps; its scale multiplies
//! the harmonic steps only.

use crate::bank::Cx;
use crate::bank_cosim::Drive;
use crate::bank_g3_replay_mc::{ODD, alpha};
use crate::bank_settle::Stepper;
use crate::bank_slow::Acc;

/// The `V_H` gains `[g_dc, g_1, g_3, g_5, g_7, g_9]`, mV/cycle/step
/// (Step 1c's SPICE table; `g_7`, `g_9` the regression means).
pub const ROW: [f64; 6] = [
    3.1e-3,
    13.8e-3,
    -4.493e-3,
    -4.103e-3,
    4.66993e-3,
    0.994547e-3,
];

/// The plateau-neutral cosine direction `α_k ρ_k` (only its direction
/// enters: [`project`]).
pub const NPL: [f64; 5] = [-0.00586121, 0.00192899, 0.0015224, -0.00259791, -0.00103662];

/// Counts per mV of plateau error over a window (the comparators' slope).
pub const CPM: f64 = 62.0;
/// The window, cycles.
pub const M: usize = 32;
/// The common-mode step, cycles.
pub const MC: usize = 8;
/// Common steps per window.
pub const R: f64 = (M / MC) as f64;
/// The common mode's proportional gain.
pub const KC: f64 = 0.3;
/// The common mode's integral share.
pub const IC: f64 = 0.1;
/// The differential modes' gain.
pub const KD: f64 = 0.015;
/// The harmonic step per 16 counts past the dead band, steps.
pub const HP: f64 = 0.5;
/// The harmonic dead band, counts.
pub const HDB: f64 = 16.0;
/// The hold's dead band, counts (S4).
pub const HOLD_DB: i64 = 32;
/// The harmonics' proportional share.
pub const P_HARM: f64 = 1.5;

/// The differential modes over a parity group's four rails (`p/2` order).
pub const MODES: [[f64; 4]; 3] = [
    [1.0, -1.0, 1.0, -1.0],
    [1.0, 0.0, -1.0, 0.0],
    [0.0, 1.0, 0.0, -1.0],
];
/// The modes' squared norms.
pub const MNORM: [f64; 3] = [4.0, 2.0, 2.0];

/// The differential step per count `[parity][mode]`, `d0`: Fable's
/// `KD / (MNORM · CPM · STAT)` with the circulant ring's mode gains
/// `STAT` (mV/cycle/d0; [`stat`] reads them back).
pub const DD: [[f64; 3]; 2] = [
    [0.01337917, 0.00840432, 0.00840432],
    [0.01055995, 0.00866967, 0.00866967],
];

/// The mode gains `STAT[parity][mode]` that [`DD`] implies.
pub fn stat() -> [[f64; 3]; 2] {
    std::array::from_fn(|p| std::array::from_fn(|m| KD / (MNORM[m] * CPM * DD[p][m])))
}

/// One rail's counters or drive: `[dc, re1, im1, …, re9, im9]`.
pub type Row = [f64; 11];

/// The law's direction terms from the DC step `d0` and the harmonic
/// steps `dh` (A, [`crate::bank_relock::Law::steps`]; S5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Law {
    /// `HARM_k = 2 α_k d0 / |dh_k|`, steps per `d0`.
    pub harm: [f64; 5],
    /// `G_H = g_dc − Σ g_k HARM_k`, mV/cycle/`d0`.
    pub g_h: f64,
    /// The common step per count, `KC / (4 CPM G_H M)`, `d0`.
    pub dc: f64,
}

impl Law {
    /// The terms of the steps `(d0, dh)` (five odd harmonics).
    pub fn new(d0: f64, dh: &[Cx]) -> Result<Law, String> {
        if !d0.is_finite()
            || d0 <= 0.0
            || dh.len() != ODD.len()
            || dh.iter().any(|x| !x.abs().is_finite() || x.abs() <= 0.0)
        {
            return Err(format!("steps d0 {d0:e}, {} harmonics", dh.len()));
        }
        let harm: [f64; 5] = std::array::from_fn(|k| 2.0 * alpha(ODD[k]) * d0 / dh[k].abs());
        let g_h = ROW[0] - (0..5).map(|k| ROW[1 + k] * harm[k]).sum::<f64>();
        if !(g_h.is_finite() && g_h > 0.0) {
            return Err(format!(
                "Law::new: G_H must be finite and positive, got {g_h}"
            ));
        }
        let dc = KC / (4.0 * CPM * g_h * M as f64);
        if !dc.is_finite() {
            return Err(format!("Law::new: dC must be finite, got {dc}"));
        }
        Ok(Law { harm, g_h, dc })
    }
}

/// A rail's counters as a [`Row`] (bank order).
pub fn row(a: &Acc) -> Row {
    let mut r = [0.0; 11];
    r[0] = a.dc as f64;
    for (k, x) in a.k.iter().take(5).enumerate() {
        r[1 + 2 * k] = x[0] as f64;
        r[2 + 2 * k] = x[1] as f64;
    }
    r
}

/// `cs` less its part along [`NPL`].
pub fn project(cs: &mut [f64; 5]) {
    let dot = |a: &[f64; 5], b: &[f64; 5]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let f = dot(cs, &NPL) / dot(&NPL, &NPL);
    cs.iter_mut().zip(NPL).for_each(|(c, n)| *c -= f * n);
}

/// A harmonic count's step past the dead band: `sign · (|c| − HDB)⁺ / 16 · HP`.
pub fn step(c: f64) -> f64 {
    c.signum() * (c.abs() - HDB).max(0.0) / 16.0 * HP
}

/// The counters `a` with every `|count| <= HOLD_DB` zeroed (S4).
pub fn hold_acc(a: &Acc) -> Acc {
    let db = |x: i64| if x.abs() <= HOLD_DB { 0 } else { x };
    Acc {
        dc: db(a.dc),
        k: a.k.iter().map(|x| [db(x[0]), db(x[1])]).collect(),
    }
}

/// The guarded hold's scale per harmonic for the window that ends cycle
/// `n` with counters `a` (S4: [`hold_acc`] and unit steps through `st`).
pub fn hold_scale(st: &mut Stepper, n: usize, a: &Acc) -> [f64; 5] {
    let unit = (1.0, vec![Cx::new(1.0, 0.0); 5]);
    let (_, h) = st.at(n, &hold_acc(a), &unit);
    std::array::from_fn(|k| h[k].re)
}

/// `start` moved by the drive `a` ([`ParityCtl::drive`]) at the steps
/// `(d0, dh)`.
pub fn apply(start: &Drive, a: &Row, (d0, dh): (f64, &[Cx])) -> Drive {
    Drive {
        dc: start.dc + a[0] * d0,
        j: start
            .j
            .iter()
            .enumerate()
            .map(|(k, j)| match dh.get(k) {
                Some(s) if k < 5 => *j + Cx::new(a[1 + 2 * k], a[2 + 2 * k]) * *s,
                _ => *j,
            })
            .collect(),
    }
}

/// The controller's state (module notes).
#[derive(Debug, Clone, PartialEq)]
pub struct ParityCtl {
    /// The direction terms.
    pub law: Law,
    /// Per parity, the common mode's integral, `d0`.
    pub ic: [f64; 2],
    /// Per parity, the common mode's drive (integral + proportional), `d0`.
    pub uc: [f64; 2],
    /// Per parity and mode, the differential integral, `d0`.
    pub id: [[f64; 3]; 2],
    /// Per rail, the harmonic integral, steps (`[re1, im1, …]`).
    pub integ: [[f64; 10]; 8],
    /// Per rail, the harmonic drive, steps.
    pub ah: [[f64; 10]; 8],
    /// Per rail, the DC count at the last common step of this window.
    pub snap: [f64; 8],
}

impl ParityCtl {
    /// The controller at the start drive (every term zero).
    pub fn new(law: Law) -> ParityCtl {
        ParityCtl {
            law,
            ic: [0.0; 2],
            uc: [0.0; 2],
            id: [[0.0; 3]; 2],
            integ: [[0.0; 10]; 8],
            ah: [[0.0; 10]; 8],
            snap: [0.0; 8],
        }
    }

    /// The common step on the rails' DC counts `counts` of one [`MC`]
    /// interval: per parity `e = Σ counts · R² · dC`, `ic += IC e / R`,
    /// `uc = ic + e`.
    pub fn common(&mut self, counts: &[f64; 8]) {
        for p in 0..2 {
            let s: f64 = (0..4).map(|j| counts[p + 2 * j]).sum::<f64>() * R * R;
            let e = s * self.law.dc;
            self.ic[p] += IC * e / R;
            self.uc[p] = self.ic[p] + e;
        }
    }

    /// The common step inside a window: `running` is each rail's DC count
    /// so far in it.
    pub fn sub_window(&mut self, running: &[f64; 8]) {
        let delta: [f64; 8] = std::array::from_fn(|p| running[p] - self.snap[p]);
        self.common(&delta);
        self.snap = *running;
    }

    /// The window's update on its counters `acc` (`u`: the window's index;
    /// the first has had no common step, so its last interval reads
    /// `acc / R`) with the hold's scale `scale_h` on the harmonic steps.
    pub fn window(&mut self, acc: &[Row; 8], u: usize, scale_h: Option<&[[f64; 5]; 8]>) {
        for (p, a) in acc.iter().enumerate() {
            let mut stp = [0.0; 10];
            for i in 0..10 {
                // the sine counter reads −Im E ([`crate::bank_slow`])
                let c = if i % 2 == 1 { -a[1 + i] } else { a[1 + i] };
                stp[i] = step(c);
            }
            if let Some(s) = scale_h {
                for k in 0..5 {
                    stp[2 * k] *= s[p][k];
                    stp[2 * k + 1] *= s[p][k];
                }
            }
            let mut cs: [f64; 5] = std::array::from_fn(|k| stp[2 * k]);
            project(&mut cs);
            for k in 0..5 {
                stp[2 * k] = cs[k];
            }
            for i in 0..10 {
                self.integ[p][i] += stp[i];
                self.ah[p][i] = self.integ[p][i] + P_HARM * stp[i];
            }
        }
        let last: [f64; 8] = std::array::from_fn(|p| match u {
            0 => acc[p][0] / R,
            _ => acc[p][0] - self.snap[p],
        });
        self.common(&last);
        self.snap = [0.0; 8];
        for p in 0..2 {
            for m in 0..3 {
                let s: f64 = (0..4).map(|j| acc[p + 2 * j][0] * MODES[m][j]).sum();
                self.id[p][m] += DD[p][m] * s;
            }
        }
    }

    /// Per rail, the drive relative to the start (module notes).
    pub fn drive(&self) -> [Row; 8] {
        std::array::from_fn(|p| {
            let (q, j) = (p % 2, p / 2);
            let mut u = self.uc[q] + (0..3).map(|m| self.id[q][m] * MODES[m][j]).sum::<f64>();
            u -= (0..5).map(|k| self.ah[p][2 * k] * ROW[1 + k]).sum::<f64>() / self.law.g_h;
            let mut a = [0.0; 11];
            a[0] = u;
            a[1..].copy_from_slice(&self.ah[p]);
            for k in 0..5 {
                a[1 + 2 * k] -= self.law.harm[k] * u;
            }
            a
        })
    }
}
