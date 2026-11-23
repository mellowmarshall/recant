//! The harmonic bank of one phase driving a transistor-level 2LAL load in
//! ngspice (issue #295, the transistor-load item; #23 criterion 3).
//!
//! **The rail.** The bank ([`crate::bank::Design`], sized and trimmed for
//! #18's R–C rail of [`C_REF`]) sits on [`PHASE`]'s rail node `bk3` (the
//! decks: [`crate::bank_cosim_deck`]; with every phase banked:
//! [`crate::bank_phases`]). The
//! #294 prefix bit-slice ([`crate::lal2_prefix`], SRAM devices, #17 median
//! wires) is the real block: every device on its `φ3` rail draws its
//! current from `bk3` through the 0 V meter `Vph3`, so the block's
//! data-dependent, nonlinear and leakage current flows from the bank. The
//! other seven phases, the helper clamps and the slice's inputs stay ideal
//! sources on the bank's target wave. `φ3` is the slice's busiest rail: the
//! forward gates of `G2`, `P2` and `p″`, the reverse gates of `g` and `p`,
//! the stage loads on `G1` and `P1` and the enables of `s`.
//!
//! **The split.** The block's equivalent capacitance at the fundamental
//! (its current there over the target, measured with the ideal target wave)
//! sets the number of replicas `R` that carry [`REAL_SHARE`] of the rail's
//! stages: the block itself plus `R − 1` copies by a current mirror
//! (`Fblk`: each copy carries the same data, the worst case for data
//! dependence). The rest of the rail is #18's R–C model, `C_REF − R·C_blk`
//! behind the stage time constant. So the bank sees #18's load in total,
//! half of it real cells.
//!
//! **The sustainer** is its steady-state drive: per odd harmonic a sine
//! current source with a phasor [`Drive`], and a DC current (the
//! sustainer holds the rail's mean: the real block takes a net charge per
//! cycle). [`Drive::locked`] is #18's controller after it settled: the
//! currents that hold the node on the target with the measured load.
//! [`Drive::model`] is #18's feed-forward from the R–C trim alone.
//!
//! **The start.** Every bank state is a capacitor voltage (each motional
//! inductor is a gyrator, `L = C_x/g²`), so `.ic` sets the
//! steady state at the operating point and the chain's own `.nodeset` sets
//! the block, as in the chain decks. The trapezoid detunes a resonator by
//! about `(ωh)²/12`: [`STEPS`] per cycle keeps the 9th harmonic within a
//! few hundredths of its bandwidth.

use crate::bank::{C_REF, Cx, Design, Load};
use crate::clocks::{Shape, Timing};
use crate::energy::{self, Table};
use crate::harmonic::Bank;
use crate::lal2_prefix::{self as px, Combo};
use crate::s2lal_tran::col;
use std::f64::consts::PI;

/// The bank's phase.
pub const PHASE: usize = 3;

/// The share of the rail's stages that are real cells.
pub const REAL_SHARE: f64 = 0.5;

/// Largest co-simulation steps per cycle.
pub const STEPS: usize = 8192;

/// A data pattern of the slice's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// `0 + 0` in every bit: every input 0.
    Zeros,
    /// All-ones plus all-ones: `a = b = 1`, the lower bits generate.
    Ones,
    /// The two in turn.
    Alternating,
    /// Random operands (adder-reachable neighbour tuples).
    Random,
    /// [`Pattern::Random`] from another seed of its generator (issue
    /// #510: data the target search never saw).
    Seeded(u64),
}

impl Pattern {
    /// Every pattern.
    pub const ALL: [Pattern; 4] = [
        Pattern::Zeros,
        Pattern::Ones,
        Pattern::Alternating,
        Pattern::Random,
    ];

    /// Label.
    pub fn name(self) -> &'static str {
        match self {
            Pattern::Zeros => "all-0",
            Pattern::Ones => "all-1",
            Pattern::Alternating => "alternating",
            Pattern::Random => "random",
            Pattern::Seeded(_) => "random, seeded",
        }
    }

    /// The pattern's `n` waves.
    pub fn combos(self, n: usize) -> Vec<Combo> {
        const ZERO: Combo = [false; 7];
        const ONE: Combo = [true, true, true, false, true, false, true];
        let tuples = px::reachable();
        let mut x: u64 = match self {
            Pattern::Seeded(seed) => seed,
            _ => 0x2545_f491_4f6c_dd1d,
        };
        (0..n)
            .map(|i| match self {
                Pattern::Zeros => ZERO,
                Pattern::Ones => ONE,
                Pattern::Alternating if i % 2 == 0 => ZERO,
                Pattern::Alternating => ONE,
                Pattern::Random | Pattern::Seeded(_) => {
                    x = x
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    let r = x >> 33;
                    let t = tuples[(r >> 2) as usize % tuples.len()];
                    [r & 1 == 1, r & 2 == 2, t[0], t[1], t[2], t[3], t[4]]
                }
            })
            .collect()
    }

    /// The slice's waves: `n` pattern waves after wave −1 (the first
    /// repeated) and a trailing one.
    pub fn waves(self, n: usize) -> Vec<Combo> {
        let c = self.combos(n + 1);
        let mut w = vec![c[0]];
        w.extend(c);
        w
    }
}

/// The 8-phase timing of a #290 pick with the bank's target wave (plain
/// series to the bank's order): every check follows the bank's own edges.
pub fn timing(p: &px::Pick) -> Timing {
    Timing::new(p.vdd, p.ramp).with_shape(Shape::Harmonic(Bank::ideal(crate::bank::ORDER)))
}

/// Phase `ph`'s bank cycle phase at time `x` (0 at its plateau centre).
pub fn theta(t: &Timing, ph: usize, x: f64) -> f64 {
    2.0 * PI * (x - t.peak(ph)) / t.cycle()
}

/// The samples of `cols` over `[a, b]`, the ends interpolated.
pub fn span(time: &[f64], cols: &[&[f64]], a: f64, b: f64) -> Vec<(f64, Vec<f64>)> {
    let at = |x: f64| cols.iter().map(|c| energy::interp(time, c, x)).collect();
    let mut v = vec![(a, at(a))];
    let (lo, hi) = (
        time.partition_point(|&x| x <= a),
        time.partition_point(|&x| x < b),
    );
    v.extend((lo..hi).map(|k| (time[k], cols.iter().map(|c| c[k]).collect())));
    v.push((b, at(b)));
    v
}

/// The trapezoid sum of `f(t, values)` over the samples.
fn sum(pts: &[(f64, Vec<f64>)], f: &dyn Fn(f64, &[f64]) -> f64) -> f64 {
    pts.windows(2)
        .map(|w| 0.5 * (w[1].0 - w[0].0) * (f(w[0].0, &w[0].1) + f(w[1].0, &w[1].1)))
        .sum()
}

/// Harmonics `0 ..= order` of column 0 over the samples (a cycle) in
/// phase `ph`'s reference: the mean, then `(2/T) ∫ y e^{−jkθ}`.
pub fn harmonics(pts: &[(f64, Vec<f64>)], t: &Timing, ph: usize, order: usize) -> Vec<Cx> {
    let period = t.cycle();
    (0..=order)
        .map(|k| {
            let s = if k == 0 { 1.0 } else { 2.0 } / period;
            let re = sum(pts, &|x, y| y[0] * (k as f64 * theta(t, ph, x)).cos());
            let im = sum(pts, &|x, y| -y[0] * (k as f64 * theta(t, ph, x)).sin());
            Cx::new(re * s, im * s)
        })
        .collect()
}

/// One cycle of the block on the target wave.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockCycle {
    /// The current it draws from the `φ3` rail, harmonics `0 ..= ORDER`.
    pub i: Vec<Cx>,
    /// Energy from the rail while it took energy, J.
    pub delivered: f64,
    /// Energy back to the rail, J.
    pub recovered: f64,
}

/// The block's cycles `1 …` on phase `ph`'s rail from its run on the
/// ideal target wave.
pub fn block_cycles(
    tab: &Table,
    t: &Timing,
    ph: usize,
    cycles: usize,
) -> Result<Vec<BlockCycle>, String> {
    let time = col(tab, "time")?;
    let v = col(tab, &format!("v(ph{ph})"))?;
    let i: Vec<f64> = col(tab, &format!("i(vph{ph})"))?
        .iter()
        .map(|x| -x)
        .collect();
    (1..cycles)
        .map(|c| {
            let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
            let f = energy::integrate(time, v, &i, 1.0, a, b);
            Ok(BlockCycle {
                i: harmonics(&span(time, &[&i], a, b), t, ph, crate::bank::ORDER),
                delivered: f.delivered,
                recovered: f.returned,
            })
        })
        .collect()
}

/// The mean of each harmonic over cycles.
pub fn mean_current(c: &[BlockCycle]) -> Vec<Cx> {
    let n = c.len() as f64;
    (0..c[0].i.len())
        .map(|k| {
            c.iter()
                .fold(Cx::default(), |a, x| a + x.i[k])
                .scale(1.0 / n)
        })
        .collect()
}

/// The rail split: the replicas of the block and the R–C rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// The block's equivalent capacitance at the fundamental, F.
    pub c_block: f64,
    /// Copies of the block on the rail (the block included).
    pub replicas: usize,
    /// The rest of the rail.
    pub rest: Load,
}

impl Split {
    /// The split of `d`'s rail for a block drawing `i1` at the fundamental
    /// on the target, the rest with stage time constant `tau`: the block's
    /// copies carry [`REAL_SHARE`] of the rail.
    pub fn new(d: &Design, i1: Cx, tau: f64) -> Split {
        let c_block = (i1 / d.target(1)).im / d.w(1);
        let replicas = (REAL_SHARE * C_REF / c_block).round().max(1.0) as usize;
        Split::sharing(d, i1, tau, replicas)
    }

    /// The split of another rail of the same `replicas` copies of the
    /// block (each copy is the whole block, on every phase).
    pub fn sharing(d: &Design, i1: Cx, tau: f64, replicas: usize) -> Split {
        let c_block = (i1 / d.target(1)).im / d.w(1);
        let rest = Load {
            c: C_REF - replicas as f64 * c_block,
            tau,
        };
        Split {
            c_block,
            replicas,
            rest,
        }
    }
}

/// The sustainer's steady-state drive: a phasor per odd harmonic (bank
/// order) and a DC current, A.
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// Per harmonic.
    pub j: Vec<Cx>,
    /// DC.
    pub dc: f64,
}

impl Drive {
    /// #18's controller settled with the measured block current `mean`
    /// (harmonics `0 ..= ORDER` of one block on the target): the node on
    /// the target, the bank, the rest and the replicas fed.
    pub fn locked(d: &Design, s: &Split, mean: &[Cx]) -> Drive {
        let none = Load { c: 0.0, tau: 0.0 };
        let r = s.replicas as f64;
        Drive {
            j: d.bank
                .harmonics()
                .map(|k| d.node_y(d.w(k), (s.rest, none)) * d.target(k) + mean[k].scale(r))
                .collect(),
            dc: mean[0].re * r,
        }
    }

    /// #18's feed-forward from the R–C trim, with the DC term of `with`.
    pub fn model(d: &Design, with: &Drive) -> Drive {
        Drive {
            j: d.bank
                .harmonics()
                .map(|k| d.node_y(d.w(k), d.trim) * d.target(k))
                .collect(),
            dc: with.dc,
        }
    }

    /// The injected current at bank phase `th`.
    pub fn at(&self, d: &Design, th: f64) -> f64 {
        let ac: f64 = d
            .bank
            .harmonics()
            .zip(&self.j)
            .map(|(k, j)| (Cx::polar(1.0, k as f64 * th) * *j).re)
            .sum();
        ac + self.dc
    }
}

/// One co-simulated cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct CoCycle {
    /// The node's harmonics `0 ..= ORDER`.
    pub v: Vec<Cx>,
    /// The largest distance from the bank's target wave, fraction of Vdd.
    pub wave: f64,
    /// The same for the node's harmonics `0 ..= ORDER` alone (the bank's
    /// band; the rest is the ripple of the load's higher harmonics).
    pub band: f64,
    /// Motional loss, J.
    pub res: f64,
    /// Energy into the rail load (replicas and rest) while it took energy.
    pub delivered: f64,
    /// Energy back from the rail load.
    pub recovered: f64,
    /// The replicated block's part of `delivered` and `recovered` (the
    /// rest is the R–C part's), J.
    pub block: (f64, f64),
    /// Net energy from the sustainer.
    pub sustained: f64,
    /// The bank's stored energy (and the rest's) at the cycle's start and
    /// end, J.
    pub stored: (f64, f64),
}

impl CoCycle {
    /// Supplied minus lost minus stored: the balance residual, J.
    pub fn residual(&self) -> f64 {
        self.sustained
            - self.res
            - (self.delivered - self.recovered)
            - (self.stored.1 - self.stored.0)
    }
}

/// Phase `ph`'s co-simulated cycles `1 … cycles − 1` from the waveform
/// `tab` (its bank's columns, [`crate::bank_cosim_deck::vectors`], and
/// `i(vbal<ph>)` if the deck has a switched ballast).
pub fn cosim_cycles(
    tab: &Table,
    t: &Timing,
    d: &Design,
    (ph, s): (usize, &Split),
    cycles: usize,
) -> Result<Vec<CoCycle>, String> {
    let names = crate::bank_cosim_deck::vectors(d, ph, s);
    let mut cols: Vec<Vec<f64>> = names
        .iter()
        .map(|n| col(tab, n).map(<[f64]>::to_vec))
        .collect::<Result<_, _>>()?;
    // the block's draw is minus its meter's current
    let nb = cols.len() - 2;
    cols[nb].iter_mut().for_each(|x| *x = -*x);
    // a switched ballast's draw, when the deck meters one (issue #724,
    // [`crate::bank_ballast_deck`]): more of the rail's load
    let bal = tab.get(&format!("i(vbal{ph})")).map(|x| {
        cols.push(x.clone());
        nb + 2
    });
    let cols: Vec<&[f64]> = cols.iter().map(Vec::as_slice).collect();
    let time = col(tab, "time")?;
    let nr = d.res.len();
    let (rest, r) = (s.rest, s.replicas as f64);
    // the columns: v(bk), (a, b, x) per resonator, v(l) if a rest, the
    // block's draw, the sustainer's current
    let (ib, is) = (nb, nb + 1);
    let load_i = |y: &[f64]| {
        let i_rest = if rest.c > 0.0 {
            (y[0] - y[1 + 3 * nr]) / rest.r()
        } else {
            0.0
        };
        r * y[ib] + i_rest + bal.map_or(0.0, |n| y[n])
    };
    let stored = |y: &[f64]| {
        let mut w = 0.5 * d.c0() * y[0] * y[0];
        for (m, res) in d.res.iter().enumerate() {
            let i = crate::bank_cosim_deck::GYRATOR * y[3 + 3 * m];
            w += 0.5 * res.lm * i * i + 0.5 * res.cm * y[2 + 3 * m].powi(2);
        }
        if rest.c > 0.0 {
            w += 0.5 * rest.c * y[1 + 3 * nr].powi(2);
        }
        w
    };
    (1..cycles)
        .map(|c| {
            let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
            let pts = span(time, &cols, a, b);
            let pl = |_: f64, y: &[f64]| y[0] * load_i(y);
            let pos = sum(&pts, &|x, y| pl(x, y).max(0.0));
            let neg = sum(&pts, &|x, y| (-pl(x, y)).max(0.0));
            let pb = |y: &[f64]| y[0] * r * y[ib];
            let block = (
                sum(&pts, &|_, y| pb(y).max(0.0)),
                sum(&pts, &|_, y| (-pb(y)).max(0.0)),
            );
            let res = sum(&pts, &|_, y| {
                (0..nr)
                    .map(|m| (y[0] - y[1 + 3 * m]).powi(2) / d.res[m].rm)
                    .sum()
            });
            let sus = sum(&pts, &|_, y| y[0] * y[is]);
            let wave = pts
                .iter()
                .map(|(x, y)| (y[0] - d.target_at(theta(t, ph, *x))).abs())
                .fold(0.0, f64::max);
            let (first, last) = (&pts[0].1, &pts[pts.len() - 1].1);
            let v = harmonics(&pts, t, ph, crate::bank::ORDER);
            let band = pts
                .iter()
                .map(|(x, _)| {
                    let th = theta(t, ph, *x);
                    let y: f64 = v
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(k, h)| (*h * Cx::polar(1.0, k as f64 * th)).re)
                        .sum();
                    (v[0].re + y - d.target_at(th)).abs()
                })
                .fold(0.0, f64::max);
            Ok(CoCycle {
                v,
                band: band / d.pick.vdd,
                wave: wave / d.pick.vdd,
                res,
                delivered: pos,
                recovered: neg,
                block,
                sustained: sus,
                stored: (stored(first), stored(last)),
            })
        })
        .collect()
}

/// Per harmonic of the bank: the amplitude error (fraction) and phase
/// error (degrees of the harmonic) of the node phasors `v` (`0 ..= ORDER`).
pub fn errors(d: &Design, v: &[Cx]) -> Vec<(usize, f64, f64)> {
    d.bank
        .harmonics()
        .map(|k| {
            let r = v[k] / d.target(k);
            (k, r.abs() - 1.0, r.arg().to_degrees())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{PICKS, QModel};

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[1], (data, none), QModel::Equal)
    }

    #[test]
    fn the_patterns_differ_and_compute() {
        let w: Vec<Vec<Combo>> = Pattern::ALL.iter().map(|p| p.waves(12)).collect();
        for (a, wa) in w.iter().enumerate() {
            assert_eq!(wa.len(), 14);
            px::chain(wa).check().unwrap();
            for wb in &w[a + 1..] {
                assert_ne!(wa, wb);
            }
        }
        // the random pattern changes its operands and its neighbours
        let r = Pattern::Random.combos(12);
        assert!(r.iter().any(|c| c[0]) && r.iter().any(|c| !c[0]));
        assert!(r.windows(2).any(|x| x[0][2..] != x[1][2..]));
        // a seeded pattern: random-like, reachable, other waves than Random's
        // and than another seed's; Random's own seed gives Random
        for seed in [1, 2, 3] {
            let s = Pattern::Seeded(seed).combos(12);
            assert_ne!(s, r, "seed {seed}");
            assert!(s.iter().any(|c| c[0]) && s.iter().any(|c| !c[0]));
            px::chain(&Pattern::Seeded(seed).waves(12)).check().unwrap();
        }
        assert_ne!(Pattern::Seeded(1).combos(12), Pattern::Seeded(2).combos(12));
        assert_eq!(Pattern::Seeded(0x2545_f491_4f6c_dd1d).combos(12), r);
    }

    #[test]
    fn an_rc_block_gives_the_models_drive() {
        // a block that is itself the model's R–C (its current the R–C's on
        // the target): the locked drive is the feed-forward of the trim
        let d = design();
        let blk = Load {
            c: 7e-15,
            tau: 1e-11,
        };
        let mut i = vec![Cx::default(); crate::bank::ORDER + 1];
        for k in d.bank.harmonics() {
            i[k] = blk.y(d.w(k)) * d.target(k);
        }
        let s = Split::new(&d, i[1], 1e-11);
        // half of 20 pF in blocks of 7 fF
        assert_eq!(s.replicas, 1429);
        assert!((s.c_block / 7e-15 - 1.0).abs() < 1e-3, "{s:?}");
        let locked = Drive::locked(&d, &s, &i);
        let model = Drive::model(&d, &locked);
        for (a, b) in locked.j.iter().zip(&model.j) {
            assert!((*a - *b).abs() < 2e-3 * b.abs(), "{a:?} {b:?}");
        }
    }
}
