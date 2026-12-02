//! The slice's flow and report (issues #1003, #1009): layout, KLayout DRC and
//! LVS, extraction, the grid's ladders, and the three 10 MHz ngspice runs
//! of [`crate::slice_deck`] at the calibrated `stage2-10MHz` pick
//! ([`PICKS`]`[0]`: SRAM 0.70 V, 10 ns ramps, TT), compared.
//!
//! **Figures per run.** `E/op`: the net energy of every source per cycle
//! (one wave through the 8 levels of every bit row per cycle): what the
//! slice dissipates, grid included. `E_in/op`: the energy the sources
//! deliver per cycle, most of it recovered. The report also gives both
//! per bit row. `used`: the chain run's worst fraction of its
//! tolerances ([`Outcome::used`], functional at ≤ 1), with `track`, the
//! worst deviation from the expected waveform. The 50% stage lag: each
//! stage wire's 50% rising crossing after its expected waveform's, mean
//! and largest over the measured cycles.
//!
//! **ΔE.** The post-layout run's delivered energy over the bare run's is
//! predicted, lumped, as the charge of what the layout adds:
//! `½V²·Σ C·a` over the extracted signal C (in-cell M1–M3 and the stage
//! wires' M4; `a` the charges per cycle of each net from the chain's
//! values, 1 for a grid net), plus `½V²·C` of each grid net's ladder, plus
//! the ladders' `I²R` over both ramps with their cells' load at the taps
//! ([`crate::ladder::Ladder::ramp_loss`]). The run must land within
//! [`SPLIT_TOL`] of the prediction.

use std::collections::BTreeMap;
use std::path::Path;

use recant_spice::asap7::Flavor;
use recant_spice::clocks::{TICKS, Timing};
use recant_spice::energy::{Table, interp};
use recant_spice::lal2::Family;
use recant_spice::lal2_chain::{Chain, Kind, wire};
use recant_spice::lal2_chain_jobs;
use recant_spice::lal2_chain_run::Outcome;
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_wire::Quantile;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::s2lal_tran::col;

use crate::calibrate::{self, FIT_CELLS};
use crate::extract::Model;
use crate::geometry::{self, Geometry};
use crate::klayout::Tools;
use crate::rules::Rules;
use crate::slice::Slice;
use crate::slice_deck::{self, Post};

/// Largest relative distance of the post-layout run's added delivered
/// energy from the lumped prediction.
pub const SPLIT_TOL: f64 = 0.25;

/// One run's figures.
#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    /// Net energy per cycle, joules.
    pub e_op: f64,
    /// Delivered energy per cycle, joules.
    pub e_in: f64,
    /// The worst fraction of the tolerances used.
    pub used: f64,
    /// The worst tracking deviation, fraction of `Vdd`.
    pub track: f64,
    /// The 50% stage lag, (mean, largest), seconds.
    pub lag: (f64, f64),
}

/// The lumped prediction of the added delivered energy, joules per cycle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// The extracted signal C's charge.
    pub signal: f64,
    /// The grid ladders' charge.
    pub grid: f64,
    /// The grid's `I²R`.
    pub i2r: f64,
}

impl Split {
    /// The prediction.
    pub fn total(&self) -> f64 {
        self.signal + self.grid + self.i2r
    }
}

/// The report.
#[derive(Debug, Clone)]
pub struct Report {
    /// DRC items per rule.
    pub drc: BTreeMap<String, usize>,
    /// Whether LVS matched.
    pub lvs: bool,
    /// The extracted FETs.
    pub fets: usize,
    /// The schematic's ports with no extracted net of their name.
    pub missing: Vec<String>,
    /// Per grid net: R to the farthest tap (ohms), C (farads), Elmore τ
    /// of the grid alone and with its cells' load (seconds).
    pub grid: Vec<(String, f64, f64, f64, f64)>,
    /// Per signal net: R (ohms), C (farads).
    pub nets: Vec<(String, f64, f64)>,
    /// Bare, wired and post-layout runs.
    pub runs: [Figures; 3],
    /// The prediction.
    pub split: Split,
    /// The temperature, °C.
    pub temp: f64,
    /// The bit rows.
    pub bits: usize,
}

impl Report {
    /// The measured added delivered energy, joules per cycle.
    pub fn delta(&self) -> f64 {
        self.runs[2].e_in - self.runs[0].e_in
    }

    /// Whether every run is functional, LVS matched, and ΔE is within
    /// [`SPLIT_TOL`] of the prediction; else why not.
    pub fn verdict(&self) -> Result<(), String> {
        if !self.lvs {
            return Err("LVS mismatch".into());
        }
        if let Some((k, f)) = self.runs.iter().enumerate().find(|(_, f)| f.used > 1.0) {
            return Err(format!("run {k} not functional: used {:.3}", f.used));
        }
        let x = self.delta() / self.split.total();
        if (x - 1.0).abs() > SPLIT_TOL {
            return Err(format!(
                "ΔE {:.4e} J is {x:.3}x the lumped prediction",
                self.delta()
            ));
        }
        Ok(())
    }

    /// The report as text.
    pub fn text(&self) -> String {
        let mut s = format!(
            "{} bit rows; DRC {:?}; LVS {} ({} FETs); {} °C\n",
            self.bits, self.drc, self.lvs, self.fets, self.temp
        );
        for (n, r, c, tau, load) in &self.grid {
            s += &format!(
                "grid {n}: R {r:.1} Ω, C {:.3} fF, τ {:.4} ps (loaded {:.4} ps)\n",
                c * 1e15,
                tau * 1e12,
                load * 1e12
            );
        }
        for (n, r, c) in &self.nets {
            s += &format!("net {n}: R {r:.1} Ω, C {:.4} fF\n", c * 1e15);
        }
        let per = self.bits.max(1) as f64;
        for (name, f) in ["bare", "wired", "post-layout"].iter().zip(&self.runs) {
            s += &format!(
                "{name}: E/op {:.4} aJ ({:.4} aJ/bit), E_in/op {:.4} fJ ({:.4} fJ/bit), used {:.3}, track {:.4}, lag {:.3}/{:.3} ns\n",
                f.e_op * 1e18,
                f.e_op * 1e18 / per,
                f.e_in * 1e15,
                f.e_in * 1e15 / per,
                f.used,
                f.track,
                f.lag.0 * 1e9,
                f.lag.1 * 1e9
            );
        }
        let p = &self.split;
        s + &format!(
            "ΔE_in {:.4} aJ ({:.4} aJ/bit) vs predicted {:.4} aJ (signal C {:.4}, grid C {:.4}, grid I²R {:.3e}): {:.3}x\n",
            self.delta() * 1e18,
            self.delta() * 1e18 / per,
            p.total() * 1e18,
            p.signal * 1e18,
            p.grid * 1e18,
            p.i2r * 1e18,
            self.delta() / p.total()
        )
    }
}

fn figures(o: &Outcome, lag: (f64, f64)) -> Figures {
    let all = o.clocks + o.clamps + o.gated + o.supply + o.extra;
    let n = o.cycles as f64;
    Figures {
        e_op: o.net() / n,
        e_in: all.delivered / n,
        used: o.used(),
        track: o.units.iter().map(|u| u.1.track).fold(0.0, f64::max),
        lag,
    }
}

/// The upward crossings of `v / 2` of `f` sampled at `xs`.
fn rises(xs: &[f64], f: &dyn Fn(usize) -> f64, half: f64) -> Vec<f64> {
    (1..xs.len())
        .filter(|&i| f(i - 1) < half && f(i) >= half)
        .map(|i| {
            let (a, b) = (f(i - 1), f(i));
            xs[i - 1] + (xs[i] - xs[i - 1]) * (half - a) / (b - a)
        })
        .collect()
}

/// The 50% stage lag of the waveform `tab` (module notes), seconds.
pub fn lag(tab: &Table, t: &Timing, chain: &Chain) -> Result<(f64, f64), String> {
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let dt = t.tick() / 400.0;
    let xs: Vec<f64> = (0..(end / dt) as usize).map(|i| i as f64 * dt).collect();
    let mut lags = Vec::new();
    for s in (chain.signals.iter()).filter(|s| matches!(s.kind, Kind::Stage { .. })) {
        for l in 0..2u8 {
            let v = col(tab, &format!("v({})", wire(&s.name, l)))?;
            let want = rises(&xs, &|i| chain.level_at(t, s, l, xs[i]), t.vdd / 2.0);
            let got = rises(&xs, &|i| interp(time, v, xs[i]), t.vdd / 2.0);
            for te in want.iter().filter(|x| **x >= t.cycle()) {
                if let Some(g) = got.iter().find(|g| (**g - te).abs() < t.tick() / 2.0) {
                    lags.push(g - te);
                }
            }
        }
    }
    if lags.is_empty() {
        return Err("no stage edge to time".into());
    }
    let mean = lags.iter().sum::<f64>() / lags.len() as f64;
    Ok((mean, lags.iter().copied().fold(f64::MIN, f64::max)))
}

/// The charges per measured cycle of the wire `net` of `chain`: a stage
/// wire's or gate output's pulses (its stage's tick, `+2` for the reverse
/// gate's), 1 for anything else.
pub fn activity(chain: &Chain, net: &str) -> f64 {
    let found = chain.signals.iter().find_map(|s| {
        let rest = net.strip_prefix(s.name.as_str())?.strip_suffix('h')?;
        let (kind, l) = rest.split_at(rest.len().checked_sub(1)?);
        let l = l.parse::<u8>().ok().filter(|l| *l < 2)?;
        let extra = match kind {
            "" | "f" => 0,
            "v" => 2,
            _ => return None,
        };
        Some((s, usize::try_from(s.level).ok()? + extra, l))
    });
    let Some((s, tick, l)) = found else {
        return 1.0;
    };
    let cycles = chain.waves();
    let on = (1..cycles)
        .filter(|c| {
            (c + 1)
                .checked_sub(tick / TICKS)
                .and_then(|w| s.values.get(w))
                == Some(&Some(l == 1))
        })
        .count();
    on as f64 / (cycles - 1) as f64
}

/// The lumped prediction of `post` (module notes); `dev_c` is the device
/// load per grid tap, farads.
pub fn split(chain: &Chain, post: &Post, t: &Timing, dev_c: f64) -> Split {
    let half = 0.5 * t.vdd * t.vdd;
    let mut signal = 0.0;
    for (n, c) in &post.incell {
        signal += half * c * activity(chain, n);
    }
    for (n, (_, c)) in &post.wires {
        signal += half * c * activity(chain, n);
    }
    let grid = post.ladders.iter().map(|l| half * l.c_total()).sum();
    let i2r = (post.ladders.iter())
        .map(|l| {
            let load = post.incell.get(&l.net).copied().unwrap_or(0.0) / l.taps.len().max(1) as f64;
            2.0 * l.loaded(load + dev_c).ramp_loss(t.vdd, t.ramp)
        })
        .sum();
    Split { signal, grid, i2r }
}

/// The LVS geometry of `s` with its nets named as the schematic's,
/// mapped one bit row at a time ([`Slice::sites`]).
pub fn named(r: &Rules, s: &Slice, g: &Geometry) -> Result<Geometry, String> {
    let seed: BTreeMap<String, String> = (g.nets().into_iter())
        .filter(|n| s.schematic.is_port(n))
        .map(|n| (n.clone(), n))
        .collect();
    let mut map = seed.clone();
    for bit in 0..s.bits {
        let mine: Vec<_> = (calibrate::sites(g).into_iter().zip(&g.devices))
            .filter(|(_, d)| {
                s.stage_at(r, d.x, d.y)
                    .is_some_and(|k| s.stages[k].bit == bit)
            })
            .map(|(x, _)| x)
            .collect();
        let tol = crate::Generated::site_tol(r);
        for (k, v) in geometry::map_nets(&s.sites(r, bit), &mine, &seed, tol)? {
            if map.get(&k).is_some_and(|x| *x != v) {
                return Err(format!("net {k}: mapped to {} and {v}", map[&k]));
            }
            map.insert(k, v);
        }
    }
    Ok(g.renamed(&map))
}

/// The whole flow for `s` placing `chain` (module notes), its files in
/// `dir`.
pub fn run(
    tools: &Tools,
    tools_dir: &Path,
    chain: &Chain,
    s: &Slice,
    dir: &Path,
) -> Result<Report, String> {
    let r = Rules::asap7();
    let pick = &PICKS[0];
    let (gds, sp) = (dir.join("slice.gds"), dir.join("slice.sp"));
    let io = |e: std::io::Error| e.to_string();
    std::fs::write(&gds, crate::gds::write(&s.layout(&r), r.dbu)).map_err(io)?;
    std::fs::write(&sp, s.schematic.spice(&r)).map_err(io)?;
    let drc = tools.drc(&gds, dir)?;
    let lvs = tools.lvs(&gds, &sp, &[], dir)?;
    let nets = lvs.geometry.nets();
    let missing = (s.schematic.ports.iter())
        .filter(|p| !nets.iter().any(|n| n.eq_ignore_ascii_case(p)))
        .cloned()
        .collect();
    let geo = named(&r, s, &lvs.geometry)?;
    let fit: Vec<_> = (FIT_CELLS.iter())
        .map(|c| tools.official(c, Flavor::Sram, dir))
        .collect::<Result<_, _>>()?;
    let model = Model::new(&r, calibrate::fit(&fit));
    let b = Bench::load(tools_dir, pick.flavor)?.of_family(Family::Lal2);
    let t = Timing::new(pick.vdd, pick.ramp);
    if (1.0 / t.cycle() / pick.hz - 1.0).abs() > 1e-9 {
        return Err(format!(
            "{} Hz clocks, not the pick's {}",
            1.0 / t.cycle(),
            pick.hz
        ));
    }
    let built = chain.build(&b.setup.pair, None);
    let post = slice_deck::post(&r, s, &geo, &model, &built.taps)?;
    let mut grid = Vec::new();
    for l in &post.ladders {
        let tau = l.check(&post.text)?;
        let load = post.incell.get(&l.net).copied().unwrap_or(0.0) / l.taps.len() as f64;
        grid.push((
            l.net.clone(),
            l.r_far(),
            l.c_total(),
            tau,
            l.loaded(load).tau(),
        ));
    }
    let nets = (post.r.iter())
        .map(|(n, rr)| {
            (
                n.clone(),
                *rr,
                post.incell.get(n).copied().unwrap_or(0.0) + post.wires.get(n).map_or(0.0, |w| w.1),
            )
        })
        .collect();
    let w = lal2_chain_jobs::wiring(Quantile::Median)?;
    let bodies = slice_deck::decks(chain, &b.setup.pair, &t, &w, &post.text);
    let mut runs = Vec::new();
    let mut dev_c = 0.0;
    for (k, body) in bodies.iter().enumerate() {
        let name = ["bare", "wired", "post-layout"][k];
        std::fs::write(dir.join(format!("{name}.cir")), body).map_err(io)?;
        let meters = (k == 2).then_some(post.meters.as_slice());
        let (o, tab) = slice_deck::simulate(&b, &t, (chain, (k == 1).then_some(&w)), meters, body)
            .map_err(|e| format!("{name} run: {e}"))?;
        if k == 0 {
            // the devices' load per grid tap: what the bare run's rail
            // sources charge, ½CV² per tap per cycle
            let taps: usize = post.ladders.iter().map(|l| l.taps.len()).sum();
            let rails = (o.clocks + o.clamps).delivered / o.cycles as f64;
            dev_c = 2.0 * rails / (t.vdd * t.vdd) / taps.max(1) as f64;
        }
        runs.push(figures(&o, lag(&tab, &t, chain)?));
    }
    let runs: [Figures; 3] = runs.try_into().map_err(|_| "not three runs")?;
    Ok(Report {
        drc,
        lvs: lvs.matched,
        fets: lvs.geometry.devices.len(),
        missing,
        grid,
        nets,
        runs,
        split: split(chain, &post, &t, dev_c),
        temp: b.setup.temp,
        bits: s.bits,
    })
}
