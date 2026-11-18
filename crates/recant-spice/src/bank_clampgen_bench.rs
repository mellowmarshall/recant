//! The cell bench with a real helper clamp `č` (issue #514, item 3).
//!
//! The bench of [`crate::bank_split`] drives the buffer's helper clamp
//! with an ideal source on its wave (`Vdd` minus the input pulse built from
//! the clock wave). Here that source is replaced by #274's generator
//! ([`crate::lal2_clampgen`]): the ring of 8 S2LAL latch pairs on the same
//! 8 rails, with the datapath's 1-fin devices of the bench's own pair
//! ([`FINS`]). The cell's clamp node is fed by the ring's helper
//! `Š_{a−1}` through a 0 V meter (`Vcl<a>`, so the bench's clamp flow is
//! the energy that the helper puts into the cell's clamp gates). That
//! helper also carries the clamp gates of `SHARE − 1` other buffers as a
//! capacitor, every other helper `SHARE` buffers' (as
//! [`crate::lal2_clampgen::run`]). The data drivers stay ideal.
//!
//! **Meters.** The ring's clock and supply nodes are its own (`gph<i>`,
//! `gvdd`), each fed from the bench's node through a 0 V meter, so the
//! ring's energy is what its meters take in less what its helper puts into
//! the cell ([`Real::ring`]). The cell's metered devices and loads must equal
//! the cell's sources' net ([`Real::conserved`]).
//!
//! **Window.** [`measure`] takes the cycles run after the measured window
//! (`0`: the old bench's run, whose window ends with the run; `1`: a
//! steady window, [`crate::bank_steady`]); the helpers are judged against
//! the ideal `č` built over the same run, inside the window.
//!
//! **Like for like.** One gate's helper costs the ring's energy per cycle
//! over the `STAGES × SHARE` gates it serves ([`Real::per_op`]); the ideal
//! helper's net is part of the plain bench's net.

use crate::asap7::Flavor;
use crate::bank_margin::card_key_on;
use crate::bank_split::{Split, split_of};
use crate::bank_step::Step;
use crate::clocks::{self, TICKS, Timing};
use crate::energy::{integrate, interp};
use crate::lal2;
use crate::lal2_clampgen::{self as clampgen, SHARE, STAGES};
use crate::lal2_sweep::CELL;
use crate::s2lal_bench as sb;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks::TRACK_SAMPLES;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::col;
use std::path::Path;

/// The generator's device fins: the datapath's ([`clampgen::FINS`]`[0]`).
pub const FINS: u32 = clampgen::FINS[0];

/// The ring's own node for the bench's node `x` (a clock or the supply), or
/// `None` for a node of its own.
fn ring_node(x: &str) -> Option<String> {
    let clock = (0..TICKS).any(|i| x == clocks::hat(i));
    (clock || x == "vdd").then(|| format!("g{x}"))
}

/// The ring's netlist lines with their own instance names (`Ng…`) and their
/// own clock and supply nodes ([`ring_node`]).
pub fn ring_text(text: &str) -> String {
    text.lines()
        .map(|l| {
            let mut w: Vec<String> = l.split(' ').map(String::from).collect();
            if w[0].starts_with('N') {
                w[0] = format!("Ng{}", &w[0][1..]);
                for x in &mut w[1..5] {
                    if let Some(y) = ring_node(x) {
                        *x = y;
                    }
                }
            }
            w.join(" ") + "\n"
        })
        .collect()
}

/// The meter (`Vg<x>`, its current `i(vg<x>)`) of the ring's node fed from
/// the bench's node `x`.
fn meter(x: &str) -> String {
    format!("vg{x}")
}

/// The bench deck at `t` (the rails, the data drivers and the ring on one
/// wave) at `step`, with the ring in place of the ideal helper clamps; the
/// stages whose clamps the ring feeds.
pub fn deck(s: &sb::Setup, t: &Timing, (step, after): (Step, usize)) -> (sb::Deck, Vec<usize>) {
    let mut d = crate::bank_split::mixed_deck_run(s, (t, t), after);
    d.text = format!("{}{}", step.options(), d.text);
    let cycles = 2 * d.pattern.len();
    let mut out = String::new();
    let mut fed = Vec::new();
    for l in d.text.lines() {
        let a = l
            .strip_prefix("Vcl")
            .and_then(|r| r.split(' ').next()?.parse::<usize>().ok());
        match a {
            Some(a) => {
                let h = clampgen::helper(a + STAGES - 1);
                out += &format!("V{0} {0} {h} 0\n", lal2::clamp(a));
                fed.push(a % STAGES);
            }
            None => out += &format!("{l}\n"),
        }
    }
    let gate = clampgen::clamp_gates(&s.pair) as f64 * s.gate_cap;
    let loads: [f64; STAGES] = std::array::from_fn(|j| {
        let own = fed
            .iter()
            .filter(|&&a| (a + STAGES - 1) % STAGES == j)
            .count();
        (SHARE - own) as f64 * gate
    });
    for x in (0..TICKS).map(clocks::hat).chain(["vdd".into()]) {
        out += &format!("Vg{x} {x} g{x} 0\n");
    }
    let pair = s.pair.with_nfin(FINS);
    out += &ring_text(&clampgen::ring(&pair, t, &loads, cycles));
    d.text = out;
    (d, fed)
}

/// The vectors the ring adds: its meters' currents and the helpers.
fn vectors() -> Vec<String> {
    let mut v: Vec<String> = (0..TICKS)
        .map(clocks::hat)
        .chain(["vdd".into()])
        .map(|x| format!("i({})", meter(&x)))
        .collect();
    v.extend((0..STAGES).map(|j| format!("v({})", clampgen::helper(j))));
    v
}

/// One run with the real `č`, per operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Real {
    /// The cell's metered split: its rail and supply sources less the ring's
    /// meters, its clamp source the helper's meter (`delivered`: the 8
    /// rails' into the cell and the ring).
    pub split: Split,
    /// The ring's energy: its meters in, less its helper into the cell, J.
    pub ring: f64,
    /// Every helper's worst deviation from the ideal `č` of the same wave
    /// over the measured cycles, fraction of `Vdd`.
    pub helper_track: f64,
    /// The cell's worst output deviation at the sample times ([`sb::SWING_TOL`]).
    pub swing: f64,
    /// The cell's worst deviation over the run (`< 0`: not checked).
    pub track: f64,
}

impl Real {
    /// The cell's energy with one gate's share of the generator, J per op.
    pub fn per_op(&self) -> f64 {
        self.split.devices() + self.split.loads + self.generator()
    }

    /// One gate's share of the ring's energy, J per op.
    pub fn generator(&self) -> f64 {
        self.ring / (STAGES * SHARE) as f64
    }

    /// The cell's devices and loads against its own sources' net, within
    /// `tol` of that net.
    pub fn conserved(&self, tol: f64) -> bool {
        self.split.conserved(tol)
    }

    /// The cell's logic check and the helpers' tracking (the generator's own
    /// test: below [`sb::TRACK_TOL`]).
    pub fn valid(&self) -> [bool; 2] {
        let logic = self.swing <= sb::SWING_TOL && self.track <= sb::TRACK_TOL;
        [logic, self.helper_track < sb::TRACK_TOL]
    }

    fn to_vec(self) -> Vec<f64> {
        let mut v = self.split.to_vec();
        v.extend([self.ring, self.helper_track, self.swing, self.track]);
        v
    }

    fn from_slice(v: &[f64]) -> Result<Real, String> {
        let n = v.len();
        if n < 4 {
            return Err("a real-č row is too short".into());
        }
        Ok(Real {
            split: Split::from_slice(&v[..n - 4])?,
            ring: v[n - 4],
            helper_track: v[n - 3],
            swing: v[n - 2],
            track: v[n - 1],
        })
    }
}

/// Checked `clampgen.tsv` store key of [`measure`] (#606).
pub fn real_c_key(
    b: &Bench,
    flavor: Flavor,
    t: &Timing,
    (step, after): (Step, usize),
) -> Result<String, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    let after_sfx = if after > 0 {
        format!(" after {after}")
    } else {
        String::new()
    };
    Ok(format!(
        "real-c {}{after_sfx} fins {FINS} share {SHARE} {}{bsfx}",
        step.key(),
        card_key_on(flavor, t, &card)
    ))
}

/// The run of the bench `b` of `flavor` at `t` and `step` with the real
/// `č`, through the store `dir/clampgen.tsv`.
pub fn measure(
    b: &Bench,
    flavor: Flavor,
    dir: &Path,
    t: &Timing,
    (step, after): (Step, usize),
) -> Result<Real, String> {
    let key = real_c_key(b, flavor, t, (step, after))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("clampgen.tsv")))?;
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let (d, _) = deck(&s, t, (step, after));
        let (o, tab) = sb::run_deck_at(b.tools(), &s, CELL, t, &d, &vectors(), step.tmax(t))?;
        let ops = d.pattern.len();
        let (t0, t1) = (ops as f64 * t.cycle(), 2.0 * ops as f64 * t.cycle());
        let mut split = split_of(&tab, d.netlist.devices(), t, (t0, ops), &o)?;
        let time = col(&tab, "time")?;
        // what the ring's meters take in, per op: [clocks, supply]
        let mut into = [0.0; 2];
        for (k, x) in (0..TICKS)
            .map(clocks::hat)
            .chain(["vdd".into()])
            .enumerate()
        {
            let (v, i) = (
                col(&tab, &format!("v({x})"))?,
                col(&tab, &format!("i({})", meter(&x)))?,
            );
            into[usize::from(k == TICKS)] += integrate(time, v, i, 1.0, t0, t1).net() / ops as f64;
        }
        // the cell's own sources: the rails and the supply less the ring's
        split.sources[0] -= into[0];
        split.sources[3] -= into[1];
        let ring = into[0] + into[1] - split.sources[2];
        let real = Real {
            split,
            ring,
            helper_track: helper_track(&tab, t, d.cycles, (t0, t1))?,
            swing: o.swing_error,
            track: o.track.map_or(-1.0, |x| x.0),
        };
        Ok(real.to_vec())
    })?;
    Real::from_slice(&v)
}

/// Every helper's worst deviation from the ideal `č` of `t`'s wave over
/// `[t0, t1]` of a run of `cycles` cycles, fraction of `Vdd`.
fn helper_track(
    tab: &crate::energy::Table,
    t: &Timing,
    cycles: usize,
    (t0, t1): (f64, f64),
) -> Result<f64, String> {
    let time = col(tab, "time")?;
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let wave = |i: usize, y: f64| t.hat_at(i, y);
    let mut worst = 0.0f64;
    for j in 0..STAGES {
        let v = col(tab, &format!("v({})", clampgen::helper(j)))?;
        let n = ((t1 - t0) / dt).round() as usize;
        for k in 0..=n {
            let x = t0 + k as f64 * dt;
            let want = lal2::clamp_at(t, j + 1, cycles, x, &wave);
            worst = worst.max((interp(time, v, x) - want).abs() / t.vdd);
        }
    }
    Ok(worst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_step::deck_at;
    use crate::clocks::Shape;
    use crate::devices::{Device, Pair};
    use crate::harmonic::Bank;

    fn setup() -> sb::Setup {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        sb::Setup {
            pair: Pair {
                nmos: d("nmos_sram"),
                pmos: d("pmos_sram"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: lal2::Family::Lal2,
        }
    }

    #[test]
    fn the_ring_takes_the_ideal_clamps_place_on_its_own_metered_nodes() {
        let s = setup();
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let (d, fed) = deck(&s, &h, (Step::trap(400), 0));
        let plain = deck_at(&s, (&h, &h), Step::trap(400));
        // the buffer's one clamp, fed from the helper of the phase before
        assert_eq!(fed.len(), 1);
        let a = fed[0];
        let line = format!("V{0} {0} {1} 0\n", lal2::clamp(a), clampgen::helper(a + 7));
        assert!(d.text.contains(&line), "{line}");
        assert!(
            plain
                .text
                .contains(&format!("V{} {} 0 PWL(", lal2::clamp(a), lal2::clamp(a)))
        );
        assert!(
            !d.text
                .contains(&format!("V{} {} 0 PWL(", lal2::clamp(a), lal2::clamp(a)))
        );
        // the ring's devices are its own and sit on its own rails
        let ring: Vec<&str> = d.text.lines().filter(|l| l.starts_with("Ng")).collect();
        assert_eq!(ring.len(), STAGES * 20);
        for l in &ring {
            let w: Vec<&str> = l.split(' ').collect();
            assert!(w[1..5].iter().all(|x| ring_node(x).is_none()), "{l}");
        }
        assert!(
            ring.iter().any(|l| l.contains(" gph3 ")) && ring.iter().any(|l| l.contains(" gvdd "))
        );
        // the cell's devices are untouched: same count as the plain deck
        let cell = |t: &str| {
            t.lines()
                .filter(|l| l.starts_with('N') && !l.starts_with("Ng"))
                .count()
        };
        assert_eq!(cell(&d.text), cell(&plain.text));
        assert!(d.text.contains("Vgph0 ph0 gph0 0\n") && d.text.contains("Vgvdd vdd gvdd 0\n"));
        assert_eq!(meter("ph0"), "vgph0");
        assert!(vectors().contains(&"i(vgvdd)".to_string()));
        // the fed helper carries SHARE − 1 buffers' clamp gates, the others SHARE
        let g = clampgen::clamp_gates(&s.pair) as f64 * s.gate_cap;
        let cap = |j: usize| {
            let l = d
                .text
                .lines()
                .find(|l| l.starts_with(&format!("Ch{j} ")))
                .unwrap();
            l.rsplit(' ').next().unwrap().parse::<f64>().unwrap()
        };
        let own = (a + 7) % STAGES;
        assert!((cap(own) - (SHARE - 1) as f64 * g).abs() < 1e-24);
        assert!((cap((own + 1) % STAGES) - SHARE as f64 * g).abs() < 1e-24);
    }

    #[test]
    fn a_real_row_round_trips_and_shares_the_ring_over_its_gates() {
        let split = Split {
            ticks: [1.0; 8],
            roles: [2.0, 3.0, 3.0],
            sources: [5.0, 1.0, 2.0, 0.5],
            delivered: 9.0,
            loads: 0.5,
        };
        let r = Real {
            split,
            ring: 160.0,
            helper_track: 0.02,
            swing: 0.01,
            track: 0.05,
        };
        assert_eq!(Real::from_slice(&r.to_vec()).unwrap(), r);
        assert!(Real::from_slice(&[0.0; 3]).is_err());
        assert_eq!(r.generator(), 2.0);
        assert_eq!(r.per_op(), 8.0 + 0.5 + 2.0);
        assert!(r.conserved(0.0));
        assert_eq!(r.valid(), [true, true]);
        assert_eq!(
            Real {
                helper_track: 0.1,
                ..r
            }
            .valid(),
            [true, false]
        );
        assert_eq!(Real { swing: 0.031, ..r }.valid(), [false, true]);
        assert_eq!(Real { track: 0.11, ..r }.valid(), [false, true]);
    }

    #[test]
    fn a_bench_node_maps_to_the_rings_own() {
        assert_eq!(ring_node("ph5").as_deref(), Some("gph5"));
        assert_eq!(ring_node("vdd").as_deref(), Some("gvdd"));
        assert_eq!(ring_node("g0_1c"), None);
        assert_eq!(ring_node("0"), None);
        let t = ring_text("N3 ph2 g0_1h vdd vdd pmos_sram L=2.1e-8 nfin=1\nCh0 g0_1c 0 1e-15\n");
        assert_eq!(
            t,
            "Ng3 gph2 g0_1h gvdd gvdd pmos_sram L=2.1e-8 nfin=1\nCh0 g0_1c 0 1e-15\n"
        );
    }
}
