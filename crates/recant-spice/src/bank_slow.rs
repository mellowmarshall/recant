//! The slow loop (issue #370, item 3; the research note on #295): the
//! sustainer of one phase trimmed every `M` cycles from strobed sign
//! comparisons, in place of #321's per-cycle I/Q estimate
//! ([`crate::bank_loop`]). Its runs: [`crate::bank_slow_run`].
//!
//! **The comparisons.** Each cycle, 8 comparators strobe the node at the
//! bank phases `θ = 2π (j/8 + r/32)`, `r = n mod 4` ([`strobe`]), and
//! compare it with the target wave there plus a programmable offset (the
//! comparator's own, [`Slow::offset`], a fixed sign pattern of that size)
//! and its input noise ([`Slow::noise`], deterministic, Gaussian). 8 fixed
//! phases alone cannot tell the odd harmonics apart: with 8 samples per
//! cycle the 1st, 7th and 9th fall on one another (`9 ≡ 1`, `7 ≡ −1` mod 8)
//! and so do the 3rd and 5th. The strobes move by 1/32 cycle each cycle
//! (an edge delay with 4 settings), so 4 cycles see 32 phases and the
//! harmonics to the 9th stay apart. With chopping ([`Slow::chop`]) the
//! comparator's inputs are swapped and its output inverted after every
//! 4 cycles: the offset changes sign and averages out over 8 cycles at
//! every strobe phase. (A chop every other cycle does not: the strobe
//! setting `n mod 4` fixes `n mod 2`, so each strobe phase would always
//! see the same sign; in ngspice that loop left the margins with 5 mV of
//! offset, chopped or not.)
//!
//! **Sign-LMS.** Each decision `s = sign(target − v)` goes into up/down
//! counters weighted by `sign(cos kθ)` and `sign(sin kθ)` per harmonic,
//! and unweighted for the rail's mean ([`Acc`]). Every `M` cycles each
//! counter's sign steps that quadrature's drive ([`Slow::update`]): an
//! integral step `g δ` (`g` the gear: doubled while the sign repeats, up to
//! [`Slow::gears`] doublings, halved when it turns, a shift register) and a
//! proportional step `p δ` for this update only. `δ` moves the harmonic
//! by [`Slow::step`] of its #18 margin over the next `M` cycles through the
//! envelope (`ΔV = M ΔJ / K`, [`crate::bank_loop::envelope`]): over `M`
//! cycles the envelope's part is many times the node capacitance's, and
//! in phase with the drive. The proportional step damps the loop: the
//! envelope integrates the drive, and an integral step alone on an
//! integrating plant does not settle.

use crate::bank::{Cx, Design, ORDER};
use crate::bank_cosim::Drive;
use crate::bank_lock::{AMP_MARGIN, WAVE_MARGIN};
use crate::bank_loop::envelope;
use std::f64::consts::PI;

/// Comparators per phase.
pub const STROBES: usize = 8;

/// Strobe settings (cycles to visit every strobe phase).
pub const ROTATIONS: usize = 4;

/// Distinct `(n % ROTATIONS, j)` strobe phases.
pub const STROBE_SLOTS: usize = ROTATIONS * STROBES;

/// Relative area (and energy) of the dedicated 8-point-mean DC comparator in
/// [`StrobeMode::Antipodal`]: `2×` unit StrongARM area (`offset / √2`,
/// `noise / √2`), justified by [`crate::bank_corner_antipodal_pins::PINNED_DC_AREA_ABLATION`]
/// (`1×` suffers a `5.842 mV` `b1 = 299` outlier at `1 MHz SS -40 °C`, vs
/// `1.289 mV` and `300/300 b1 = 0` at `2×`).
pub const DC_COMP_AREA: usize = 2;

/// Comparator strobing topology per cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrobeMode {
    /// Legacy single-ended strobing (`8` comparators per cycle comparing
    /// `v(θ_j)` directly against `target(θ_j)`).
    #[default]
    SingleEnded,
    /// Antipodal differential odd-harmonic strobing (`8` comparators comparing
    /// `0.5 * (v(θ_j) − v(θ_j + π))` against `0.5 * (target(θ_j) − target(θ_j + π))`,
    /// plus `1` dedicated DC comparator comparing the 8-point full-cycle mean
    /// `(1/8) Σ_j v(θ_j)` against `0.5 * V_dd`). Cancels DC and all even
    /// harmonics (`k = 2, 4, 6`) identically before the 1-bit quantizers.
    Antipodal,
}

/// Precomputed per-strobe target voltages, complex harmonic unit vectors, and
/// sign-LMS weight tables for all [`STROBE_SLOTS`] phases of a [`Design`].
/// Eliminates repeated `sin`/`cos`/`target_at` evaluations inside replay loops
/// while keeping every floating-point value bit-identical.
#[derive(Debug, Clone)]
pub struct StrobeTable {
    /// `d.target_at(strobe(r, j))` for slot `r * STROBES + j`.
    pub target: [f64; STROBE_SLOTS],
    /// `Cx::polar(1.0, k as f64 * th)` for `k in 0..=ORDER`.
    pub polar: [[Cx; ORDER + 1]; STROBE_SLOTS],
    /// Sign-LMS `[cos, sin]` weights (`+1` or `-1`) per harmonic of `d.bank`.
    pub signs: Vec<Vec<[i64; 2]>>,
    /// Number of harmonics in `d.bank`.
    pub n_harm: usize,
}

impl StrobeTable {
    /// Build the strobe table for `d`.
    pub fn new(d: &Design) -> Self {
        let mut target = [0.0; STROBE_SLOTS];
        let mut polar = [[Cx::default(); ORDER + 1]; STROBE_SLOTS];
        let harms: Vec<usize> = d.bank.harmonics().collect();
        let n_harm = harms.len();
        let mut signs = Vec::with_capacity(STROBE_SLOTS);
        let sg = |x: f64| if x >= 0.0 { 1 } else { -1 };
        for r in 0..ROTATIONS {
            for j in 0..STROBES {
                let slot = r * STROBES + j;
                let th = strobe(r, j);
                target[slot] = d.target_at(th);
                for (k, p) in polar[slot].iter_mut().enumerate().skip(1) {
                    *p = Cx::polar(1.0, k as f64 * th);
                }
                let row: Vec<[i64; 2]> = harms
                    .iter()
                    .map(|&k| {
                        let kt = k as f64 * th;
                        [sg(kt.cos()), sg(kt.sin())]
                    })
                    .collect();
                signs.push(row);
            }
        }
        Self {
            target,
            polar,
            signs,
            n_harm,
        }
    }
}

/// The comparators' offset signs (a fixed pattern; each comparator's own
/// offset is [`Slow::offset`] times its sign).
const OFFSET_SIGNS: [f64; STROBES] = [1.0, -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0];

/// One slow loop's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slow {
    /// Cycles per drive step.
    pub m: usize,
    /// The comparators' programmable offset, V.
    pub offset: f64,
    /// Whether the comparators are chopped.
    pub chop: bool,
    /// The comparators' input noise (σ), V.
    pub noise: f64,
    /// The voltage step per update, fraction of the harmonic's margin.
    pub step: f64,
    /// The proportional step, in integral steps.
    pub p: f64,
    /// The integral step's largest gear, doublings.
    pub gears: u32,
}

/// The defaults: an update moves a harmonic by a tenth of its margin, the
/// proportional step is two of them, no gear (in ngspice a gear of up to
/// 2⁴ made the loop diverge at M = 32: the errors grew to 40% within 1000
/// cycles); 1 mV of offset, chopped; 1 mV of noise (a comparator at the
/// energy of [`crate::bank_slow_cost`]'s defaults sits above its kT floor
/// [I]).
pub const SLOW: Slow = Slow {
    m: 32,
    offset: 1e-3,
    chop: true,
    noise: 1e-3,
    step: 0.1,
    p: 2.0,
    gears: 0,
};

/// The bank phase of strobe `j` in cycle `n`.
pub fn strobe(n: usize, j: usize) -> f64 {
    2.0 * PI * (j as f64 / STROBES as f64 + (n % ROTATIONS) as f64 / (STROBES * ROTATIONS) as f64)
}

/// A standard normal number for decision `(n, j)` of the loop `seed`
/// (Box–Muller on a 64-bit mix).
fn normal(seed: u64, n: usize, j: usize) -> f64 {
    let mix = |x: u64| {
        let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let a = mix(seed ^ ((n as u64) << 8) ^ j as u64);
    let b = mix(a);
    let u = |x: u64| ((x >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
    (-2.0 * u(a).ln()).sqrt() * (2.0 * PI * u(b)).cos()
}

/// The sign-LMS counters of one update interval: the mean's, then per
/// harmonic (bank order) the cosine and sine counters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Acc {
    /// The mean.
    pub dc: i64,
    /// Per harmonic `[cos, sin]`.
    pub k: Vec<[i64; 2]>,
}

/// The loop's state between updates: the integral drive, each counter's
/// gear and last sign.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// The integral part of the drive.
    pub i: Drive,
    /// Per counter (the mean, then per harmonic cos and sin): gear, last
    /// sign.
    pub gear: Vec<(u32, i64)>,
}

impl State {
    /// The loop at the start drive `start`.
    pub fn new(start: &Drive) -> State {
        State {
            i: start.clone(),
            gear: vec![(0, 0); 1 + 2 * start.j.len()],
        }
    }
}

impl Slow {
    /// Comparator `j`'s decision in cycle `n` on the node voltage `v`
    /// (strobed at [`strobe`]): +1 if the node is below the target there
    /// (the drive must rise), −1 if above.
    pub fn decide(&self, d: &Design, seed: u64, n: usize, j: usize, v: f64) -> i64 {
        self.decide_at(d.target_at(strobe(n, j)), seed, n, j, v)
    }

    /// [`Slow::decide`] with the precomputed `target = d.target_at(strobe(n, j))`.
    #[inline]
    pub fn decide_at(&self, target: f64, seed: u64, n: usize, j: usize, v: f64) -> i64 {
        let chop = if self.chop && (n / ROTATIONS) % 2 == 1 {
            -1.0
        } else {
            1.0
        };
        let off = self.offset * OFFSET_SIGNS[j] * chop + self.noise * normal(seed, n, j);
        if target - v + off >= 0.0 { 1 } else { -1 }
    }

    /// Dedicated DC comparator decision in cycle `n` on the 8-point full-cycle
    /// mean `v_dc` against `target_dc` (`0.5 * V_dd`), using [`DC_COMP_AREA`].
    #[inline]
    pub fn decide_dc(&self, target_dc: f64, seed: u64, n: usize, v_dc: f64) -> i64 {
        self.decide_dc_area(target_dc, seed, n, v_dc, DC_COMP_AREA)
    }

    /// [`Slow::decide_dc`] with explicit DC comparator relative area `area`
    /// (`offset / √area`, `noise / √area`). Uses `j = STROBES` (`8`),
    /// bit-disjoint from odd comparator indices `0..STROBES` in [`normal`].
    #[inline]
    pub fn decide_dc_area(
        &self,
        target_dc: f64,
        seed: u64,
        n: usize,
        v_dc: f64,
        area: usize,
    ) -> i64 {
        let chop = if self.chop && (n / ROTATIONS) % 2 == 1 {
            -1.0
        } else {
            1.0
        };
        let inv_sqrt = (area as f64).sqrt().recip();
        let off = (self.offset * chop + self.noise * normal(seed, n, STROBES)) * inv_sqrt;
        if target_dc - v_dc + off >= 0.0 { 1 } else { -1 }
    }

    /// Count decision `s` of strobe `j` in cycle `n` into `acc`.
    pub fn count(&self, d: &Design, acc: &mut Acc, n: usize, j: usize, s: i64) {
        acc.dc += s;
        self.count_odd(d, acc, n, j, s);
    }

    /// Count odd-harmonic decision `s` of strobe `j` in cycle `n` into `acc.k`
    /// without modifying `acc.dc`.
    pub fn count_odd(&self, d: &Design, acc: &mut Acc, n: usize, j: usize, s: i64) {
        let th = strobe(n, j);
        acc.k.resize(d.bank.harmonics().count(), [0, 0]);
        let sg = |x: f64| if x >= 0.0 { 1 } else { -1 };
        for (a, k) in acc.k.iter_mut().zip(d.bank.harmonics()) {
            let kt = k as f64 * th;
            a[0] += s * sg(kt.cos());
            a[1] += s * sg(kt.sin());
        }
    }

    /// [`Slow::count`] using precomputed strobe signs from `table` (requires
    /// `acc.k.len() == table.n_harm`).
    #[inline]
    pub fn count_with(&self, table: &StrobeTable, acc: &mut Acc, n: usize, j: usize, s: i64) {
        acc.dc += s;
        self.count_odd_with(table, acc, n, j, s);
    }

    /// [`Slow::count_odd`] using precomputed strobe signs from `table` (requires
    /// `acc.k.len() == table.n_harm`).
    #[inline]
    pub fn count_odd_with(&self, table: &StrobeTable, acc: &mut Acc, n: usize, j: usize, s: i64) {
        let slot = (n % ROTATIONS) * STROBES + j;
        for (a, sg) in acc.k.iter_mut().zip(&table.signs[slot]) {
            a[0] += s * sg[0];
            a[1] += s * sg[1];
        }
    }

    /// Sample one cycle's `STROBES` voltages into `acc` under `mode`.
    ///
    /// [`StrobeMode::SingleEnded`] is bit-identical to looping [`Slow::decide`]
    /// and [`Slow::count`] over `j = 0..STROBES`. [`StrobeMode::Antipodal`]
    /// pairs same-cycle causal strobes `(strobed[j], strobed[(j + 4) % 8])`
    /// via [`crate::bank_corner_even_policy::antipodal_odd_sample`] and feeds
    /// the 8-point full-cycle mean `(1/8) Σ_j strobed[j]` to [`Slow::decide_dc`].
    pub fn sample_cycle(
        &self,
        d: &Design,
        mode: StrobeMode,
        acc: &mut Acc,
        (seed, n): (u64, usize),
        strobed: &[f64],
    ) {
        debug_assert_eq!(strobed.len(), STROBES);
        match mode {
            StrobeMode::SingleEnded => {
                for (j, &v) in strobed.iter().enumerate() {
                    let dec = self.decide(d, seed, n, j, v);
                    self.count(d, acc, n, j, dec);
                }
            }
            StrobeMode::Antipodal => {
                let half = STROBES / 2;
                for j in 0..STROBES {
                    let ja = (j + half) % STROBES;
                    let t_odd = crate::bank_corner_even_policy::antipodal_odd_sample(
                        d.target_at(strobe(n, j)),
                        d.target_at(strobe(n, ja)),
                    );
                    let v_odd = crate::bank_corner_even_policy::antipodal_odd_sample(
                        strobed[j],
                        strobed[ja],
                    );
                    let dec = self.decide_at(t_odd, seed, n, j, v_odd);
                    self.count_odd(d, acc, n, j, dec);
                }
                let v_dc = strobed.iter().sum::<f64>() / STROBES as f64;
                acc.dc += self.decide_dc(0.5 * d.pick.vdd, seed, n, v_dc);
            }
        }
    }

    /// [`Slow::sample_cycle`] using precomputed [`StrobeTable`] targets/signs
    /// and `target_dc = 0.5 * d_ctrl.pick.vdd` (`acc.k.len() == table.n_harm`).
    #[inline]
    pub fn sample_cycle_with(
        &self,
        table: &StrobeTable,
        target_dc: f64,
        mode: StrobeMode,
        acc: &mut Acc,
        (seed, n): (u64, usize),
        strobed: &[f64],
    ) {
        debug_assert_eq!(strobed.len(), STROBES);
        let base_slot = (n % ROTATIONS) * STROBES;
        match mode {
            StrobeMode::SingleEnded => {
                for (j, &v) in strobed.iter().enumerate() {
                    let dec = self.decide_at(table.target[base_slot + j], seed, n, j, v);
                    self.count_with(table, acc, n, j, dec);
                }
            }
            StrobeMode::Antipodal => {
                let half = STROBES / 2;
                for j in 0..STROBES {
                    let ja = (j + half) % STROBES;
                    let t_odd = crate::bank_corner_even_policy::antipodal_odd_sample(
                        table.target[base_slot + j],
                        table.target[base_slot + ja],
                    );
                    let v_odd = crate::bank_corner_even_policy::antipodal_odd_sample(
                        strobed[j],
                        strobed[ja],
                    );
                    let dec = self.decide_at(t_odd, seed, n, j, v_odd);
                    self.count_odd_with(table, acc, n, j, dec);
                }
                let v_dc = strobed.iter().sum::<f64>() / STROBES as f64;
                acc.dc += self.decide_dc(target_dc, seed, n, v_dc);
            }
        }
    }

    /// Each quadrature's drive step `δ`, A (the mean's first): the voltage
    /// step [`Slow::step`] of its margin over `M` cycles of envelope growth
    /// (the mean's margin: the wave margin, through the node's
    /// capacitance).
    pub fn deltas(&self, d: &Design) -> (f64, Vec<f64>) {
        let (kh, k0) = envelope(d);
        let m = self.m as f64;
        let dc = self.step * WAVE_MARGIN * d.pick.vdd * k0 / m;
        let h = d
            .bank
            .harmonics()
            .zip(kh)
            .map(|(k, kk)| self.step * AMP_MARGIN * d.target(k).abs() * kk / m)
            .collect();
        (dc, h)
    }

    /// The update after an interval with counters `acc`: the integral drive
    /// and gears of `st` moved, and the drive for the next `M` cycles.
    pub fn update(&self, d: &Design, st: &mut State, acc: &Acc) -> Drive {
        let (d0, dh) = self.deltas(d);
        let dh = dh.into_iter().map(|x| Cx::new(x, 0.0)).collect();
        self.update_by(st, acc, &(d0, dh))
    }

    /// [`Slow::update`] with the drive steps `(d0, dh)` given (the mean's,
    /// then per harmonic, complex: a step turned from the counters' phase;
    /// [`crate::bank_relock::Law::steps`]).
    pub fn update_by(&self, st: &mut State, acc: &Acc, (d0, dh): &(f64, Vec<Cx>)) -> Drive {
        let d0 = *d0;
        let sg = |x: i64| x.signum();
        // gear: doubled while the sign repeats, halved when it turns
        let mut step = |c: usize, s: i64| {
            let (g, last) = st.gear[c];
            let g = if s == 0 {
                g
            } else if s == last {
                (g + 1).min(self.gears)
            } else {
                g.saturating_sub(1)
            };
            st.gear[c] = (g, if s == 0 { last } else { s });
            (f64::from(1u32 << g) * s as f64, self.p * s as f64)
        };
        let (i0, p0) = step(0, sg(acc.dc));
        st.i.dc += d0 * i0;
        let mut out = Drive {
            j: Vec::new(),
            dc: st.i.dc + d0 * p0,
        };
        for (n, a) in acc.k.iter().enumerate() {
            // v = Re{V e^{jkθ}}: the cosine counter is Re E, the sine
            // counter −Im E
            let (ic, pc) = step(1 + 2 * n, sg(a[0]));
            let (is, ps) = step(2 + 2 * n, sg(a[1]));
            st.i.j[n] = st.i.j[n] + Cx::new(ic, -is) * dh[n];
            out.j.push(st.i.j[n] + Cx::new(pc, -ps) * dh[n]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Load, PICKS, QModel};

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn four_rotations_keep_the_odd_harmonics_apart() {
        // over 4 cycles the 32 strobes' sign weights of harmonic k
        // correlate with harmonic k's own wave, and with another odd
        // harmonic at most as a square wave does with its 3rd harmonic
        // (1/3; sampling at 32 phases folds its 5th, 7th or 11th onto a
        // lower one, up to 1/5: the 7th's weights see the 3rd)
        let d = design();
        let ks: Vec<usize> = d.bank.harmonics().collect();
        let corr = |k: usize, m: usize| -> f64 {
            (0..ROTATIONS)
                .flat_map(|n| (0..STROBES).map(move |j| strobe(n, j)))
                .map(|th| (k as f64 * th).cos().signum() * (m as f64 * th).cos())
                .sum::<f64>()
                / 32.0
        };
        for &k in &ks {
            let own = corr(k, k);
            assert!((own - 2.0 / PI).abs() < 0.03, "k={k}: {own}");
            for &m in ks.iter().filter(|&&m| m != k) {
                let x = corr(k, m).abs() / own;
                assert!(x < 0.34, "k={k} sees {m}: {x}");
            }
        }
        // 8 fixed strobes alone: the 9th looks like the 1st
        let fixed = |k: usize, m: usize| -> f64 {
            (0..STROBES)
                .map(|j| strobe(0, j))
                .map(|th| (k as f64 * th).cos().signum() * (m as f64 * th).cos())
                .sum::<f64>()
                / 8.0
        };
        assert!(fixed(1, 9).abs() / fixed(1, 1) > 0.9, "{}", fixed(1, 9));
    }

    #[test]
    fn the_decision_follows_the_error_offset_chop_and_noise() {
        let d = design();
        let quiet = Slow { noise: 0.0, ..SLOW };
        let (n, j) = (4, 2);
        let at = d.target_at(strobe(n, j));
        // below the target: drive up; above: down (offset 1 mV, sign −1)
        assert_eq!(quiet.decide(&d, 1, n, j, at - 2e-3), 1);
        assert_eq!(quiet.decide(&d, 1, n, j, at + 2e-3), -1);
        // inside the offset: cycles 0–3 see −1 mV, the chopped cycles 4–7
        // +1 mV, at the same strobe phase
        let at0 = d.target_at(strobe(0, j));
        assert_eq!(strobe(0, j), strobe(ROTATIONS, j));
        assert_eq!(quiet.decide(&d, 1, 0, j, at0 - 0.5e-3), -1);
        assert_eq!(quiet.decide(&d, 1, ROTATIONS, j, at0 - 0.5e-3), 1);
        assert_eq!(quiet.decide(&d, 1, 2 * ROTATIONS, j, at0 - 0.5e-3), -1);
        // noise: about half the decisions at the threshold each way
        let noisy = Slow {
            offset: 0.0,
            ..SLOW
        };
        let up: i64 = (0..4000)
            .map(|n| noisy.decide(&d, 7, n, 0, d.target_at(strobe(n, 0))))
            .sum();
        assert!(up.abs() < 200, "{up}");
    }

    #[test]
    fn an_update_steps_each_quadrature_by_its_sign_and_gear() {
        let d = design();
        let start = Drive {
            j: d.bank.harmonics().map(|_| Cx::new(1e-6, 0.0)).collect(),
            dc: 0.0,
        };
        let mut st = State::new(&start);
        let mut acc = Acc {
            dc: 5,
            k: vec![[3, -2], [0, 0], [-1, 1], [0, 0], [0, 0]],
        };
        let (d0, dh) = SLOW.deltas(&d);
        let geared = Slow { gears: 4, ..SLOW };
        let out = geared.update(&d, &mut st, &acc);
        // integral g δ (gear 0 → 1 on a first sign: a turn from none),
        // proportional p δ
        assert!((st.i.dc - d0).abs() < 1e-18 * d0.abs().max(1.0));
        assert!((out.dc - 3.0 * d0).abs() < 1e-9 * d0);
        // cos counter +, sin counter −: Re E > 0, −Im E < 0
        let want = Cx::new(1e-6, 0.0) + Cx::new(1.0, 1.0).scale(dh[0]);
        assert!((st.i.j[0] - want).abs() < 1e-12 * want.abs());
        assert!((out.j[0] - want - Cx::new(2.0, 2.0).scale(dh[0])).abs() < 1e-12 * want.abs());
        assert_eq!(out.j[1], start.j[1]);
        // the same sign again: the gear doubles the integral step; a turn
        // halves it back
        geared.update(&d, &mut st, &acc);
        assert!((st.i.dc - 3.0 * d0).abs() < 1e-9 * d0);
        acc.dc = -1;
        geared.update(&d, &mut st, &acc);
        assert!((st.i.dc - 2.0 * d0).abs() < 1e-9 * d0, "{}", st.i.dc / d0);
        // the step moves a harmonic by its share of the margin over M
        // cycles of envelope growth
        let (kh, _) = envelope(&d);
        let v = dh[4] * SLOW.m as f64 / kh[4];
        assert!((v / (AMP_MARGIN * d.target(9).abs()) - SLOW.step).abs() < 1e-12);
    }

    #[test]
    fn the_counters_of_a_pure_harmonic_error_read_its_phasor() {
        // a noise-free error at harmonic k only: each harmonic's cosine
        // counter has the sign of Re E and its sine counter that of −Im E
        // (E the phasor of target − v)
        let d = design();
        let quiet = Slow {
            noise: 0.0,
            offset: 0.0,
            ..SLOW
        };
        for (n, k) in d.bank.harmonics().enumerate() {
            for e in [
                Cx::new(1e-3, 0.6e-3),
                Cx::new(-0.8e-3, 0.9e-3),
                Cx::new(0.5e-3, -1.1e-3),
            ] {
                let mut acc = Acc::default();
                for c in 0..ROTATIONS {
                    for j in 0..STROBES {
                        let th = strobe(c, j);
                        let v = d.target_at(th) - (e * Cx::polar(1.0, k as f64 * th)).re;
                        let s = quiet.decide(&d, 0, c, j, v);
                        quiet.count(&d, &mut acc, c, j, s);
                    }
                }
                let a = acc.k[n];
                assert_eq!(a[0].signum(), e.re.signum() as i64, "k={k} {e:?}: {a:?}");
                assert_eq!(a[1].signum(), (-e.im).signum() as i64, "k={k} {e:?}: {a:?}");
                assert_eq!(acc.dc, 0, "k={k}: the mean sees no odd harmonic");
            }
        }
    }

    #[test]
    fn the_steps_are_the_formula_written_out() {
        // δ₀ = step · 1.1% · Vdd · (C₀ + C_REF) f / M; δ_k = step · 2% ·
        // |T_k| · 4 W_k / (|T_k|² T) / M
        let d = design();
        for m in [32, 128] {
            let s = Slow { m, ..SLOW };
            let (d0, dh) = s.deltas(&d);
            let want0 = s.step * 0.011 * d.pick.vdd * (d.c0() + C_REF) * d.pick.f / m as f64;
            assert!((d0 / want0 - 1.0).abs() < 1e-12, "{d0} {want0}");
            for (h, k) in d.steady().iter().zip(d.bank.harmonics()) {
                let t = d.target(k).abs();
                let kk = 4.0 * h.stored / (t * t / d.pick.f);
                let want = s.step * 0.02 * t * kk / m as f64;
                let got = dh[(k - 1) / 2];
                assert!((got / want - 1.0).abs() < 1e-12, "k={k}: {got} {want}");
            }
        }
    }

    #[test]
    fn antipodal_matches_single_ended_odd_counters_and_cancels_even_ripple() {
        let d = design();
        let tab = StrobeTable::new(&d);
        let ev = [
            Cx::polar(2.5e-3, -2.7),
            Cx::polar(1.3e-3, 0.8),
            Cx::polar(0.6e-3, -1.9),
        ];
        let mut acc_se = Acc::default();
        let mut acc_ap_clean = Acc::default();
        let mut acc_ap_even = Acc::default();
        let mut acc_ap_tab = Acc {
            dc: 0,
            k: vec![[0, 0]; tab.n_harm],
        };
        for c in 0..32 {
            let mut clean = [0.0; STROBES];
            let mut dirty = [0.0; STROBES];
            for j in 0..STROBES {
                let th = strobe(c, j);
                let err_odd = 3e-3 * (3.0 * th + 0.4).cos() - 2e-3 * (5.0 * th - 0.7).sin();
                let ev_v: f64 = [2usize, 4, 6]
                    .into_iter()
                    .zip(ev)
                    .map(|(k, x)| (x * Cx::polar(1.0, k as f64 * th)).re)
                    .sum();
                clean[j] = d.target_at(th) - err_odd;
                dirty[j] = clean[j] + ev_v;
            }
            SLOW.sample_cycle(&d, StrobeMode::SingleEnded, &mut acc_se, (42, c), &clean);
            SLOW.sample_cycle(
                &d,
                StrobeMode::Antipodal,
                &mut acc_ap_clean,
                (42, c),
                &clean,
            );
            SLOW.sample_cycle(&d, StrobeMode::Antipodal, &mut acc_ap_even, (42, c), &dirty);
            SLOW.sample_cycle_with(
                &tab,
                0.5 * d.pick.vdd,
                StrobeMode::Antipodal,
                &mut acc_ap_tab,
                (42, c),
                &dirty,
            );
        }
        assert_eq!(acc_ap_clean.k, acc_se.k);
        assert_eq!(acc_ap_even, acc_ap_clean);
        assert_eq!(acc_ap_tab, acc_ap_clean);
    }
}
