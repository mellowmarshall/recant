//! The slow loop's decisions replayed on recorded strobes (issue #774,
//! Gate 3 Step 0/1): each rail's comparators ([`Slow::decide`]), counters
//! ([`Slow::count`]), guarded hold ([`Stepper`], the pick's
//! [`guarded_for`]) and integral drive ([`Slow::update_by`]) exactly as
//! [`crate::bank_slow_block::run`] makes them, on the node voltages at the
//! strobes of a run, with no ngspice.
//!
//! **Open loop.** The strobes are fixed: a replay at the run's own seed
//! makes the run's decisions, so its holds are the run's (the back-test).
//! At another seed it changes only the comparators' noise and keeps the
//! plant where the run had it, so its holds are a forecast, not a run.
//! [`tile`] repeats a short record (a segment of 16 cycles, a multiple of
//! the 4 strobe rotations and of the chop period) to forecast a plant
//! that stays as it was.
//!
//! **Closed loop** ([`closed`]). A [`Base`] is a plant trajectory (its
//! strobes) and the drives in force on it. The replay adds to the base
//! strobes the plant's linear response to the replay's own drive minus
//! the base's: each harmonic through its mode
//! ([`crate::bank_relock_model::modes`] of [`BLOCK`]) and the rail mean
//! through the node capacitance `C0 + C_REF` and a DC conductance
//! `G_dc`, the model of [`crate::bank_relock_model`] with the rail mean
//! added (issue #774). A rail with `G_dc = 0` is a pure capacitor: the
//! mean integrates the drive's DC, as in
//! [`crate::bank_relock_model::run`]. The back-test is statistical: a
//! static plant `dV0` off its target ([`offset`] under [`Base::fixed`])
//! closes the loop over 200 seeds; a recorded base is not one (on its
//! own seed it replays the run whatever `G_dc`). Gate 3's `G_dc` per
//! rail, [`G_DC_G3`], is fixed before Step 1; Step 1.5 also forecasts at
//! the pessimistic [`G_DC_G3_HIGH`] (1.5×, Gate 2's conductance scatter).

use crate::bank::{C_REF, Cx, Design, ORDER};
use crate::bank_cosim::Drive;
use crate::bank_relock::Law;
use crate::bank_relock_model::{Mode, modes};
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, ROTATIONS, STROBES, Slow, State, StrobeTable};
use crate::bank_slow_block::{BLOCK, phase_seed};
use crate::clocks::TICKS;
use std::ops::Range;

/// Gate 3's DC conductance per rail, S (issue #774; fixed before Step 1,
/// not fitted to a coupled run): 0.880 mS on the even rails, 0.953 mS on
/// the odd ones.
pub const G_DC_G3: [f64; TICKS] = [
    0.880e-3, 0.953e-3, 0.880e-3, 0.953e-3, 0.880e-3, 0.953e-3, 0.880e-3, 0.953e-3,
];

/// Step 1.5's pessimistic DC conductance per rail, S: 1.5 × [`G_DC_G3`]
/// to the µS as the rule states it (1.320 / 1.430 mS), covering Gate 2's
/// `R² = 0.879` conductance scatter up to 1.57 mS (issue #774, Step 1.5).
pub const G_DC_G3_HIGH: [f64; TICKS] = [
    1.320e-3, 1.430e-3, 1.320e-3, 1.430e-3, 1.320e-3, 1.430e-3, 1.320e-3, 1.430e-3,
];

/// One rail's strobed node per cycle, V.
pub type Strobes = Vec<[f64; STROBES]>;

/// One rail's replay.
#[derive(Debug, Clone, PartialEq)]
pub struct Replay {
    /// The end cycle of the first held update.
    pub held: Option<usize>,
    /// The counters of each update.
    pub accs: Vec<Acc>,
}

/// The counters of rail `ph` over its strobes `v` at `seed`: one
/// [`Acc`] per update of `s` (module notes).
pub fn counters(d: &Design, s: &Slow, v: &[[f64; STROBES]], (ph, seed): (usize, u64)) -> Vec<Acc> {
    let sd = phase_seed(seed, ph);
    let mut acc = Acc::default();
    let mut out = Vec::new();
    for (c, y) in v.iter().enumerate() {
        for (j, x) in y.iter().enumerate() {
            let dec = s.decide(d, sd, c, j, *x);
            s.count(d, &mut acc, c, j, dec);
        }
        if (c + 1) % s.m == 0 {
            out.push(std::mem::take(&mut acc));
        }
    }
    out
}

/// The hold of one rail from its counters `accs` under `law`, from the
/// start drive `start`: **open loop** (module notes), the counters fixed
/// whatever the drives they make.
pub fn hold(d: &Design, sl: (&Slow, &Law), tau: f64, accs: &[Acc], start: &Drive) -> Option<usize> {
    schedule(d, sl, tau, accs, start).0
}

/// The hold and the drive in force over each update interval (the
/// first: `start`) from the counters `accs` under `law`.
pub fn schedule(
    d: &Design,
    (s, law): (&Slow, &Law),
    tau: f64,
    accs: &[Acc],
    start: &Drive,
) -> (Option<usize>, Vec<Drive>) {
    let deltas = law.steps(s, d, tau, &BLOCK);
    let mut st = State::new(start);
    let mut sched = Stepper::new(guarded_for(d));
    let mut drives = vec![start.clone()];
    for (u, acc) in accs.iter().enumerate() {
        let c = (u + 1) * s.m - 1;
        let step = sched.at(c, acc, &deltas);
        drives.push(s.update_by(&mut st, acc, &step));
    }
    (sched.held, drives)
}

/// The zero drive: every replay's start (a replay reads drive changes).
pub fn zero(d: &Design) -> Drive {
    Drive {
        j: vec![Cx::default(); d.bank.harmonics().count()],
        dc: 0.0,
    }
}

/// Rail `ph`'s replay over its strobes `v` at `seed`.
pub fn replay(
    d: &Design,
    (s, law): (&Slow, &Law),
    tau: f64,
    v: &[[f64; STROBES]],
    (ph, seed): (usize, u64),
) -> Replay {
    let accs = counters(d, s, v, (ph, seed));
    Replay {
        held: hold(d, (s, law), tau, &accs, &zero(d)),
        accs,
    }
}

/// Every rail's hold (rail `ph` = index) at `seed`.
pub fn holds(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    rails: &[Strobes],
    seed: u64,
) -> Vec<Option<usize>> {
    let r = rails.iter().enumerate();
    r.map(|(ph, v)| replay(d, sl, tau, v, (ph, seed)).held)
        .collect()
}

/// Over `seeds`: the share of seeds with every rail held by cycle `by`,
/// and per rail its share (open loop).
pub fn monte_carlo(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    rails: &[Strobes],
    seeds: (Range<u64>, usize),
) -> (f64, Vec<f64>) {
    share(seeds, rails.len(), |s| holds(d, sl, tau, rails, s))
}

/// Over `seeds`, of the holds `f(seed)` of `n` rails: the share of seeds
/// with every rail held by cycle `by`, and per rail its share.
pub fn share(
    (seeds, by): (Range<u64>, usize),
    n: usize,
    f: impl Fn(u64) -> Vec<Option<usize>>,
) -> (f64, Vec<f64>) {
    let k = (seeds.end - seeds.start) as f64;
    let mut all = 0usize;
    let mut each = vec![0usize; n];
    for seed in seeds {
        let ok: Vec<bool> = f(seed).iter().map(|x| x.is_some_and(|c| c <= by)).collect();
        all += usize::from(ok.iter().all(|x| *x));
        for (e, o) in each.iter_mut().zip(ok) {
            *e += usize::from(o);
        }
    }
    (all as f64 / k, each.iter().map(|e| *e as f64 / k).collect())
}

/// A plant trajectory for [`closed`]: its strobes and the drive in force
/// over each update interval (the last one stays).
#[derive(Debug, Clone)]
pub struct Base {
    /// The strobed node per cycle, V.
    pub strobes: Strobes,
    /// The drives, from [`zero`].
    pub drives: Vec<Drive>,
}

impl Base {
    /// A plant `v` under a drive that never moves.
    pub fn fixed(d: &Design, v: Strobes) -> Base {
        Base {
            strobes: v,
            drives: vec![zero(d)],
        }
    }
}

/// The rail plant of [`closed`] (module notes).
#[derive(Debug, Clone)]
pub struct RailPlant {
    modes: Vec<Mode>,
    /// The DC conductance, S.
    pub g: f64,
    /// The node capacitance times the cycle rate, `(C0 + C_REF) f`, S.
    cf: f64,
    /// Precomputed `exp(-g / cf)` when `g >= G_MIN`.
    decay: f64,
}

/// Below this `G_dc` (S) a rail is a pure capacitor (module notes).
pub const G_MIN: f64 = 1e-12;

impl RailPlant {
    /// The plant at stage time `tau` with DC conductance `g` (S).
    pub fn new(d: &Design, tau: f64, g: f64) -> RailPlant {
        let cf = (d.c0() + C_REF) * d.pick.f;
        let decay = if g < G_MIN { 1.0 } else { (-g / cf).exp() };
        RailPlant {
            modes: modes(d, tau, &BLOCK),
            g,
            cf,
            decay,
        }
    }

    /// The rail mean's error one cycle on from `dv0` (V) under a DC
    /// drive change `ddc` (A): toward `ddc / G_dc` with the node's time
    /// constant, or with `G_dc` under [`G_MIN`] charged as a capacitor.
    #[inline]
    pub fn step(&self, dv0: f64, ddc: f64) -> f64 {
        if self.g < G_MIN {
            return dv0 + ddc / self.cf;
        }
        let veq = ddc / self.g;
        veq + (dv0 - veq) * self.decay
    }
}

/// Precomputed invariant state shared across all seeds/rails of a closed-loop replay.
struct ClosedCtx {
    deltas: (f64, Vec<Cx>),
    table: StrobeTable,
    zero: Drive,
    guarded: crate::bank_settle::Schedule,
}

impl ClosedCtx {
    fn new(d: &Design, (s, law): (&Slow, &Law), tau: f64) -> Self {
        Self {
            deltas: law.steps(s, d, tau, &BLOCK),
            table: StrobeTable::new(d),
            zero: zero(d),
            guarded: guarded_for(d),
        }
    }
}

fn closed_with(
    s: &Slow,
    ctx: &ClosedCtx,
    (base, p): (&Base, &RailPlant),
    (ph, seed): (usize, u64),
    keep_accs: bool,
) -> Replay {
    let (sd, last) = (phase_seed(seed, ph), base.drives.len() - 1);
    let mut st = State::new(&ctx.zero);
    let mut drive = ctx.zero.clone();
    let mut sched = Stepper::new(ctx.guarded);
    let mut acc = Acc {
        dc: 0,
        k: vec![[0, 0]; ctx.table.n_harm],
    };
    let mut accs = Vec::new();
    let mut di = vec![Cx::default(); p.modes.len()];
    let mut dv0 = 0.0;
    for (n, y) in base.strobes.iter().enumerate() {
        let b = &base.drives[(n / s.m).min(last)];
        let mut dv = [Cx::default(); ORDER + 1];
        for (q, x) in p.modes.iter().enumerate() {
            let dj = drive.j[q] - b.j[q];
            let before = (dj - di[q]) / x.y;
            di[q] = x.a * di[q] + x.b * dj;
            dv[x.k] = (before + (dj - di[q]) / x.y).scale(0.5);
        }
        let before = dv0;
        dv0 = p.step(dv0, drive.dc - b.dc);
        let mean = 0.5 * (before + dv0);
        let r_base = (n % ROTATIONS) * STROBES;
        for (j, v) in y.iter().enumerate() {
            let slot = r_base + j;
            let pol = &ctx.table.polar[slot];
            let mut h = 0.0;
            for k in 1..=ORDER {
                h += (dv[k] * pol[k]).re;
            }
            let dec = s.decide_at(ctx.table.target[slot], sd, n, j, v + mean + h);
            s.count_with(&ctx.table, &mut acc, n, j, dec);
        }
        if (n + 1) % s.m == 0 {
            let step = sched.at(n, &acc, &ctx.deltas);
            drive = s.update_by(&mut st, &acc, &step);
            if keep_accs {
                accs.push(std::mem::replace(
                    &mut acc,
                    Acc {
                        dc: 0,
                        k: vec![[0, 0]; ctx.table.n_harm],
                    },
                ));
            } else {
                acc.dc = 0;
                acc.k.fill([0, 0]);
            }
        }
    }
    Replay {
        held: sched.held,
        accs,
    }
}

/// Rail `ph`'s closed-loop replay on `base` with the plant `p` at `seed`
/// (module notes).
pub fn closed(
    d: &Design,
    (s, law): (&Slow, &Law),
    tau: f64,
    (base, p): (&Base, &RailPlant),
    (ph, seed): (usize, u64),
) -> Replay {
    let ctx = ClosedCtx::new(d, (s, law), tau);
    closed_with(s, &ctx, (base, p), (ph, seed), true)
}

/// Every rail's closed-loop hold (rail `ph` = index) at `seed`.
pub fn closed_holds(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    (bases, plants): (&[Base], &[RailPlant]),
    seed: u64,
) -> Vec<Option<usize>> {
    let ctx = ClosedCtx::new(d, sl, tau);
    bases
        .iter()
        .zip(plants)
        .enumerate()
        .map(|(ph, (b, p))| closed_with(sl.0, &ctx, (b, p), (ph, seed), false).held)
        .collect()
}

/// Every rail's closed-loop hold at `seed` of a static plant `dv0[p]`
/// (V) off target with conductance `g[p]` (S), over `cycles` cycles.
pub fn static_holds(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    (dv0, g): (&[f64], &[f64]),
    (cycles, seed): (usize, u64),
) -> Vec<Option<usize>> {
    let bases = statics(d, dv0, cycles);
    closed_holds(d, sl, tau, (&bases, &plants(d, tau, g)), seed)
}

/// Over `seeds`, [`static_holds`] over `by + 1` cycles: the share of
/// seeds with every rail held by cycle `by`, and per rail its share.
pub fn static_share(
    d: &Design,
    sl: (&Slow, &Law),
    tau: f64,
    (dv0, g): (&[f64], &[f64]),
    (seeds, by): (Range<u64>, usize),
) -> (f64, Vec<f64>) {
    let bases = statics(d, dv0, by + 1);
    let p = plants(d, tau, g);
    let ctx = ClosedCtx::new(d, sl, tau);
    let all_seeds: Vec<u64> = seeds.collect();
    let max_workers = std::thread::available_parallelism().map_or(2, |n| (n.get() / 4).clamp(1, 4));
    let n_threads = max_workers.min(all_seeds.len().max(1));
    let chunk = all_seeds.len().div_ceil(n_threads).max(1);
    let parts: Vec<Vec<Vec<Option<usize>>>> = std::thread::scope(|sc| {
        let hs: Vec<_> = all_seeds
            .chunks(chunk)
            .map(|c| {
                let bases = &bases;
                let p = &p;
                let ctx = &ctx;
                let slow = sl.0;
                sc.spawn(recant_meter::carry(move || {
                    c.iter()
                        .map(|&sd| {
                            bases
                                .iter()
                                .zip(p)
                                .enumerate()
                                .map(|(ph, (b, pl))| {
                                    closed_with(slow, ctx, (b, pl), (ph, sd), false).held
                                })
                                .collect()
                        })
                        .collect()
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("static_share worker"))
            .collect()
    });
    let k = all_seeds.len() as f64;
    let mut all = 0usize;
    let mut each = vec![0usize; dv0.len()];
    for holds in parts.iter().flatten() {
        let mut every = true;
        for (e, h) in each.iter_mut().zip(holds) {
            let ok = h.is_some_and(|c| c <= by);
            *e += usize::from(ok);
            every &= ok;
        }
        all += usize::from(every);
    }
    (all as f64 / k, each.iter().map(|e| *e as f64 / k).collect())
}

fn statics(d: &Design, dv0: &[f64], cycles: usize) -> Vec<Base> {
    let b = |v: &f64| Base::fixed(d, offset(d, *v, cycles));
    dv0.iter().map(b).collect()
}

/// Each rail's [`RailPlant`] at the conductances `g` (S).
pub fn plants(d: &Design, tau: f64, g: &[f64]) -> Vec<RailPlant> {
    g.iter().map(|g| RailPlant::new(d, tau, *g)).collect()
}

/// `v` repeated to `cycles` cycles (module notes); `v` must hold a
/// multiple of 8 cycles.
pub fn tile(v: &[[f64; STROBES]], cycles: usize) -> Strobes {
    assert!(
        !v.is_empty() && v.len().is_multiple_of(8),
        "{} cycles",
        v.len()
    );
    (0..cycles).map(|c| v[c % v.len()]).collect()
}

/// A plant on its target with a static offset `dv0` (V) at every strobe.
pub fn offset(d: &Design, dv0: f64, cycles: usize) -> Strobes {
    (0..cycles)
        .map(|n| std::array::from_fn(|j| d.target_at(crate::bank_slow::strobe(n, j)) + dv0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step1_5_high_g_dc_is_one_and_a_half_times_gate3s() {
        for (h, g) in G_DC_G3_HIGH.iter().zip(G_DC_G3) {
            // the rule's 1.430 mS is 1.5 × 0.953 = 1.4295 mS to the µS
            assert!(
                (h - 1.5 * g).abs() <= 0.5e-6 + 1e-15,
                "{h:e} vs 1.5 × {g:e}"
            );
            assert_eq!((h * 1e6).round(), (1.5 * g * 1e6 + 1e-9).round());
        }
    }

    #[test]
    fn a_rail_without_dc_conductance_is_a_capacitor() {
        let p = |g: f64| {
            let cf = 1e-12 * 10e6;
            RailPlant {
                modes: Vec::new(),
                g,
                cf,
                decay: if g < G_MIN { 1.0 } else { (-g / cf).exp() },
            }
        };
        // a step of 1 nA on 1 pF at 10 MHz: 0.1 mV a cycle, finite
        let v = p(0.0).step(-0.66e-3, 1e-9);
        assert!(v.is_finite() && (v - (-0.56e-3)).abs() < 1e-15, "{v:e}");
        assert_eq!(p(0.0).step(-0.66e-3, 0.0), -0.66e-3, "holds");
        // the exponential law tends to it as G_dc falls
        let near = p(1e-9).step(-0.66e-3, 1e-9);
        assert!((near - v).abs() < 1e-3 * 0.1e-3, "{near:e} vs {v:e}");
    }
}
