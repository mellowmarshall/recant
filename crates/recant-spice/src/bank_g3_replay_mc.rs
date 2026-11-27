//! Gate 3b's two-way coupled replay (issue #774; the one-way plant:
//! [`crate::bank_g3_replay`]): the slow loop's decisions exactly as
//! [`crate::bank_g3_replay::closed`] makes them, on a rail plant with a
//! node of [`C_DC`] and the helper clamps' odd-harmonic shunt.
//!
//! **The plant** ([`Rail2`], [`Coupling`]). The rail mean moves toward
//! `v_eq = dV0_err + Δdc / G − α_s H` with the node's time constant
//! `C_DC / G`, where `H = Σ_k α_k Re(ΔV_k)` over the drive's harmonic
//! response and `α_k = cos(3πk/4)` ([`alpha`]). The shunt is reciprocal
//! (two-way): each odd harmonic `k` draws
//! `2 α_s α_k w_k G (dV0 + α_s H)` from the previous cycle, with
//! `w_k = exp(−(kσ)²/2)` the clamp edge's spread ([`sigma_of_fwhm`]).
//! A constant drive surplus `i_res[k]` per odd harmonic and a constant
//! rail error `dV0_err` (`I_err = G dV0_err`) stand for what the
//! calibration leaves. A rail with `G = 0` is a pure integrator from
//! `dV0_err` of the constant current `i_mis`. The strobes read the
//! target, the mean and the base harmonic errors plus the response.
//!
//! **A departure** is a full-size dc step after the hold began, past
//! cycle 1,023. A seed passes ([`Share2::pass`]) when every rail holds by
//! `by` with no departure.

use crate::bank::{Cx, Design, ORDER};
use crate::bank_cosim::Drive;
use crate::bank_g3_replay::zero;
use crate::bank_relock::Law;
use crate::bank_relock_model::{Mode, modes};
use crate::bank_settle::{Schedule, Stepper, guarded_for};
use crate::bank_slow::{Acc, ROTATIONS, STROBES, Slow, State, StrobeTable};
use crate::bank_slow_block::{BLOCK, phase_seed};
use std::f64::consts::PI;
use std::ops::Range;

/// The rail node's DC capacitance, F (issue #774, frozen).
pub const C_DC: f64 = 57.03e-12;

/// The clamp edge's angle, rad (`3π/4`).
pub const THETA_C: f64 = 3.0 * PI / 4.0;

/// The odd harmonics of the drive, in drive order.
pub const ODD: [usize; 5] = [1, 3, 5, 7, 9];

/// The cycle past which a full-size step is a departure.
pub const DEPART_AFTER: usize = 1023;

/// `α_k = cos(3πk/4)`.
pub fn alpha(k: usize) -> f64 {
    (k as f64 * THETA_C).cos()
}

/// The edge spread `σ` (rad) of a Gaussian of full width `deg` degrees
/// at half maximum.
pub fn sigma_of_fwhm(deg: f64) -> f64 {
    deg * PI / 180.0 / 2.35482
}

/// One rail of the two-way plant (module notes).
#[derive(Debug, Clone, PartialEq)]
pub struct Rail2 {
    /// The fast DC conductance, S (`0`: a pure integrator).
    pub g: f64,
    /// The rail's static error, V (`g = 0`: its start).
    pub dv0: f64,
    /// The integrator's constant current, A (`g = 0` only).
    pub imis: f64,
    /// The drive surplus per odd harmonic ([`ODD`] order), A.
    pub ires: [f64; 5],
    /// The base harmonic errors `ΔV_k`, V (index `k`).
    pub base: [Cx; ORDER + 1],
}

/// What every rail of a replay shares (module notes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coupling {
    /// The node's DC capacitance, F.
    pub c_dc: f64,
    /// The shunt's scale `α_s`.
    pub a_s: f64,
    /// The edge spread `σ`, rad.
    pub sigma: f64,
    /// The shunt reciprocal (two-way); `false`: one-way.
    pub two_way: bool,
    /// A uniform residual `±noise` (V) on each rail's error, per seed.
    pub noise: f64,
}

/// One rail's outcome: its hold and whether it departed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold2 {
    /// The end cycle of the first held update.
    pub held: Option<usize>,
    /// A full-size dc step after the hold, past [`DEPART_AFTER`].
    pub departed: bool,
}

/// A uniform draw in `(−1, 1)` of `seed` and rail `ph` (splitmix64).
pub fn unif(seed: u64, ph: usize) -> f64 {
    let mut z =
        seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ ((ph as u64 + 77) << 40) ^ 0xd1b5_4a32_d192_ed03;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    ((z >> 11) as f64 + 0.5) / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// `H_odd = Σ_{k odd} α_k Re ΔV_k` of the base harmonic errors `base`.
pub fn h_odd_of(base: &[Cx; ORDER + 1]) -> f64 {
    ODD.iter().map(|k| alpha(*k) * base[*k].re).sum()
}

/// A rail's resting error [`Rail2::dv0`] from a measured `V_L`
/// residual `v_res` (V) on the base `base` at shunt scale `a_s`:
/// `v_res − α_s H_odd(base)`. The base harmonics are read at the strobes
/// and are not in the response `H` of [`closed2`], so the resting mean
/// is the residual less their share.
pub fn resting(v_res: f64, a_s: f64, base: &[Cx; ORDER + 1]) -> f64 {
    v_res - a_s * h_odd_of(base)
}

/// Precomputed invariant state shared across all seeds/rails of a two-way replay.
struct Closed2Ctx {
    deltas: (f64, Vec<Cx>),
    md: Vec<Mode>,
    table: StrobeTable,
    zero: Drive,
    guarded: Schedule,
    alphas: [f64; ORDER + 1],
    wk: Vec<f64>,
    cf: f64,
}

impl Closed2Ctx {
    fn new(d: &Design, (s, law): (&Slow, &Law), tau: f64, cp: &Coupling) -> Self {
        let md = modes(d, tau, &BLOCK);
        let alphas = std::array::from_fn(|k| if k == 0 { 0.0 } else { alpha(k) });
        let wk: Vec<f64> = md
            .iter()
            .map(|x| (-0.5 * (x.k as f64 * cp.sigma).powi(2)).exp())
            .collect();
        Self {
            deltas: law.steps(s, d, tau, &BLOCK),
            md,
            table: StrobeTable::new(d),
            zero: zero(d),
            guarded: guarded_for(d),
            alphas,
            wk,
            cf: cp.c_dc * d.pick.f,
        }
    }
}

fn closed2_with(
    s: &Slow,
    ctx: &Closed2Ctx,
    (r, cp): (&Rail2, &Coupling),
    (cycles, ph, seed): (usize, usize, u64),
) -> Hold2 {
    let sd = phase_seed(seed, ph);
    let mut st = State::new(&ctx.zero);
    let mut drive = ctx.zero.clone();
    let mut sched = Stepper::new(ctx.guarded);
    let mut acc = Acc {
        dc: 0,
        k: vec![[0, 0]; ctx.table.n_harm],
    };
    let mut di = vec![Cx::default(); ctx.md.len()];
    let err = r.dv0 + cp.noise * unif(seed, ph);
    let (mut dv0, mut xprev, mut departed) = (err, err, false);
    let decay = if r.g > 0.0 {
        (-r.g / ctx.cf).exp()
    } else {
        1.0
    };
    let shunt_gain: Vec<f64> = ctx
        .md
        .iter()
        .enumerate()
        .map(|(q, x)| {
            if cp.two_way && r.g > 0.0 {
                2.0 * cp.a_s * ctx.alphas[x.k] * ctx.wk[q] * r.g
            } else {
                0.0
            }
        })
        .collect();
    for n in 0..cycles {
        let mut dv = [Cx::default(); ORDER + 1];
        for (q, x) in ctx.md.iter().enumerate() {
            let shunt = shunt_gain[q] * xprev;
            let dj = drive.j[q] + Cx::new(r.ires[q] - shunt, 0.0);
            let before = (dj - di[q]) / x.y;
            di[q] = x.a * di[q] + x.b * dj;
            dv[x.k] = (before + (dj - di[q]) / x.y).scale(0.5);
        }
        let mut hc = 0.0;
        for k in 1..=ORDER {
            hc += ctx.alphas[k] * dv[k].re;
        }
        let before = dv0;
        if r.g > 0.0 {
            let veq = err + drive.dc / r.g - cp.a_s * hc;
            dv0 = veq + (dv0 - veq) * decay;
        } else {
            dv0 += (r.imis + drive.dc) / ctx.cf;
        }
        xprev = dv0 + cp.a_s * hc;
        let mean = 0.5 * (before + dv0);
        let r_base = (n % ROTATIONS) * STROBES;
        for j in 0..STROBES {
            let slot = r_base + j;
            let pol = &ctx.table.polar[slot];
            let mut h = 0.0;
            for k in 1..=ORDER {
                h += ((dv[k] + r.base[k]) * pol[k]).re;
            }
            let target = ctx.table.target[slot];
            let dec = s.decide_at(target, sd, n, j, target + mean + h);
            s.count_with(&ctx.table, &mut acc, n, j, dec);
        }
        if (n + 1) % s.m == 0 {
            let step = sched.at(n, &acc, &ctx.deltas);
            let full = (step.0 - ctx.deltas.0).abs() < 1e-30;
            if sched.held.is_some() && n > DEPART_AFTER && full {
                departed = true;
            }
            drive = s.update_by(&mut st, &acc, &step);
            acc.dc = 0;
            acc.k.fill([0, 0]);
        }
    }
    Hold2 {
        held: sched.held,
        departed,
    }
}

/// Rail `ph`'s two-way replay over `cycles` cycles at `seed`.
pub fn closed2(
    d: &Design,
    (s, law): (&Slow, &Law),
    tau: f64,
    (r, cp): (&Rail2, &Coupling),
    (cycles, ph, seed): (usize, usize, u64),
) -> Hold2 {
    let ctx = Closed2Ctx::new(d, (s, law), tau, cp);
    closed2_with(s, &ctx, (r, cp), (cycles, ph, seed))
}

/// Every rail's two-way replay (rail `ph` = index) at `seed`.
pub fn holds2(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    (rails, cp): (&[Rail2], &Coupling),
    (cycles, seed): (usize, u64),
) -> Vec<Hold2> {
    let ctx = Closed2Ctx::new(d, sl, tau, cp);
    rails
        .iter()
        .enumerate()
        .map(|(ph, x)| closed2_with(sl.0, &ctx, (x, cp), (cycles, ph, seed)))
        .collect()
}

/// Over a range of seeds, the two-way replay's shares.
#[derive(Debug, Clone, PartialEq)]
pub struct Share2 {
    /// Seeds run.
    pub seeds: usize,
    /// Seeds with every rail held by `by` and none departed.
    pub pass: usize,
    /// Seeds with every rail held by `by`.
    pub held: usize,
    /// Seeds with a departure.
    pub departed: usize,
    /// Per rail, the seeds with it held by `by`.
    pub each: Vec<usize>,
}

impl Share2 {
    /// [`Share2::pass`] as a share of the seeds.
    pub fn pass_share(&self) -> f64 {
        self.pass as f64 / self.seeds as f64
    }

    /// [`Share2::held`] as a share of the seeds.
    pub fn held_share(&self) -> f64 {
        self.held as f64 / self.seeds as f64
    }

    /// Rail `p`'s held share.
    pub fn each_share(&self, p: usize) -> f64 {
        self.each[p] as f64 / self.seeds as f64
    }

    fn add(&mut self, h: &[Hold2], by: usize) {
        let ok: Vec<bool> = h.iter().map(|x| x.held.is_some_and(|c| c <= by)).collect();
        let dep = h.iter().any(|x| x.departed);
        self.seeds += 1;
        self.held += usize::from(ok.iter().all(|x| *x));
        self.pass += usize::from(ok.iter().all(|x| *x) && !dep);
        self.departed += usize::from(dep);
        for (e, o) in self.each.iter_mut().zip(ok) {
            *e += usize::from(o);
        }
    }
}

/// [`holds2`] over `seeds` and `cycles` cycles, judged by cycle `by`, on
/// up to `threads` carried threads (the counts do not depend on them).
pub fn share2(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    (rails, cp): (&[Rail2], &Coupling),
    (seeds, by, cycles): (Range<u64>, usize, usize),
    threads: usize,
) -> Share2 {
    let ctx = Closed2Ctx::new(d, sl, tau, cp);
    let all: Vec<u64> = seeds.collect();
    let n = threads.clamp(1, all.len().max(1));
    let chunk = all.len().div_ceil(n).max(1);
    let parts: Vec<Vec<Vec<Hold2>>> = std::thread::scope(|s| {
        let hs: Vec<_> = all
            .chunks(chunk)
            .map(|c| {
                let ctx = &ctx;
                let slow = sl.0;
                s.spawn(recant_meter::carry(move || {
                    c.iter()
                        .map(|x| {
                            rails
                                .iter()
                                .enumerate()
                                .map(|(ph, r)| closed2_with(slow, ctx, (r, cp), (cycles, ph, *x)))
                                .collect()
                        })
                        .collect::<Vec<_>>()
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a replay"))
            .collect()
    });
    let mut out = Share2 {
        seeds: 0,
        pass: 0,
        held: 0,
        departed: 0,
        each: vec![0; rails.len()],
    };
    for h in parts.iter().flatten() {
        out.add(h, by);
    }
    out
}

/// Rail `p`'s odd-harmonic surplus for a DC calibration step `di` (A)
/// whose harmonic share `2 α_k di` is in the drive (`coupled`) or not:
/// what a shunt of scale `a_s` and spread `sigma` leaves on each odd
/// harmonic ([`ODD`] order), A.
pub fn surplus(di: f64, (a_s, sigma): (f64, f64), coupled: bool) -> [f64; 5] {
    ODD.map(|k| {
        let w = (-0.5 * (k as f64 * sigma).powi(2)).exp();
        match coupled {
            true => 2.0 * alpha(k) * (1.0 - a_s * w) * di,
            false => -2.0 * a_s * alpha(k) * w * di,
        }
    })
}

/// Step 1.5's forecast on `new_seg0` (issue #774, Gate 3b): the holds
/// of seed 0 and the shares over 1,000 seeds of four plants.
#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    /// Seed 0's rails held by 1,023 (`1.0× G_fast`, `α_s = 1`).
    pub seed0: usize,
    /// `1.0× G_fast`, `α_s = 1.0`.
    pub nominal: Share2,
    /// `1.0× G_fast` at `α_s = 0.5` and `1.5`.
    pub a_s: [Share2; 2],
    /// `1.5× G_fast`, `α_s = 1.0`.
    pub g_high: Share2,
}

/// Step 1.5's nominal and sensitivity shares.
pub const FORECAST_SHARE: (f64, f64) = (0.98, 0.95);

/// Step 1.5's failures (none: GO): seed 0 holds 8/8 by 1,023; at
/// least 98 % of seeds hold 8/8 by 1,023 with no departure; at least
/// 95 % hold 8/8 at `α_s = 0.5`, `1.5` and at `1.5× G_fast`.
pub fn forecast_go(f: &Forecast) -> Vec<String> {
    let mut out = Vec::new();
    if f.seed0 != 8 {
        out.push(format!("seed 0 holds {}/8 by 1,023", f.seed0));
    }
    let pct = |x: f64| 100.0 * x;
    if f.nominal.pass_share() < FORECAST_SHARE.0 {
        let p = pct(f.nominal.pass_share());
        out.push(format!("{p:.1} % hold 8/8 with no departure (< 98 %)"));
    }
    let side = [("α_s 0.5", &f.a_s[0]), ("α_s 1.5", &f.a_s[1])];
    for (what, s) in side.into_iter().chain([("1.5× G_fast", &f.g_high)]) {
        if s.held_share() < FORECAST_SHARE.1 {
            let p = pct(s.held_share());
            out.push(format!("{what}: {p:.1} % hold 8/8 (< 95 %)"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_is_cos_three_pi_k_over_four() {
        let r = std::f64::consts::FRAC_1_SQRT_2;
        let want = [-r, r, r, -r, -r];
        for (k, w) in ODD.iter().zip(want) {
            assert!((alpha(*k) - w).abs() < 1e-14, "k {k}");
        }
        assert_eq!(sigma_of_fwhm(10.0), 0.074_117_310_537_294_96);
    }

    #[test]
    fn the_uniform_draw_is_in_its_range_and_fixed() {
        let x: Vec<f64> = (0..64).map(|s| unif(s, s as usize % 8)).collect();
        assert!(x.iter().all(|v| v.abs() < 1.0));
        assert_eq!(unif(3, 5), unif(3, 5));
        assert_ne!(unif(3, 5), unif(3, 6));
    }

    #[test]
    fn a_coupled_calibration_leaves_no_surplus_on_an_ideal_shunt() {
        assert_eq!(surplus(-1e-7, (1.0, 0.0), true), [0.0; 5]);
        let dc_only = surplus(-1e-7, (1.0, 0.0), false);
        for (k, x) in ODD.iter().zip(dc_only) {
            assert!((x - 2.0 * alpha(*k) * 1e-7).abs() < 1e-22, "k {k}");
        }
    }
}
