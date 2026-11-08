//! Multi-stage 2LAL decks (issue #20): latch-pair stages chained across
//! levels, ideal drivers, link ports, gate-coupled reads and stage loads,
//! with the #17 wire model on every stage output and every rail share.
//! The retention ring of [`crate::lal2_ring`] is one such chain (buffer
//! stages closed by link ports); the prefix slice is
//! [`crate::lal2_prefix`], the register-file row [`crate::lal2_rf`].
//!
//! # Stages
//!
//! A signal of **level** `k` is the output of a stage on `φ_k`: it rises in
//! tick `k`, is valid for ticks `k+1 … k+5` and falls in tick `k+6`
//! ([`expected`]). A stage of level `k` is a forward/reverse latch pair
//! (Frank et al., Figs. 6–7; [`crate::lal2_ring`]): the forward gate on
//! `φ_k` reads signals of level `k − 1` and is enabled onto the output by
//! `φ_{k−1}`; the reverse gate computes the same function on `φ_{k+2}`
//! from signals of level `k + 1`, enabled by `φ_{k+3}`, and takes the
//! output back to 0. A gate's input must come from the level just before
//! its clock (two levels earlier it falls in the gate's own falling tick),
//! so a reverse gate reads **Bennett copies** of the forward inputs one
//! level after the stage ([`Chain::check`]: the timing rule and the copy
//! values, every wave).
//!
//! **Waves.** Wave `c` is the data entering level 0 in cycle `c`; a signal
//! carries one value per wave (`None`: no pulse on either wire). Index 0 of
//! a value vector is wave −1, whose pulses are still up at `t = 0` on the
//! higher levels.
//!
//! **Wires.** Every stage and read output wire is driven at its near end
//! (`x_n`, with the #94 in-cell C) and read at its far end `x` through the
//! π-model stage wire; every unit's rails reach it through its own share
//! (`<rail>_<unit>`), behind a 0 V source whose current meters the unit's
//! energy ([`Built::taps`]). Ideal drivers sit at the far end.
//!
//! **Complements.** A stage input written `~x` reads the complement of
//! `x`: its two wires swapped ([`control`]), the free NOT of a dual-rail
//! signal.

use crate::clocks::{TICKS, Timing};
use crate::devices::Pair;
use crate::lal2::{self, Family};
use crate::lal2_wire::{self, Quantile};
use crate::lal2_wire_deck::near;
use crate::s2lal_gates::{Netlist, Rails};
use crate::wire::{Layer, Wire};

/// A stage's logic function on 2LAL signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `q = a`.
    Buf,
    /// `q = a ∧ b` (`q¹` an AND of the 1 wires, `q⁰` an OR of the 0 wires).
    And,
    /// `q = a ⊕ b`: `q^L = a⁰ ∧ b^L ∨ a¹ ∧ b^{1−L}` (the mux).
    Xor,
    /// `q = s ? x : y` (inputs `[s, x, y]`): `q^L = s¹ ∧ x^L ∨ s⁰ ∧ y^L`.
    Mux,
}

impl Op {
    /// Number of inputs.
    pub fn arity(self) -> usize {
        match self {
            Op::Buf => 1,
            Op::And | Op::Xor => 2,
            Op::Mux => 3,
        }
    }

    /// The function.
    pub fn eval(self, x: &[bool]) -> bool {
        match self {
            Op::Buf => x[0],
            Op::And => x[0] && x[1],
            Op::Xor => x[0] != x[1],
            Op::Mux => {
                if x[0] {
                    x[1]
                } else {
                    x[2]
                }
            }
        }
    }

    /// Add output wire `l` of the gate on phase `ph` reading the signals
    /// `ins` (wire bases) to `n`, driving `q`.
    pub fn build(self, n: &mut Netlist, ph: usize, ins: &[String], l: u8, q: &Rails) {
        let c = |i: usize, l: u8| control(&ins[i], l);
        match (self, l) {
            (Op::Buf, _) => n.buffer(ph, &c(0, l), q),
            (Op::And, 1) => n.and2(ph, &c(0, 1), &c(1, 1), q),
            (Op::And, _) => n.or2(ph, &c(0, 0), &c(1, 0), q),
            (Op::Xor, _) => n.mux(ph, &c(0, 0), &c(1, l), &c(0, 1), &c(1, 1 - l), q),
            (Op::Mux, _) => n.mux(ph, &c(0, 1), &c(1, l), &c(0, 0), &c(2, l), q),
        }
    }
}

/// What produces a signal.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A latch-pair stage: function, forward inputs (level − 1), reverse
    /// inputs (level + 1).
    Stage {
        /// The function.
        op: Op,
        /// The forward gate's inputs.
        fwd: Vec<String>,
        /// The reverse gate's inputs (Bennett copies).
        rev: Vec<String>,
        /// Gated clock nodes of the forward and reverse gates (a buffer
        /// stage only: the gate-coupled read port, whose gates' clocks
        /// pulse only in read cycles; the enables keep their clocks, so the
        /// output never floats); `None`: `φ_k` and `φ_{k+2}`.
        gated: Option<[String; 2]>,
    },
    /// An ideal source at the node.
    Driven,
    /// A port joined by T-gates to the signal `ring` while the control
    /// `ctl` is low and to the signal `driver` while it is high (the ring's
    /// write link).
    Link {
        /// The ring signal.
        ring: String,
        /// The driver signal.
        driver: String,
        /// The control node (its complement is `<ctl>b`).
        ctl: String,
    },
}

/// One signal of a chain.
#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    /// The wire base (wires `<name><l>h`).
    pub name: String,
    /// The level (a read: the phase of its clock).
    pub level: isize,
    /// What produces it.
    pub kind: Kind,
    /// Its value per wave, wave −1 first.
    pub values: Vec<Option<bool>>,
}

/// A stage load: the forward buffer of one more stage reading `from` on
/// phase `ph`, its output on its own hold devices (energy metered apart).
#[derive(Debug, Clone, PartialEq)]
pub struct Load {
    /// The signal loaded.
    pub from: String,
    /// The phase of the reading stage.
    pub ph: usize,
}

/// An ideal control or clock source besides the 8 clocks and the clamps.
#[derive(Debug, Clone, PartialEq)]
pub enum Wave {
    /// High over each window `[on, off]` (seconds; rising over one ramp
    /// from `on`, falling over one ramp from `off`), else 0; `invert`: the
    /// complement.
    Windows {
        /// The windows.
        windows: Vec<(f64, f64)>,
        /// Whether this is the complement.
        invert: bool,
    },
    /// `φ_ph`'s pulse in the cycles listed (a gated clock: a read clock,
    /// whose node is a rail of the units it feeds).
    Gated {
        /// The phase.
        ph: usize,
        /// The cycles it pulses in.
        cycles: Vec<usize>,
    },
}

impl Wave {
    /// The level at `x`, volts.
    pub fn at(&self, t: &Timing, x: f64) -> f64 {
        match self {
            Wave::Windows { windows, invert } => {
                let ramp = |a: f64| ((x - a) / t.ramp).clamp(0.0, 1.0);
                let v = windows
                    .iter()
                    .map(|&(a, b)| ramp(a) - ramp(b))
                    .fold(0.0, f64::max);
                t.vdd * if *invert { 1.0 - v } else { v }
            }
            Wave::Gated { ph, cycles } => {
                let n = cycles.iter().max().map_or(0, |m| m + 2);
                let active: Vec<bool> =
                    (0..n).map(|i| i > 0 && cycles.contains(&(i - 1))).collect();
                gated(t, *ph, &active, x)
            }
        }
    }
}

/// A multi-stage deck's contents.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chain {
    /// The signals, each stage after its forward inputs.
    pub signals: Vec<Signal>,
    /// The stage loads.
    pub loads: Vec<Load>,
    /// The other ideal sources: `(node, wave)`.
    pub extras: Vec<(String, Wave)>,
    /// The cycles of the run: the values cover waves −1 … `cycles − 1`,
    /// and may cover one more (a signal of negative level, such as a ring's
    /// link port, pulses for the next wave inside the run).
    pub cycles: usize,
    /// The suffix of every rail the units draw from (issue #301: a domain
    /// whose clocks and helpers stop, `ph<i><suffix>` and `cl<a><suffix>`,
    /// and any gated clock, sources in [`Chain::extras`]); empty: the 8
    /// clocks, the clamps and the gated clocks as named.
    pub domain: String,
    /// Data-balanced cells (issue #370): every AND/OR and mux gate gets a
    /// dummy of its own networks reading its inputs' other wires, so that
    /// its clock charges the same internal nodes and channels whatever the
    /// data ([`dummy`]).
    pub balanced: bool,
}

/// The wire model of a chain: the stage output wire, the in-cell C at its
/// near end, and the rail layer and quantile of the rail shares.
#[derive(Debug, Clone, PartialEq)]
pub struct Wiring {
    /// Each output wire.
    pub out: Wire,
    /// In-cell capacitance at the near end, farads.
    pub cell_c: f64,
    /// The rail layer.
    pub layer: Layer,
    /// The quantile (cell width factor).
    pub q: Quantile,
}

/// A built chain netlist.
#[derive(Debug, Clone)]
pub struct Built {
    /// The devices.
    pub netlist: Netlist,
    /// The wires and the tap meters.
    pub wires: String,
    /// Every rail tap: `(unit, rail, meter source name)`.
    pub taps: Vec<(String, String, String)>,
    /// The nodes of each output wire `(far end, near end and π nodes)`.
    pub wire_nodes: Vec<(String, Vec<String>)>,
}

/// Wire `l` of signal `s`.
pub fn wire(s: &str, l: u8) -> String {
    Rails::of(s, l).hat
}

/// The signal a stage input reads and whether it reads the complement
/// (`~x`).
pub fn polarity(input: &str) -> (&str, bool) {
    input
        .strip_prefix('~')
        .map_or((input, false), |x| (x, true))
}

/// The gate-control pair of symbol `l` of a stage input (a complement:
/// the other symbol's).
pub fn control(input: &str, l: u8) -> Rails {
    let (s, inv) = polarity(input);
    Family::Lal2.control(s, l ^ u8::from(inv))
}

/// The dummy of a gate wire `l` with inputs `ins` and output base `base`
/// (issue #370): the same network reading every input's complement (in
/// 2LAL the other wire), driving its own output node `<base>b<l>h`, which
/// nothing reads (its hold network and helper clamp keep it from
/// floating). In every cycle the gate and its dummy see the input tuples
/// `x` and `¬x`: the select and input T-gates that conduct, and the
/// internal nodes they charge, are then the same in number for every `x`
/// (the AND's `x`, the OR's `y`, the mux's branch nodes), and each input
/// wire drives the same gates as its complement.
pub fn dummy(ins: &[String], base: &str, l: u8) -> (Vec<String>, Rails) {
    let flip = |x: &String| match x.strip_prefix('~') {
        Some(y) => y.to_string(),
        None => format!("~{x}"),
    };
    let out = Rails {
        hat: wire(&format!("{base}b"), l),
        cup: String::new(),
    };
    (ins.iter().map(flip).collect(), out)
}

/// The forward and reverse gates' output bases of stage `s`.
pub fn internals(s: &str) -> [String; 2] {
    [format!("{s}f"), format!("{s}v")]
}

/// The output base of the load on `s`.
pub fn load_out(s: &str) -> String {
    format!("{s}d")
}

/// The expected level of a wire active in the waves `active` (wave −1
/// first) of a signal of `level`, at `x`: the data pulse of a stage on
/// phase `level + 1`.
pub fn expected(t: &Timing, level: isize, active: &[bool], x: f64) -> f64 {
    let a = level.rem_euclid(TICKS as isize) + 1;
    let m = (level + 1 - a) / TICKS as isize;
    t.data_hat(a as usize, active, x + (1 - m) as f64 * t.cycle())
}

/// A gated clock active in `active` (wave −1 first) on phase `ph` at `x`:
/// `φ_ph`'s pulse of each active cycle.
pub fn gated(t: &Timing, ph: usize, active: &[bool], x: f64) -> f64 {
    let c = (x / t.cycle()).floor();
    let mut out = 0.0f64;
    for k in [c - 1.0, c, c + 1.0] {
        let i = k as isize + 1;
        if i >= 0 && active.get(i as usize).copied().unwrap_or(false) {
            let tau = x - k * t.cycle() - ph as f64 * t.tick();
            if (0.0..t.cycle()).contains(&tau) {
                out = out.max(t.phase0(tau));
            }
        }
    }
    out
}

impl Chain {
    /// The signal named `s`.
    pub fn get(&self, s: &str) -> Option<&Signal> {
        self.signals.iter().find(|x| x.name == s)
    }

    /// The cycles of the run.
    pub fn waves(&self) -> usize {
        self.cycles
    }

    /// Whether wire `l` of `s` pulses in each wave (wave −1 first).
    pub fn active(&self, s: &Signal, l: u8) -> Vec<bool> {
        s.values.iter().map(|v| *v == Some(l == 1)).collect()
    }

    /// The expected level of wire `l` of `s` at `x`.
    pub fn level_at(&self, t: &Timing, s: &Signal, l: u8, x: f64) -> f64 {
        expected(t, s.level, &self.active(s, l), x)
    }

    /// Check the timing rule and the values: every forward input one level
    /// before its stage and every reverse input one level after, every
    /// stage's value its function of its forward inputs and of its reverse
    /// inputs in every wave (the Bennett copies carry the same values), a
    /// link's value its driver's where the driver pulses, else its ring
    /// signal's, a read's its source's.
    pub fn check(&self) -> Result<(), String> {
        let n = self.signals.first().map_or(0, |s| s.values.len());
        if n < self.cycles + 1 {
            return Err(format!("{n} waves for {} cycles", self.cycles));
        }
        for s in &self.signals {
            if s.values.len() != n {
                return Err(format!("{}: {} waves, not {n}", s.name, s.values.len()));
            }
            let get = |x: &str| {
                self.get(polarity(x).0)
                    .ok_or(format!("{}: no input {x}", s.name))
            };
            match &s.kind {
                Kind::Stage {
                    op,
                    fwd,
                    rev,
                    gated,
                } => {
                    if gated.is_some() && *op != Op::Buf {
                        return Err(format!("{}: gated clocks on a {op:?} stage", s.name));
                    }
                    for (ins, lv, side) in
                        [(fwd, s.level - 1, "forward"), (rev, s.level + 1, "reverse")]
                    {
                        if ins.len() != op.arity() {
                            return Err(format!("{}: {side} arity", s.name));
                        }
                        let sig: Vec<&Signal> =
                            ins.iter().map(|x| get(x)).collect::<Result<_, _>>()?;
                        if let Some(x) = sig.iter().find(|x| x.level != lv) {
                            return Err(format!(
                                "{}: {side} input {} at level {}, not {lv}",
                                s.name, x.name, x.level
                            ));
                        }
                        for w in 0..n {
                            let v: Option<Vec<bool>> = (sig.iter().zip(ins))
                                .map(|(x, i)| x.values[w].map(|v| v != polarity(i).1))
                                .collect();
                            let idle = gated.is_some() && s.values[w].is_none();
                            if !idle && v.map(|v| op.eval(&v)) != s.values[w] {
                                return Err(format!(
                                    "{}: {side} value in wave {}",
                                    s.name,
                                    w as isize - 1
                                ));
                            }
                        }
                    }
                }
                Kind::Link { ring, driver, .. } => {
                    let (r, d) = (get(ring)?, get(driver)?);
                    for w in 0..n {
                        let want = d.values[w].or(r.values[w]);
                        if want != s.values[w] {
                            return Err(format!(
                                "{}: link value in wave {}",
                                s.name,
                                w as isize - 1
                            ));
                        }
                    }
                }
                Kind::Driven => {}
            }
        }
        Ok(())
    }

    /// The netlist of `pair` with the wires of `wiring` (none: the taps
    /// only); the gated clocks are rails.
    pub fn build(&self, pair: &Pair, wiring: Option<&Wiring>) -> Built {
        let rails: Vec<String> = self
            .extras
            .iter()
            .filter(|e| matches!(e.1, Wave::Gated { .. }))
            .map(|e| e.0.clone())
            .collect();
        let mut n = Netlist::new(pair, false).of_family(Family::Lal2);
        let mut b = Built {
            netlist: Netlist::new(pair, false),
            wires: String::new(),
            taps: Vec::new(),
            wire_nodes: Vec::new(),
        };
        let mut rail_set: Vec<String> = (0..TICKS)
            .flat_map(|i| [crate::clocks::hat(i), lal2::clamp(i)])
            .collect();
        rail_set.extend(rails.iter().cloned());
        let out_node = |x: &str| {
            if wiring.is_some() {
                near(x)
            } else {
                x.to_string()
            }
        };
        for s in &self.signals {
            let from = n.transistors();
            let k = s.level.rem_euclid(TICKS as isize) as usize;
            match &s.kind {
                Kind::Stage {
                    op,
                    fwd,
                    rev,
                    gated,
                } => {
                    let [f, v] = internals(&s.name);
                    for l in 0..2u8 {
                        let q = Rails {
                            hat: out_node(&wire(&s.name, l)),
                            cup: String::new(),
                        };
                        let (rf, rv) = (Rails::of(&f, l), Rails::of(&v, l));
                        for (ph, ins, r, side) in [(k, fwd, &rf, 0), (k + 2, rev, &rv, 1)] {
                            match gated {
                                Some(g) => {
                                    let clk = Rails {
                                        hat: g[side].clone(),
                                        cup: String::new(),
                                    };
                                    let c = control(&ins[0], l);
                                    n.buffer_with(&clk, ph, &c, r);
                                }
                                None => op.build(&mut n, ph, ins, l, r),
                            }
                            if self.balanced && gated.is_none() && *op != Op::Buf {
                                let base = if side == 0 { &f } else { &v };
                                let (ins, out) = dummy(ins, base, l);
                                op.build(&mut n, ph, &ins, l, &out);
                            }
                        }
                        n.enable(&Rails::clock(k + TICKS - 1), &rf, &q);
                        n.enable(&Rails::clock(k + 3), &rv, &q);
                    }
                }
                Kind::Link { ring, driver, ctl } => {
                    let on = Rails {
                        hat: ctl.clone(),
                        cup: format!("{ctl}b"),
                    };
                    for l in 0..2u8 {
                        n.tg(&wire(driver, l), &wire(&s.name, l), &on);
                        n.tg(&wire(ring, l), &wire(&s.name, l), &on.inactive());
                    }
                }
                Kind::Driven => {}
            }
            if matches!(s.kind, Kind::Stage { .. }) {
                self.finish(&mut n, &mut b, &s.name, from, &rail_set, wiring, true);
            }
        }
        for ld in &self.loads {
            let from = n.transistors();
            for l in 0..2u8 {
                let q = Rails::of(&load_out(&ld.from), l);
                n.buffer(ld.ph, &Family::Lal2.control(&ld.from, l), &q);
            }
            self.finish(
                &mut n,
                &mut b,
                &load_out(&ld.from),
                from,
                &rail_set,
                wiring,
                false,
            );
        }
        b.netlist = n;
        b
    }

    /// Tap the rails of the unit `unit` (devices from `from` on) and wire
    /// its output if `wired`.
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        n: &mut Netlist,
        b: &mut Built,
        unit: &str,
        from: usize,
        rail_set: &[String],
        wiring: Option<&Wiring>,
        wired: bool,
    ) {
        let tap = |x: &str| format!("{x}_{unit}");
        let used: Vec<String> = rail_set
            .iter()
            .filter(|r| n.devices()[from..].iter().any(|d| d.contains(r)))
            .cloned()
            .collect();
        n.retap(from, &|x| used.iter().any(|r| r == x).then(|| tap(x)));
        let count = n.transistors() - from;
        for r in &used {
            let m = format!("vt_{r}_{unit}");
            let src = format!("{r}{}", self.domain);
            match wiring {
                Some(w) => {
                    let mid = format!("{}_m", tap(r));
                    b.wires += &format!("{m} {src} {mid} 0\n");
                    let rail = lal2_wire::rail_wire(&w.layer, count, w.q);
                    b.wires += &rail.pi(&format!("{r}_{unit}"), &mid, &tap(r)).0;
                }
                None => b.wires += &format!("{m} {src} {} 0\n", tap(r)),
            }
            b.taps.push((unit.to_string(), src, m));
        }
        if let (true, Some(w)) = (wired, wiring) {
            for l in 0..2u8 {
                let x = wire(unit, l);
                let (text, inner) = w.out.pi(&x, &near(&x), &x);
                b.wires += &text;
                b.wires += &format!("Cn{x} {} 0 {:e}\n", near(&x), w.cell_c);
                let mut all = vec![near(&x)];
                all.extend(inner.into_iter().filter(|y| *y != x));
                b.wire_nodes.push((x, all));
            }
        }
    }

    /// The inputs whose clocks they gate, per unit: `(unit, node, phase)`
    /// (the adiabatic rule: an input stands still while its clock ramps).
    pub fn gate_inputs(&self) -> Vec<(String, String, usize)> {
        let mut v = Vec::new();
        let mut add = |u: &str, ins: &[String], ph: usize| {
            for i in ins {
                for l in 0..2u8 {
                    v.push((u.to_string(), wire(polarity(i).0, l), ph % TICKS));
                }
            }
        };
        for s in &self.signals {
            let k = s.level.rem_euclid(TICKS as isize) as usize;
            if let Kind::Stage { fwd, rev, .. } = &s.kind {
                add(&s.name, fwd, k);
                add(&s.name, rev, k + 2);
            }
        }
        for ld in &self.loads {
            add(&load_out(&ld.from), std::slice::from_ref(&ld.from), ld.ph);
        }
        v
    }

    /// The ideal sources besides the clocks: the driven signals, the
    /// extras and the helper clamps over `cycles` cycles (the clamps one
    /// cycle further, so the last cycle's are periodic too).
    #[allow(clippy::type_complexity)]
    pub fn sources<'a>(
        &'a self,
        t: &'a Timing,
        cycles: usize,
    ) -> Vec<(String, Box<dyn Fn(f64) -> f64 + 'a>)> {
        let mut v: Vec<(String, Box<dyn Fn(f64) -> f64 + 'a>)> = Vec::new();
        for s in self.signals.iter().filter(|s| s.kind == Kind::Driven) {
            for l in 0..2u8 {
                v.push((
                    wire(&s.name, l),
                    Box::new(move |x| self.level_at(t, s, l, x)),
                ));
            }
        }
        for (name, w) in &self.extras {
            v.push((name.clone(), Box::new(move |x| w.at(t, x))));
        }
        let wave = |i: usize, y: f64| t.hat_at(i, y);
        for a in 0..TICKS {
            v.push((
                lal2::clamp(a),
                Box::new(move |x| lal2::clamp_at(t, a, cycles + 1, x, &wave)),
            ));
        }
        v
    }

    /// The `.nodeset` values at `t = 0`: every signal wire (with its wire's
    /// nodes in `built`), and each stage's gate outputs (a gate output
    /// follows its clock where its inputs give that wire, else 0).
    pub fn nodeset(&self, t: &Timing, built: &Built) -> Vec<(String, f64)> {
        let half = 0.5 * t.vdd;
        let at = |s: &Signal, l: u8| self.level_at(t, s, l, 0.0);
        let mut out = Vec::new();
        let up = |x: &str| -> Option<bool> {
            let (x, inv) = polarity(x);
            let s = self.get(x)?;
            match (at(s, 0) > half, at(s, 1) > half) {
                (false, true) => Some(!inv),
                (true, false) => Some(inv),
                _ => None,
            }
        };
        for s in &self.signals {
            for l in 0..2u8 {
                let v = at(s, l);
                let x = wire(&s.name, l);
                out.push((x.clone(), v));
                if let Some((_, ns)) = built.wire_nodes.iter().find(|w| w.0 == x) {
                    out.extend(ns.iter().map(|n| (n.clone(), v)));
                }
            }
            if let Kind::Stage {
                op,
                fwd,
                rev,
                gated,
            } = &s.kind
            {
                let k = s.level.rem_euclid(TICKS as isize) as usize;
                let clock = |side: usize, ph: usize| match gated {
                    Some(g) => self
                        .extras
                        .iter()
                        .find(|e| e.0 == g[side])
                        .map_or(0.0, |e| e.1.at(t, 0.0)),
                    None => t.hat_at(ph, 0.0),
                };
                for (side, ins, ph) in [(0, fwd, k), (1, rev, k + 2)] {
                    let x: Option<Vec<bool>> = ins.iter().map(|i| up(i)).collect();
                    for l in 0..2u8 {
                        let on = x.as_ref().is_some_and(|x| op.eval(x) == (l == 1));
                        let base = &internals(&s.name)[side];
                        out.push((wire(base, l), if on { clock(side, ph) } else { 0.0 }));
                    }
                }
            }
        }
        out
    }
}
