//! The reference design's power clock as circuits (issue #18, slice 3): a
//! bank of LiNbO₃ resonators, one per odd harmonic of the 8-phase
//! trapezoid, in parallel on one phase's rail node, driving the 2LAL rail
//! load.
//!
//! **Source.** #142's reference design (owner, 2026-11-03, comment
//! 6618463133): a switchless harmonic-synthesis power clock, a phase-locked
//! bank of separate resonators, each on its fundamental mode at one odd
//! harmonic, connected in parallel on the rail node, LiNbO₃ thickness shear
//! with k²·Q ≈ 1575 and C_L = C₀. The harmonics are those of the plain
//! bank of [`crate::harmonic`] up to [`ORDER`]: #274 held the picks with
//! plain N = 9.
//!
//! **Each resonator** is a Butterworth–Van Dyke circuit: the static
//! capacitance `C₀` in parallel with the motional branch `R_m`–`L_m`–`C_m`,
//! `C_m = C₀ k²/(1 − k²)` (#142 comment 6617474902, §2) and
//! `R_m = √(L_m/C_m)/Q`. [`K2`] and [`QModel`] give every resonator the
//! reference design's material. The measurements use equal k²·Q (as
//! #142's bank estimate); #142's own row says higher harmonics have lower
//! k²·Q, so that is a lower bound on the loss, and [`QModel`] has two
//! sensitivity models.
//!
//! **Sizing.** Harmonic `k` of the node, amplitude `V_k`, needs the motional
//! current `kω C_node V_k` from its resonator, which dissipates
//! `π k C_node² V_k² / (Q_k C_m,k)` per cycle. With `Σ C₀,k` fixed, the sum
//! is least for `C₀,k ∝ |V_k| √(k/Q_k)` (the closed-form rule), and its
//! total is least for `Σ C₀,k` = the rest of the node's capacitance: so the
//! bank's static capacitance is the reference load [`C_REF`] (#142's
//! C_L = C₀). The rule's loss is about
//! `4π C_L (Σ_k |V_k| √(k/Q_k))² / (k²/(1 − k²))` per cycle
//! ([`loss_estimate`]; the trim and the cross-branch currents left out).
//! The rule is only the start: [`Design::new`] then minimizes the trimmed
//! bank's own loss over the split numerically (coordinate search on the
//! shares, the total fixed).
//!
//! **Trim.** Each resonator's `L_m` is set so that the node's susceptance
//! at its harmonic is zero with a stated load (the trim load): the bank then
//! rings at exactly `kω` and needs only its loss replaced ([`Design::trim`]).
//!
//! **The load.** The rail load is a series `R`–`C`: `N` 2LAL stages of
//! capacitance `c_s` behind their T-gate's on-resistance, so `C = N c_s`
//! with time constant `τ_s = R_on c_s` ([`Load`]). The ballast is the same
//! kind of branch ([`crate::bank_lock`]).

use crate::clocks::{FLAT_FRACTION, TICKS};
use crate::harmonic::{self, Bank};
use std::f64::consts::PI;
use std::ops::{Add, Div, Mul, Sub};

/// Electromechanical coupling k² of the reference resonator: LiNbO₃
/// thickness shear designed for power conversion, 5.94 MHz (Stanford IUS
/// 2022, in #142 comment 6617474902's table, k²·Q = 1575).
pub const K2: f64 = 0.45;

/// Unloaded Q of the reference resonator (same source).
pub const Q: f64 = 3500.0;

/// The 2LAL rail load per phase of one data step, and the bank's total
/// static capacitance: #142's C_L = C₀ = 20 pF (comment 6618463133, the
/// rail-resistance row's C_T = 40 pF), single-sourced from
/// [`recant_energy::calibrate::BANK_C_REF_F`].
pub use recant_energy::calibrate::BANK_C_REF_F as C_REF;

/// Highest harmonic of the bank (plain series, #274).
pub const ORDER: usize = 9;

/// The source resonator's frequency, Hz (the same source as [`Q`]).
pub const F_SOURCE: f64 = 5.94e6;

/// How the unloaded Q varies over the bank's harmonics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QModel {
    /// Every harmonic at [`Q`] (equal k²·Q): the measurements' model.
    Equal,
    /// `Q/k`: Q falls with the harmonic.
    InverseK,
    /// Constant `f·Q` through the source point (`Q · F_SOURCE / f`).
    ConstantFq,
}

impl QModel {
    /// Every model.
    pub const ALL: [QModel; 3] = [QModel::Equal, QModel::InverseK, QModel::ConstantFq];

    /// Label.
    pub fn name(self) -> &'static str {
        match self {
            QModel::Equal => "equal Q",
            QModel::InverseK => "Q/k",
            QModel::ConstantFq => "constant f·Q",
        }
    }

    /// The unloaded Q of the resonator of harmonic `k` at clock `f`.
    pub fn q(self, k: usize, f: f64) -> f64 {
        match self {
            QModel::Equal => Q,
            QModel::InverseK => Q / k as f64,
            QModel::ConstantFq => Q * F_SOURCE / (k as f64 * f),
        }
    }
}

/// One operating point: the #16 picks with #17's wires (#290).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    /// Label.
    pub name: &'static str,
    /// Clock frequency, Hz.
    pub f: f64,
    /// Rail swing, volts.
    pub vdd: f64,
}

/// The picks: 10 MHz SRAM 0.70 V and 1 MHz SRAM 0.60 V (#290).
pub const PICKS: [Pick; 2] = [
    Pick {
        name: "10 MHz, SRAM 0.70 V",
        f: 10e6,
        vdd: 0.70,
    },
    Pick {
        name: "1 MHz, SRAM 0.60 V",
        f: 1e6,
        vdd: 0.60,
    },
];

/// The ramp fraction `r/c` of the 8-phase timing ([`crate::clocks`]).
pub fn ramp_fraction() -> f64 {
    1.0 / (TICKS as f64 * (1.0 + FLAT_FRACTION))
}

/// A complex number (phasors).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cx {
    /// Real part.
    pub re: f64,
    /// Imaginary part.
    pub im: f64,
}

impl Cx {
    /// `re + j im`.
    pub const fn new(re: f64, im: f64) -> Cx {
        Cx { re, im }
    }
    /// `r e^{jφ}`.
    pub fn polar(r: f64, phi: f64) -> Cx {
        Cx::new(r * phi.cos(), r * phi.sin())
    }
    /// Magnitude.
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    /// Argument, radians.
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    /// The number times a real.
    pub fn scale(self, s: f64) -> Cx {
        Cx::new(self.re * s, self.im * s)
    }
}

impl Add for Cx {
    type Output = Cx;
    fn add(self, o: Cx) -> Cx {
        Cx::new(self.re + o.re, self.im + o.im)
    }
}

impl Sub for Cx {
    type Output = Cx;
    fn sub(self, o: Cx) -> Cx {
        Cx::new(self.re - o.re, self.im - o.im)
    }
}

impl Mul for Cx {
    type Output = Cx;
    fn mul(self, o: Cx) -> Cx {
        Cx::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

impl Div for Cx {
    type Output = Cx;
    fn div(self, o: Cx) -> Cx {
        let d = o.re * o.re + o.im * o.im;
        Cx::new(
            (self.re * o.re + self.im * o.im) / d,
            (self.im * o.re - self.re * o.im) / d,
        )
    }
}

/// One harmonic resonator (BVD).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resonator {
    /// Its harmonic of the clock.
    pub k: usize,
    /// Static capacitance, F.
    pub c0: f64,
    /// Motional capacitance, F.
    pub cm: f64,
    /// Motional inductance, H.
    pub lm: f64,
    /// Motional resistance, Ω.
    pub rm: f64,
}

impl Resonator {
    /// The motional branch's impedance at `w` (rad/s).
    pub fn z(&self, w: f64) -> Cx {
        Cx::new(self.rm, w * self.lm - 1.0 / (w * self.cm))
    }
    /// Series resonance, Hz.
    pub fn fs(&self) -> f64 {
        1.0 / (2.0 * PI * (self.lm * self.cm).sqrt())
    }
}

/// A series `R`–`C` rail load: capacitance and time constant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    /// Capacitance, F.
    pub c: f64,
    /// `R C` of one stage (the same for any number in parallel), s.
    pub tau: f64,
}

impl Load {
    /// The branch's admittance at `w`.
    pub fn y(&self, w: f64) -> Cx {
        if self.c == 0.0 {
            return Cx::default();
        }
        let jwc = Cx::new(0.0, w * self.c);
        jwc / Cx::new(1.0, w * self.tau)
    }
    /// The branch's resistance, Ω (0 for no load).
    pub fn r(&self) -> f64 {
        if self.c == 0.0 {
            0.0
        } else {
            self.tau / self.c
        }
    }
}

/// The bank of one phase at one pick.
#[derive(Debug, Clone, PartialEq)]
pub struct Design {
    /// The pick.
    pub pick: Pick,
    /// The waveform (plain series up to [`ORDER`]).
    pub bank: Bank,
    /// The resonators, harmonic order.
    pub res: Vec<Resonator>,
    /// The loads the trim was made for: data load and ballast.
    pub trim: (Load, Load),
    /// The Q model.
    pub qm: QModel,
}

/// The steady state of one harmonic.
#[derive(Debug, Clone, PartialEq)]
pub struct Harmonic {
    /// The harmonic.
    pub k: usize,
    /// Node voltage phasor.
    pub v: Cx,
    /// Each resonator's motional current phasor.
    pub i: Vec<Cx>,
    /// The sustaining current the node needs (`Y V`).
    pub j: Cx,
    /// Energy stored (time average), J.
    pub stored: f64,
    /// Power lost in the motional resistances, W.
    pub lost: f64,
}

impl Design {
    /// The bank at `pick` with Q model `qm`, trimmed for the loads `trim`
    /// (data, ballast), its static capacitance split by the closed-form
    /// rule and then by the least trimmed loss.
    pub fn new(pick: Pick, trim: (Load, Load), qm: QModel) -> Design {
        let mut d = Design::rule(pick, trim, qm);
        d.optimize();
        d
    }

    /// The bank split by the closed-form rule alone.
    pub fn rule(pick: Pick, trim: (Load, Load), qm: QModel) -> Design {
        let bank = Bank::ideal(ORDER);
        let rc = ramp_fraction();
        let weight =
            |k: usize| harmonic::coefficient(rc, k).abs() * (k as f64 / qm.q(k, pick.f)).sqrt();
        let shares: Vec<f64> = bank.harmonics().map(weight).collect();
        Design::with_shares(pick, trim, qm, &shares)
    }

    /// The bank with its static capacitance split in proportion to
    /// `shares`, trimmed.
    pub fn with_shares(pick: Pick, trim: (Load, Load), qm: QModel, shares: &[f64]) -> Design {
        let bank = Bank::ideal(ORDER);
        let total: f64 = shares.iter().sum();
        let res = bank
            .harmonics()
            .zip(shares)
            .map(|(k, sh)| {
                let c0 = C_REF * sh / total;
                let cm = c0 * K2 / (1.0 - K2);
                let w = 2.0 * PI * pick.f * k as f64;
                let lm = 1.0 / (w * w * cm);
                Resonator {
                    k,
                    c0,
                    cm,
                    lm,
                    rm: (lm / cm).sqrt() / qm.q(k, pick.f),
                }
            })
            .collect();
        let mut d = Design {
            pick,
            bank,
            res,
            trim,
            qm,
        };
        d.trim(trim);
        d
    }

    /// The static capacitance shares (summing to 1).
    pub fn shares(&self) -> Vec<f64> {
        self.res.iter().map(|r| r.c0 / self.c0()).collect()
    }

    /// Minimize the trimmed loss over the split: each share scaled up and
    /// down by a step that halves when no move helps, to 1e-4.
    fn optimize(&mut self) {
        let mut best = self.loss_per_cycle();
        let mut step: f64 = 0.25;
        while step > 1e-4 {
            let mut moved = false;
            for n in 0..self.res.len() {
                for dir in [1.0f64, -1.0] {
                    let mut sh = self.shares();
                    sh[n] *= (dir * step).exp();
                    let t = Design::with_shares(self.pick, self.trim, self.qm, &sh);
                    let l = t.loss_per_cycle();
                    if l < best {
                        best = l;
                        *self = t;
                        moved = true;
                    }
                }
            }
            if !moved {
                step /= 2.0;
            }
        }
    }

    /// The same bank after a temperature change: every series resonance
    /// moved by `ppm` (parts per million), Q kept.
    pub fn shifted(&self, ppm: f64) -> Design {
        self.shifted_by(|_| ppm)
    }

    pub(crate) fn shifted_by(&self, ppm: impl Fn(usize) -> f64) -> Design {
        let mut d = self.clone();
        for r in &mut d.res {
            let s = 1.0 + ppm(r.k) * 1e-6;
            r.lm /= s * s;
            r.rm = (r.lm / r.cm).sqrt() / self.qm.q(r.k, self.pick.f);
        }
        d
    }

    /// Set every `L_m` (and its `R_m`) so the node's susceptance at each
    /// harmonic is zero with the loads `t` (fixed point; the cross terms
    /// are small). A resonator at a harmonic the bank does not drive (an
    /// even-harmonic trap, [`crate::bank_even::trap`]) is not trimmed: it
    /// stays at its own series resonance, and it is in the node's
    /// admittance the others are trimmed against.
    pub fn trim(&mut self, t: (Load, Load)) {
        self.trim = t;
        for _ in 0..50 {
            let mut change = 0.0f64;
            for n in 0..self.res.len() {
                if !self.bank.harmonics().any(|k| k == self.res[n].k) {
                    continue;
                }
                let w = self.w(self.res[n].k);
                let rest = self.node_y(w, t) - self.branch_y(n, w);
                // the branch must cancel the rest's susceptance: B = −Im(rest)
                let s = rest.im;
                let r = self.res[n].rm;
                let x = (1.0 + (1.0 - 4.0 * s * s * r * r).max(0.0).sqrt()) / (2.0 * s);
                let cm = self.res[n].cm;
                let lm = (x + 1.0 / (w * cm)) / w;
                change = change.max((lm / self.res[n].lm - 1.0).abs());
                self.res[n].lm = lm;
                self.res[n].rm = (lm / cm).sqrt() / self.qm.q(self.res[n].k, self.pick.f);
            }
            if change < 1e-13 {
                break;
            }
        }
    }

    /// Angular frequency of harmonic `k`.
    pub fn w(&self, k: usize) -> f64 {
        2.0 * PI * self.pick.f * k as f64
    }

    /// The motional branch admittance of resonator `n` at `w`.
    fn branch_y(&self, n: usize, w: f64) -> Cx {
        Cx::new(1.0, 0.0) / self.res[n].z(w)
    }

    /// The bank's static capacitance, F.
    pub fn c0(&self) -> f64 {
        self.res.iter().map(|r| r.c0).sum()
    }

    /// The node's admittance at `w` with the loads `t`: static
    /// capacitances, motional branches and the loads.
    pub fn node_y(&self, w: f64, t: (Load, Load)) -> Cx {
        let mut y = Cx::new(0.0, w * self.c0()) + t.0.y(w) + t.1.y(w);
        for n in 0..self.res.len() {
            y = y + self.branch_y(n, w);
        }
        y
    }

    /// The target phasor of harmonic `k` (the plain bank's, volts; phase 0
    /// at the cycle's start, the high plateau's centre).
    pub fn target(&self, k: usize) -> Cx {
        let (a, ph) = self.bank.term(k, ramp_fraction());
        Cx::polar(a * self.pick.vdd, ph)
    }

    /// The target wave at cycle phase `theta`, volts.
    pub fn target_at(&self, theta: f64) -> f64 {
        self.bank.value(ramp_fraction(), theta) * self.pick.vdd
    }

    /// The steady state of every harmonic with the target node voltage and
    /// the trim loads.
    pub fn steady(&self) -> Vec<Harmonic> {
        self.bank
            .harmonics()
            .map(|k| {
                let w = self.w(k);
                let v = self.target(k);
                let i: Vec<Cx> = (0..self.res.len())
                    .map(|n| v * self.branch_y(n, w))
                    .collect();
                let mut stored =
                    0.25 * (self.c0() + self.trim.0.c + self.trim.1.c) * v.abs().powi(2);
                let mut lost = 0.0;
                for (r, i) in self.res.iter().zip(&i) {
                    let vc = *i / Cx::new(0.0, w * r.cm);
                    stored += 0.25 * (r.lm * i.abs().powi(2) + r.cm * vc.abs().powi(2));
                    lost += 0.5 * r.rm * i.abs().powi(2);
                }
                Harmonic {
                    k,
                    v,
                    i,
                    j: v * self.node_y(w, self.trim),
                    stored,
                    lost,
                }
            })
            .collect()
    }

    /// The motional resistances' loss per cycle in the steady state, J.
    pub fn loss_per_cycle(&self) -> f64 {
        self.steady().iter().map(|h| h.lost).sum::<f64>() / self.pick.f
    }

    /// The envelope time constant of harmonic `h` (`2 W / P`), cycles.
    pub fn tau_cycles(&self, h: &Harmonic) -> f64 {
        let total = h.lost
            + 0.5
                * h.v.abs().powi(2)
                * (self.trim.0.y(self.w(h.k)).re + self.trim.1.y(self.w(h.k)).re);
        2.0 * h.stored / total * self.pick.f
    }
}

/// The module's loss estimate per cycle for swing `vdd` and load `c_l`
/// (with `C₀ = c_l`), from the stated constants alone, J.
pub fn loss_estimate(vdd: f64, c_l: f64) -> f64 {
    let rc = ramp_fraction();
    let s: f64 = (1..=ORDER)
        .step_by(2)
        .map(|k| vdd * harmonic::coefficient(rc, k).abs() * (k as f64 / Q).sqrt())
        .sum();
    4.0 * PI * c_l * s * s / (K2 / (1.0 - K2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load() -> (Load, Load) {
        (
            Load {
                c: C_REF,
                tau: 1e-14,
            },
            Load { c: 0.0, tau: 0.0 },
        )
    }

    #[test]
    fn sizing_and_trim() {
        for p in PICKS {
            let d = Design::new(p, load(), QModel::Equal);
            assert!((d.c0() / C_REF - 1.0).abs() < 1e-12);
            // every harmonic's node susceptance is trimmed to zero; the
            // sustaining current is in phase with the target
            for h in d.steady() {
                let y = d.node_y(d.w(h.k), d.trim);
                assert!(y.im.abs() < 1e-9 * d.w(h.k) * C_REF, "{}: {y:?}", h.k);
                assert!((h.j / h.v).im.abs() < 1e-6 * (h.j / h.v).re.abs().max(1e-30));
            }
            // each resonator's series resonance sits below its harmonic
            for r in &d.res {
                assert!(r.fs() < p.f * r.k as f64 && r.fs() > 0.5 * p.f * r.k as f64);
            }
            assert_eq!(d.res.len(), ORDER.div_ceil(2));
        }
    }

    #[test]
    fn loss_against_the_estimate_from_the_stated_constants() {
        // the motional loss of the trimmed, optimized bank against the
        // module's closed form from K2 and Q alone: the bank loses more,
        // since the trim puts each series resonance below its harmonic (a
        // larger R_m) and the other resonators' branches draw current
        for p in PICKS {
            let d = Design::new(p, load(), QModel::Equal);
            let ratio = d.loss_per_cycle() / loss_estimate(p.vdd, C_REF);
            assert!(ratio > 1.31 && ratio < 1.35, "{}: {ratio}", p.name);
            // every resonator has the stated material's Q
            for r in &d.res {
                let q = 2.0 * PI * r.fs() * r.lm / r.rm;
                assert!((q / Q - 1.0).abs() < 1e-9, "{}: Q {q}", r.k);
            }
        }
    }

    #[test]
    fn the_split_is_a_least_loss_split() {
        let p = PICKS[0];
        let d = Design::new(p, load(), QModel::Equal);
        let best = d.loss_per_cycle();
        // below the closed-form rule and the rule without √(k/Q)
        let rule = Design::rule(p, load(), QModel::Equal).loss_per_cycle();
        let rc = ramp_fraction();
        let plain: Vec<f64> = d
            .bank
            .harmonics()
            .map(|k| harmonic::coefficient(rc, k).abs())
            .collect();
        let flat = Design::with_shares(p, load(), QModel::Equal, &plain).loss_per_cycle();
        assert!(best < rule && best < flat, "{best:e} {rule:e} {flat:e}");
        // the closed-form rule itself: its loss against its own estimate
        // (1.40×: the trim and the cross-branch currents)
        let r = rule / loss_estimate(p.vdd, C_REF);
        assert!(r > 1.39 && r < 1.41, "{r}");
        // and a local minimum: any share moved by ±1% loses more
        for n in 0..d.res.len() {
            for f in [1.01, 0.99] {
                let mut sh = d.shares();
                sh[n] *= f;
                let l = Design::with_shares(p, load(), QModel::Equal, &sh).loss_per_cycle();
                assert!(l > best, "share {n} × {f}");
            }
        }
    }

    #[test]
    fn q_models_and_drift() {
        let p = PICKS[1];
        assert_eq!(QModel::InverseK.q(3, p.f), Q / 3.0);
        assert!((QModel::ConstantFq.q(1, F_SOURCE) / Q - 1.0).abs() < 1e-12);
        // lower Q on the harmonics loses more
        let eq = Design::new(p, load(), QModel::Equal).loss_per_cycle();
        let ik = Design::new(p, load(), QModel::InverseK).loss_per_cycle();
        assert!(ik > eq);
        // a drift moves every series resonance by its ppm and keeps Q
        let d = Design::new(p, load(), QModel::Equal);
        let s = d.shifted(-160.0);
        for (a, b) in d.res.iter().zip(&s.res) {
            assert!((b.fs() / a.fs() - (1.0 - 160e-6)).abs() < 1e-12);
            assert!((2.0 * PI * b.fs() * b.lm / b.rm / Q - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn complex_arithmetic() {
        let a = Cx::new(1.0, 2.0);
        let b = Cx::new(-0.5, 0.25);
        let q = (a * b) / b;
        assert!((q - a).abs() < 1e-12);
        assert!((Cx::polar(2.0, 0.3).arg() - 0.3).abs() < 1e-12);
    }
}
