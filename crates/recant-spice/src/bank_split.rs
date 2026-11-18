//! Where a cell bench run loses its energy (issue #510, item 1, step 1):
//! the energy into the transistors of [`crate::bank_margin`]'s 2LAL buffer
//! per tick of the cycle and per device role, from one metered run.
//!
//! **Ticks.** The buffer is activated on `φ1`, so in each cycle tick 0 is
//! the input's rising edge (the T-gate turns on while its clock rests at
//! the bottom), tick 1 the clock's rising ramp, ticks 2–4 the flat top,
//! tick 5 the falling ramp, tick 6 the input's falling edge (turn-off) and
//! tick 7 the rest ([`TICK_NAMES`]).
//!
//! **Reading.** Energy on the ramp ticks is channel (adiabatic) loss;
//! energy on the input's edges is switching (non-adiabatic) loss; energy on
//! the flat ticks is leakage and ripple-driven loss. A lower delivered
//! energy `D` is less charge moved.
//!
//! **Check.** The transistors' and the load capacitors' metered energy
//! must equal the sources' net ([`Split::conserved`]). The loads are ideal
//! capacitors, but their metered energy over a window is not 0 on the
//! harmonic waves (`+0.0149` points of `D` at `10 MHz`, `+0.0299` at
//! `1 MHz`, about the same for every harmonic wave; `0` on the trapezoid):
//! the step-mean rule of [`crate::energy::integrate`] on the simulator's
//! steps, not a device's loss. Issue #510's review found the split without
//! it off by that much.
//!
//! **Time step.** A mixed deck runs at the finer of its two waves' largest
//! steps ([`step_timing`]): a trapezoid's step (`ramp / 40`) under harmonic
//! gate drives moved the result by `0.34` points of `D`.
//!
//! **The old window** (issue #517): [`measure`] and [`measure_mixed`]
//! measure a window that ends with the run (the end-effect record); new
//! code uses [`crate::cell_steady`], which builds its decks with
//! [`mixed_deck_of`].

use crate::bank_margin::{card_key_at, card_key_on};
use crate::clocks::{TICKS, Timing};
use crate::energy::{Table, integrate};
use crate::lal2_sweep::CELL;
use crate::s2lal_bench::{self as sb, Outcome};
use crate::s2lal_cache::Cache;
use crate::s2lal_gates::TERMINALS;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::col;
use std::path::Path;

/// What happens in each tick of the cycle (the buffer is activated on `φ1`).
pub const TICK_NAMES: [&str; TICKS] = [
    "input rises (turn-on)",
    "clock rises",
    "flat top",
    "flat top",
    "flat top",
    "clock falls",
    "input falls (turn-off)",
    "rest",
];

/// The device roles: the T-gate's NMOS and PMOS, and the clamp NMOS.
pub const ROLES: [&str; 3] = ["T-gate NMOS", "T-gate PMOS", "clamp NMOS"];

/// One run's energy split, J per operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// Into the transistors in each tick of the cycle.
    pub ticks: [f64; TICKS],
    /// Into the transistors of each role ([`ROLES`]).
    pub roles: [f64; 3],
    /// The sources' net: clock, data, clamps, supply.
    pub sources: [f64; 4],
    /// The clock's delivered energy.
    pub delivered: f64,
    /// The load capacitors' metered energy.
    pub loads: f64,
}

impl Split {
    /// The values in store order.
    pub fn to_vec(&self) -> Vec<f64> {
        let mut v = self.ticks.to_vec();
        v.extend(self.roles);
        v.extend(self.sources);
        v.push(self.delivered);
        v.push(self.loads);
        v
    }

    /// From [`Split::to_vec`]'s order.
    pub fn from_slice(v: &[f64]) -> Result<Split, String> {
        if v.len() != TICKS + 3 + 4 + 2 {
            return Err(format!("a split has 17 values, not {}", v.len()));
        }
        Ok(Split {
            ticks: std::array::from_fn(|i| v[i]),
            roles: std::array::from_fn(|i| v[TICKS + i]),
            sources: std::array::from_fn(|i| v[TICKS + 3 + i]),
            delivered: v[TICKS + 7],
            loads: v[TICKS + 8],
        })
    }

    /// The transistors' total.
    pub fn devices(&self) -> f64 {
        self.ticks.iter().sum()
    }

    /// The sources' total net.
    pub fn net(&self) -> f64 {
        self.sources.iter().sum()
    }

    /// Ramp ticks (1 and 5), switching ticks (0 and 6), flat ticks.
    pub fn kinds(&self) -> [f64; 3] {
        let t = &self.ticks;
        [t[1] + t[5], t[0] + t[6], t[2] + t[3] + t[4] + t[7]]
    }

    /// Whether the transistors' and the loads' total is the sources' net
    /// within `tol` (a fraction of the net).
    pub fn conserved(&self, tol: f64) -> bool {
        (self.devices() + self.loads - self.net()).abs() <= tol * self.net().abs()
    }
}

/// The role of a device with nodes `[d, g, s, b]`: 2 for a clamp (its gate
/// is a helper `cl…`), else 0 for an NMOS (bulk at ground), 1 for a PMOS.
pub fn role(nodes: &[String; 4]) -> usize {
    if nodes[1].starts_with("cl") {
        2
    } else if nodes[3] == "0" {
        0
    } else {
        1
    }
}

/// The split of the window `[t0, t0 + ops·cycle]` of the waveform `tab`
/// with the devices `devs`, per operation.
pub fn split_of(
    tab: &Table,
    devs: &[[String; 4]],
    t: &Timing,
    (t0, ops): (f64, usize),
    o: &Outcome,
) -> Result<Split, String> {
    let time = col(tab, "time")?;
    let (mut ticks, mut roles) = ([0.0; TICKS], [0.0; 3]);
    for (k, nodes) in devs.iter().enumerate() {
        for (x, node) in TERMINALS.iter().zip(nodes) {
            if node == "0" {
                continue;
            }
            let i = col(tab, &format!("i(vm{k}{x})"))?;
            let v = col(tab, &format!("v({node})"))?;
            for c in 0..ops {
                for (j, e) in ticks.iter_mut().enumerate() {
                    let a = t0 + c as f64 * t.cycle() + j as f64 * t.tick();
                    let w = integrate(time, v, i, 1.0, a, a + t.tick()).net();
                    *e += w;
                    roles[role(nodes)] += w;
                }
            }
        }
    }
    let n = ops as f64;
    Ok(Split {
        ticks: ticks.map(|e| e / n),
        roles: roles.map(|e| e / n),
        sources: [o.clocks(), o.data, o.clamps, o.supply].map(|f| f.net() / n),
        delivered: o.clocks().delivered / n,
        loads: o.loads / n,
    })
}

/// The timing whose largest simulator step ([`sb::tmax`]) is the finer of
/// `rail`'s and `gates'`: a mixed deck runs at it.
pub fn step_timing<'a>(rail: &'a Timing, gates: &'a Timing) -> &'a Timing {
    if sb::tmax(gates) < sb::tmax(rail) {
        gates
    } else {
        rail
    }
}

/// Store key of a single-wave [`measure_at`] run on `b` at largest step
/// `tmax` (s): checks `b` against `flavor` and keeps key version 1 on
/// [`crate::bank_card_key::KEPT_BENCHES`] at [`sb::stored_tmax`] (#586).
pub fn split_key(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    t: &Timing,
    tmax: f64,
) -> Result<String, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    Ok(format!(
        "split {}",
        card_key_at(flavor, t, tmax, &bsfx, &card)
    ))
}

/// The split of one metered run of the bench `b` at `t`, through the store
/// `dir/split.tsv` (keyed as the margin runs, with the bench's card and step).
pub fn measure(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    t: &Timing,
) -> Result<Split, String> {
    measure_at(b, flavor, dir, t, sb::tmax(t))
}

/// [`measure`] at largest step `tmax` (s) shared between key and transient.
pub fn measure_at(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    t: &Timing,
    tmax: f64,
) -> Result<Split, String> {
    let key = split_key(b, flavor, t, tmax)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("split.tsv")))?;
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let d = sb::deck(&s, CELL, t, true, false);
        let (o, tab) = sb::run_deck_at(b.tools(), &s, CELL, t, &d, &[], tmax)?;
        let ops = d.pattern.len();
        let sp = split_of(
            &tab,
            d.netlist.devices(),
            t,
            (ops as f64 * t.cycle(), ops),
            &o,
        )?;
        Ok(sp.to_vec())
    })?;
    Split::from_slice(&v)
}

/// The metered deck whose clock rails follow `rail` while the input drivers
/// and the helper clamps (the gate drives) follow `gates` (the causal
/// test of step 1: which wave carries the loss). Both are sampled on the
/// harmonic grid of `gates` (a trapezoid is exact on it).
pub fn mixed_deck(s: &crate::s2lal_bench::Setup, rail: &Timing, gates: &Timing) -> sb::Deck {
    mixed_deck_run(s, (rail, gates), 0)
}

/// [`mixed_deck`] with `after` cycles after the measured window (issue
/// #514: `after = 1` makes the window end in a steady cycle).
pub fn mixed_deck_run(
    s: &crate::s2lal_bench::Setup,
    (rail, gates): (&Timing, &Timing),
    after: usize,
) -> sb::Deck {
    mixed_deck_of(s, (CELL, true), (rail, gates), after)
}

/// [`mixed_deck_run`] of any `cell` of the bench's family, metered or not
/// (issue #517: the steady window of every datapath cell,
/// [`crate::cell_steady`]).
pub fn mixed_deck_of(
    s: &crate::s2lal_bench::Setup,
    (cell, meter): (crate::s2lal::Cell, bool),
    (rail, gates): (&Timing, &Timing),
    after: usize,
) -> sb::Deck {
    let cycles = 2 * crate::s2lal::pattern(cell, false).len() + after;
    let grid = if gates.shape == crate::clocks::Shape::Trapezoid {
        rail
    } else {
        gates
    };
    let knots = grid.knots(cycles);
    let wave = |i: usize, x: f64| gates.hat_at(i, x);
    let mut d = sb::deck_with_run(s, (cell, gates), (meter, false), (&knots, &wave), cycles);
    let clocks = crate::clocks::sources(&knots, &|i, x| rail.hat_at(i, x));
    let rest: String = d
        .text
        .lines()
        .filter(|l| !is_clock_line(l))
        .map(|l| format!("{l}\n"))
        .collect();
    d.text = clocks + &rest;
    d
}

/// Whether a deck line is one of the 8 clock sources (`Vph<i> ph<i> 0 …`).
pub fn is_clock_line(l: &str) -> bool {
    (0..TICKS).any(|i| l.starts_with(&format!("V{0} {0} 0 ", crate::clocks::hat(i))))
}

/// Store key of [`measure_mixed_at`] on `b` at largest step `tmax` (s).
pub fn mixed_key(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    (rail, gates): (&Timing, &Timing),
    tmax: f64,
) -> Result<String, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    let stored = sb::stored_tmax(rail).min(sb::stored_tmax(gates));
    let tsfx = sb::tmax_suffix(stored, tmax);
    Ok(format!(
        "split rail {} gates {}{tsfx}{bsfx}",
        card_key_on(flavor, rail, &card),
        card_key_on(flavor, gates, &card)
    ))
}

/// [`measure`] of [`mixed_deck`]: the rails on `rail`, the gate drives on
/// `gates`.
pub fn measure_mixed(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
) -> Result<Split, String> {
    let at = step_timing(rail, gates);
    measure_mixed_at(b, flavor, dir, (rail, gates), sb::tmax(at))
}

/// [`measure_mixed`] at largest step `tmax` (s) shared between key and run.
pub fn measure_mixed_at(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
    tmax: f64,
) -> Result<Split, String> {
    let key = mixed_key(b, flavor, (rail, gates), tmax)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("split.tsv")))?;
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let d = mixed_deck(&s, rail, gates);
        let at = step_timing(rail, gates);
        let (o, tab) = sb::run_deck_at(b.tools(), &s, CELL, at, &d, &[], tmax)?;
        let ops = d.pattern.len();
        let sp = split_of(
            &tab,
            d.netlist.devices(),
            rail,
            (ops as f64 * rail.cycle(), ops),
            &o,
        )?;
        Ok(sp.to_vec())
    })?;
    Split::from_slice(&v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;

    fn dev(model: &str) -> crate::devices::Device {
        crate::devices::Device {
            model: model.into(),
            l: 2.1e-8,
            nfin: 1,
        }
    }

    #[test]
    fn a_mixed_deck_takes_the_rails_from_one_wave_and_the_gates_from_the_other() {
        use crate::clocks::Shape;
        use crate::harmonic::Bank;
        let s = crate::s2lal_bench::Setup {
            pair: crate::devices::Pair {
                nmos: dev("nmos_sram"),
                pmos: dev("pmos_sram"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: crate::lal2::Family::Lal2,
        };
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let tr = Timing::new(0.7, 1e-8);
        let mixed = mixed_deck(&s, &tr, &h);
        let plain = sb::deck_with(&s, CELL, &h, true, false, &h.knots(4), &|i, x| {
            h.hat_at(i, x)
        });
        let clocks = |t: &str| t.lines().filter(|l| is_clock_line(l)).count();
        assert_eq!((clocks(&mixed.text), clocks(&plain.text)), (TICKS, TICKS));
        // the gate drives are the harmonic deck's, the rails are not
        let gates = |t: &str| {
            t.lines()
                .filter(|l| l.starts_with("Va") || l.starts_with("Vcl"))
                .map(String::from)
                .collect::<Vec<_>>()
        };
        assert_eq!(gates(&mixed.text), gates(&plain.text));
        assert!(!gates(&mixed.text).is_empty());
        let rail = |t: &str| {
            t.lines()
                .find(|l| l.starts_with("Vph1 "))
                .unwrap()
                .to_string()
        };
        assert_ne!(rail(&mixed.text), rail(&plain.text));
        assert!(is_clock_line("Vph3 ph3 0 PWL(0 0)") && !is_clock_line("Vcl3 cl3 0 PWL(0 0)"));
    }

    fn nodes(d: &str, g: &str, s: &str, b: &str) -> [String; 4] {
        [d, g, s, b].map(String::from)
    }

    #[test]
    fn a_mixed_run_takes_the_finer_step_of_its_two_waves() {
        use crate::clocks::Shape;
        use crate::harmonic::Bank;
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let tr = Timing::new(0.7, 1e-8);
        assert!(sb::tmax(&h) < sb::tmax(&tr));
        assert_eq!(step_timing(&tr, &h), &h);
        assert_eq!(step_timing(&h, &tr), &h);
        assert_eq!(step_timing(&h, &h), &h);
    }

    #[test]
    fn a_device_role_is_its_gate_then_its_bulk() {
        assert_eq!(role(&nodes("q0h", "a0h", "p1", "0")), 0);
        assert_eq!(role(&nodes("q0h", "a1h", "p1", "vdd")), 1);
        assert_eq!(role(&nodes("q0h", "cl0", "0", "0")), 2);
    }

    #[test]
    fn a_split_round_trips_and_sums_by_kind() {
        let s = Split {
            ticks: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
            roles: [10.0, 20.0, 6.0],
            sources: [30.0, 4.0, 1.5, 1.0],
            delivered: 99.0,
            loads: 0.5,
        };
        assert_eq!(Split::from_slice(&s.to_vec()).unwrap(), s);
        assert!(Split::from_slice(&[0.0; 16]).is_err());
        assert_eq!(s.kinds(), [8.0, 8.0, 20.0]);
        assert_eq!(s.devices(), 36.0);
        assert_eq!(s.net(), 36.5);
        // the devices and the loads make the net; the devices alone do not
        assert!(s.conserved(0.0));
        assert!(!Split { loads: 0.0, ..s }.conserved(0.01));
        let off = Split {
            sources: [30.0, 4.0, 1.5, 1.4],
            ..s
        };
        // 0.4 off of 36.9: within 1.1 %, not within 1 %
        assert!(off.conserved(0.011) && !off.conserved(0.01));
    }

    #[test]
    fn the_split_integrates_each_tick_of_each_cycle_per_op() {
        // one device, its drain at 1 V carrying 1 A for the whole run:
        // 1 W, so each tick holds one tick of energy per cycle
        let t = Timing::new(0.7, 1.0);
        let n = 400;
        let tstop = 4.0 * t.cycle();
        let time: Vec<f64> = (0..=n).map(|k| tstop * k as f64 / n as f64).collect();
        let mut tab = Table::new();
        tab.insert("time".into(), time.clone());
        tab.insert("v(x)".into(), vec![1.0; n + 1]);
        tab.insert("i(vm0d)".into(), vec![1.0; n + 1]);
        tab.insert("v(cl1)".into(), vec![0.0; n + 1]);
        tab.insert("i(vm0g)".into(), vec![0.0; n + 1]);
        let o = Outcome {
            ops: 2,
            phases: vec![Flow::default(); TICKS],
            data: Flow::default(),
            supply: Flow::default(),
            clamps: Flow::default(),
            swing_error: 0.0,
            worst: String::new(),
            track: None,
            devices: None,
            loads: 0.0,
            transistors: 1,
            points: n + 1,
        };
        assert_eq!(
            split_of(
                &tab,
                &[],
                &t,
                (2.0 * t.cycle(), 2),
                &Outcome {
                    loads: 3.0,
                    ..o.clone()
                }
            )
            .unwrap()
            .loads,
            1.5
        );
        let devs = [nodes("x", "cl1", "0", "0")];
        let s = split_of(&tab, &devs, &t, (2.0 * t.cycle(), 2), &o).unwrap();
        for e in s.ticks {
            assert!((e - t.tick()).abs() < 1e-9, "{e}");
        }
        assert!((s.roles[2] - t.cycle()).abs() < 1e-9 && s.roles[0] == 0.0);
        // the current flows only in tick 1 of each cycle (the clock's
        // rise): all of the energy is in tick 1, none in the others
        let tick1 = |x: f64| {
            let u = x.rem_euclid(t.cycle()) / t.tick();
            if (1.0..2.0).contains(&u) { 1.0 } else { 0.0 }
        };
        tab.insert("i(vm0d)".into(), time.iter().map(|&x| tick1(x)).collect());
        let s = split_of(&tab, &devs, &t, (2.0 * t.cycle(), 2), &o).unwrap();
        let step = tstop / n as f64;
        assert!((s.ticks[1] - t.tick()).abs() <= step, "{:?}", s.ticks);
        for (j, e) in s.ticks.iter().enumerate().filter(|x| x.0 != 1) {
            assert!(e.abs() <= step, "tick {j}: {e}");
        }
    }
}
