//! The harmonic bank of one phase driving a transistor-level 2LAL load in
//! ngspice (issue #295, the transistor-load item; #23 criterion 3).
//!
//! **The rail.** The bank ([`crate::bank::Design`], sized and trimmed for
//! #18's R–C rail of [`C_REF`]) sits on [`PHASE`]'s rail node `bk`. The
//! #294 prefix bit-slice ([`crate::lal2_prefix`], SRAM devices, #17 median
//! wires) is the real block: every device on its `φ3` rail draws its
//! current from `bk` through the 0 V meter `Vph3`, so the block's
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
//! current source at `bk` with a phasor [`Drive`], and a DC current (the
//! sustainer holds the rail's mean: the real block takes a net charge per
//! cycle). [`Drive::locked`] is #18's controller after it settled: the
//! currents that hold the node on the target with the measured load.
//! [`Drive::model`] is #18's feed-forward from the R–C trim alone.
//!
//! **The start.** Every bank state is a capacitor voltage (each motional
//! inductor is a gyrator, `L = C_x/g²`, [`GYRATOR`]), so `.ic` sets the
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
use std::fmt::Write as _;

/// The bank's phase.
pub const PHASE: usize = 3;

/// The share of the rail's stages that are real cells.
pub const REAL_SHARE: f64 = 0.5;

/// Largest co-simulation steps per cycle.
pub const STEPS: usize = 8192;

/// The gyrators' transconductance, S.
pub const GYRATOR: f64 = 1e-3;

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
        }
    }

    /// The pattern's `n` waves.
    pub fn combos(self, n: usize) -> Vec<Combo> {
        const ZERO: Combo = [false; 7];
        const ONE: Combo = [true, true, true, false, true, false, true];
        let tuples = px::reachable();
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        (0..n)
            .map(|i| match self {
                Pattern::Zeros => ZERO,
                Pattern::Ones => ONE,
                Pattern::Alternating if i % 2 == 0 => ZERO,
                Pattern::Alternating => ONE,
                Pattern::Random => {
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

/// The bank's cycle phase at time `x` (0 at `φ3`'s plateau centre).
pub fn theta(t: &Timing, x: f64) -> f64 {
    2.0 * PI * (x - t.peak(PHASE)) / t.cycle()
}

/// The samples of `cols` over `[a, b]`, the ends interpolated.
fn span(time: &[f64], cols: &[&[f64]], a: f64, b: f64) -> Vec<(f64, Vec<f64>)> {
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

/// Harmonics `0 ..= order` of column 0 over the samples (a cycle): the
/// mean, then `(2/T) ∫ y e^{−jkθ}`.
fn harmonics(pts: &[(f64, Vec<f64>)], t: &Timing, order: usize) -> Vec<Cx> {
    let period = t.cycle();
    (0..=order)
        .map(|k| {
            let s = if k == 0 { 1.0 } else { 2.0 } / period;
            let re = sum(pts, &|x, y| y[0] * (k as f64 * theta(t, x)).cos());
            let im = sum(pts, &|x, y| -y[0] * (k as f64 * theta(t, x)).sin());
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

/// The block's cycles `1 …` from its run on the ideal target wave.
pub fn block_cycles(tab: &Table, t: &Timing, cycles: usize) -> Result<Vec<BlockCycle>, String> {
    let time = col(tab, "time")?;
    let v = col(tab, "v(ph3)")?;
    let i: Vec<f64> = col(tab, "i(vph3)")?.iter().map(|x| -x).collect();
    (1..cycles)
        .map(|c| {
            let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
            let f = energy::integrate(time, v, &i, 1.0, a, b);
            Ok(BlockCycle {
                i: harmonics(&span(time, &[&i], a, b), t, crate::bank::ORDER),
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
    /// on the target, the rest with stage time constant `tau`.
    pub fn new(d: &Design, i1: Cx, tau: f64) -> Split {
        let c_block = (i1 / d.target(1)).im / d.w(1);
        let replicas = (REAL_SHARE * C_REF / c_block).round().max(1.0) as usize;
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

/// `Σ_k Re{x_k e^{jkθ}}` over the bank's harmonics.
fn wave(d: &Design, x: &dyn Fn(usize) -> Cx, th: f64) -> f64 {
    d.bank
        .harmonics()
        .map(|k| (x(k) * Cx::polar(1.0, k as f64 * th)).re)
        .sum()
}

/// The co-simulation deck: the chain deck `body` with its `φ3` source
/// replaced by the bank of `d`, the split `s` and the drive `j` (timing
/// `t`).
pub fn deck(body: &str, d: &Design, s: &Split, j: &Drive, t: &Timing) -> Result<String, String> {
    let src = "Vph3 ph3 0 ";
    if !body.lines().any(|l| l.starts_with(src)) {
        return Err("no φ3 source in the chain deck".into());
    }
    let mut out: String = body
        .lines()
        .filter(|l| !l.starts_with(src))
        .map(|l| format!("{l}\n"))
        .collect();
    let th0 = theta(t, 0.0);
    let dc = d.pick.vdd / 2.0;
    let g = GYRATOR;
    let mut ic = vec![("bk".to_string(), d.target_at(th0))];
    let _ = writeln!(out, "Vph3 ph3 bk 0\nFblk 0 bk Vph3 {}", s.replicas - 1);
    let _ = writeln!(out, "CS bk 0 {:e}", d.c0());
    for (m, r) in d.res.iter().enumerate() {
        let w = |k: usize| d.w(k);
        let im = |k: usize| d.target(k) / r.z(w(k));
        let _ = writeln!(out, "R{m} bk a{m} {:e}", r.rm);
        let _ = writeln!(
            out,
            "GL{m} a{m} b{m} x{m} 0 {g:e}\nGX{m} 0 x{m} a{m} b{m} {g:e}"
        );
        let _ = writeln!(
            out,
            "CX{m} x{m} 0 {:e}\nCM{m} b{m} 0 {:e}",
            r.lm * g * g,
            r.cm
        );
        ic.push((format!("x{m}"), wave(d, &im, th0) / g));
        let vc = |k: usize| im(k) / Cx::new(0.0, w(k) * r.cm);
        ic.push((format!("b{m}"), dc + wave(d, &vc, th0)));
    }
    if s.rest.c > 0.0 {
        let _ = writeln!(out, "RL bk l {:e}\nCL l 0 {:e}", s.rest.r(), s.rest.c);
        let vl = |k: usize| d.target(k) / Cx::new(1.0, d.w(k) * s.rest.tau);
        ic.push(("l".into(), dc + wave(d, &vl, th0)));
    }
    let tp = t.peak(PHASE);
    for (k, jk) in d.bank.harmonics().zip(&j.j) {
        // Re{J e^{jk(ωx − ωt₃)}} = a cos kωx + b sin kωx
        let jj = *jk * Cx::polar(1.0, -d.w(k) * tp);
        let (a, b) = (jj.re, -jj.im);
        let ph = a.atan2(b).to_degrees();
        let f = d.pick.f * k as f64;
        let _ = writeln!(out, "I{k} 0 bk SIN(0 {:e} {f:e} 0 0 {ph:e})", a.hypot(b));
    }
    let _ = writeln!(out, "IDC 0 bk DC {:e}", j.dc);
    for c in ic.chunks(8) {
        let v: Vec<String> = c.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
        let _ = writeln!(out, ".ic {}", v.join(" "));
    }
    Ok(out)
}

/// The bank vectors the co-simulation analysis reads.
pub fn vectors(d: &Design, s: &Split) -> Vec<String> {
    let mut v = vec!["v(bk)".to_string()];
    for m in 0..d.res.len() {
        v.extend([format!("v(a{m})"), format!("v(b{m})"), format!("v(x{m})")]);
    }
    if s.rest.c > 0.0 {
        v.push("v(l)".into());
    }
    v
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

/// The co-simulated cycles `1 … cycles − 1` from the waveform `tab`.
pub fn cosim_cycles(
    tab: &Table,
    t: &Timing,
    d: &Design,
    s: &Split,
    j: &Drive,
    cycles: usize,
) -> Result<Vec<CoCycle>, String> {
    let names = vectors(d, s);
    let mut cols: Vec<&[f64]> = names
        .iter()
        .map(|n| col(tab, n))
        .collect::<Result<_, _>>()?;
    let meter: Vec<f64> = col(tab, "i(vph3)")?.iter().map(|x| -x).collect();
    cols.push(&meter);
    let time = col(tab, "time")?;
    let nr = d.res.len();
    let (rest, r) = (s.rest, s.replicas as f64);
    // the columns: v(bk), (a, b, x) per resonator, v(l) if a rest, i_block
    let load_i = |y: &[f64]| {
        let i_rest = if rest.c > 0.0 {
            (y[0] - y[1 + 3 * nr]) / rest.r()
        } else {
            0.0
        };
        r * y[y.len() - 1] + i_rest
    };
    let stored = |y: &[f64]| {
        let mut w = 0.5 * d.c0() * y[0] * y[0];
        for (m, res) in d.res.iter().enumerate() {
            let i = GYRATOR * y[3 + 3 * m];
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
            let pb = |y: &[f64]| y[0] * r * y[y.len() - 1];
            let block = (
                sum(&pts, &|_, y| pb(y).max(0.0)),
                sum(&pts, &|_, y| (-pb(y)).max(0.0)),
            );
            let res = sum(&pts, &|_, y| {
                (0..nr)
                    .map(|m| (y[0] - y[1 + 3 * m]).powi(2) / d.res[m].rm)
                    .sum()
            });
            let sus = sum(&pts, &|x, y| y[0] * j.at(d, theta(t, x)));
            let wave = pts
                .iter()
                .map(|(x, y)| (y[0] - d.target_at(theta(t, *x))).abs())
                .fold(0.0, f64::max);
            let (first, last) = (&pts[0].1, &pts[pts.len() - 1].1);
            let v = harmonics(&pts, t, crate::bank::ORDER);
            let band = pts
                .iter()
                .map(|(x, _)| {
                    let th = theta(t, *x);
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

    #[test]
    fn the_deck_has_every_resonator_and_the_drive_in_phase() {
        let d = design();
        let pk = px::PICKS[1];
        let t = timing(&pk);
        let s = Split {
            c_block: 7e-15,
            replicas: 1000,
            rest: Load {
                c: C_REF - 7e-12,
                tau: 1e-11,
            },
        };
        let j = Drive {
            j: d.bank
                .harmonics()
                .map(|k| Cx::new(1e-6 * k as f64, 2e-6))
                .collect(),
            dc: 3e-9,
        };
        let body = "Vph3 ph3 0 PWL(0 0 1 1)\nVph2 ph2 0 0\n";
        let text = super::deck(body, &d, &s, &j, &t).unwrap();
        assert!(!text.contains("Vph3 ph3 0 ") && text.contains("Vph2 ph2 0 0"));
        assert!(text.contains("Vph3 ph3 bk 0\nFblk 0 bk Vph3 999\n"));
        for (m, r) in d.res.iter().enumerate() {
            assert!(text.contains(&format!("R{m} bk a{m} {:e}\n", r.rm)));
            assert!(text.contains(&format!("CX{m} x{m} 0 {:e}\n", r.lm * GYRATOR * GYRATOR)));
            assert!(text.contains(&format!("CM{m} b{m} 0 {:e}\n", r.cm)));
        }
        assert_eq!(text.matches("\nGL").count(), d.res.len());
        // each sine source is Re{J e^{jkθ}} at the bank's phase
        for x in [0.0, 0.123 * t.cycle(), 0.77 * t.cycle()] {
            let mut sum = j.dc;
            for line in text
                .lines()
                .filter(|l| l.starts_with('I') && l.contains("SIN("))
            {
                let args = line.split_once("SIN(").map_or("", |x| x.1);
                let f: Vec<f64> = args
                    .split([')', ' '])
                    .filter_map(|w| w.parse().ok())
                    .collect();
                // SIN(0 amp f 0 0 ph)
                let (amp, hz, ph) = (f[1], f[2], f[5]);
                sum += amp * (2.0 * PI * hz * x + ph.to_radians()).sin();
            }
            let want = j.at(&d, theta(&t, x));
            assert!(
                (sum - want).abs() < 1e-9 * want.abs().max(1e-6),
                "{sum} {want}"
            );
        }
        assert!(body.lines().count() == 2 && text.matches(".ic ").count() >= 2);
        assert!(text.contains(&format!("v(bk)={:e}", d.target_at(theta(&t, 0.0)))));
        assert!(text.contains("IDC 0 bk DC 3e-9"));
        assert!(super::deck("Vph2 ph2 0 0\n", &d, &s, &j, &t).is_err());
    }
}
