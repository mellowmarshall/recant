//! Leakage power of the S2LAL cells measured at DC (issue #88).
//!
//! S2LAL is fully static and, driven adiabatically, quasi-static: at every
//! instant every node is tied to a reference, so the circuit with its
//! sources frozen at their values at that instant has a well-defined
//! operating point, and the power the sources deliver there is the leakage
//! (subthreshold, gate and junction) of that state. [`cell`] solves the
//! operating point at the plateau of every tick and at [`RAMP_SAMPLES`]
//! midpoints of every ramp, of every cycle of the input pattern (all
//! combinations), and takes the time average (plateau and ramp weights in
//! proportion to their durations, for the sweep's flat fraction); the
//! leakage energy of one operation is this mean power times the cycle time.
//! This measures the energy-vs-ramp floor independently of the transient
//! fit; it is the slow-ramp limit, where the transient's dynamic part
//! vanishes. (Sampling the plateaus alone overstates it by about 10%: the
//! devices leak less in the intermediate states of a ramp.) Each operating
//! point also checks the outputs against their expected quasi-static values
//! ([`s2lal_checks::expected_outputs`]), within [`SWING_TOL`].

use crate::clocks::{self, TICKS, Timing};
use crate::deck::Tools;
use crate::devices::{self, Pair};
use crate::ngspice;
use crate::s2lal::{self, Cell};
use crate::s2lal_bench::{SWING_TOL, Setup};
use crate::s2lal_checks;
use crate::s2lal_gates::Netlist;

/// Ramp of the reference timing used to place the samples, seconds (the
/// operating points do not depend on it; the weights depend only on the
/// flat fraction).
const RAMP: f64 = 1e-9;

/// Midpoint samples per ramp.
pub const RAMP_SAMPLES: usize = 4;

/// The measured leakage of one cell at one supply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leak {
    /// Time-averaged power over the cycle, watts.
    pub power: f64,
    /// Smallest and largest state power, watts.
    pub range: (f64, f64),
    /// Operating points solved.
    pub states: usize,
}

impl Leak {
    /// Leakage energy of one cycle of length `cycle` seconds, joules.
    pub fn per_cycle(&self, cycle: f64) -> f64 {
        self.power * cycle
    }
}

/// Nodes and their voltages.
type Levels = Vec<(String, f64)>;

/// The DC deck of `cell` with the sources at their levels at time `x` of
/// a run with clocks `t`.
fn deck(tools: &Tools, s: &Setup, cell: Cell, t: &Timing, x: f64) -> (String, Levels, Levels) {
    let fam = s.family;
    let pat = s2lal::pattern(cell, false);
    let cycles = 2 * pat.len();
    let mut srcs: Levels = (0..TICKS)
        .map(|i| (clocks::hat(i), t.hat_at(i, x)))
        .collect();
    srcs.extend(s2lal_checks::input_levels(fam, cell, t, &pat, cycles, x));
    let outs = s2lal_checks::expected_outputs(fam, cell, t, &pat, cycles, x);
    let mut n = Netlist::new(&s.pair, false).of_family(fam);
    cell.build(&mut n);
    let mut text = devices::header(
        tools,
        &format!("{} {} leakage", fam.name(), cell.name()),
        s.temp,
        t.vdd,
    );
    for (node, v) in &srcs {
        text += &format!("V{node} {node} 0 {v}\n");
    }
    text += n.text();
    let nodeset: Vec<String> = outs.iter().map(|(x, v)| format!("v({x})={v}")).collect();
    text += &format!(".nodeset {}\n", nodeset.join(" "));
    let mut ctl = String::from("op\nlet ivdd = i(vdd)\nprint ivdd\n");
    for (node, _) in &srcs {
        ctl += &format!("let i{node} = i(v{node})\nprint i{node}\n");
    }
    for (node, _) in &outs {
        ctl += &format!("let o{node} = v({node})\nprint o{node}\n");
    }
    text += &devices::control(tools, &ctl);
    (text, srcs, outs)
}

/// The portable DC leakage specification for `cell` on `s` at `vdd`: the
/// stripped reference operating-point deck at the first measurement sample
/// plus the sampling parameters (`RAMP`, [`RAMP_SAMPLES`], [`SWING_TOL`],
/// and pattern length).
pub fn key_deck(tools: &Tools, s: &Setup, cell: Cell, vdd: f64) -> String {
    let t = Timing::new(vdd, RAMP);
    let n = s2lal::pattern(cell, false).len();
    let x = n as f64 * t.cycle() + 0.5 / RAMP_SAMPLES as f64 * t.ramp;
    let (text, _, _) = deck(tools, s, cell, &t, x);
    format!(
        "{}\n* ramp={RAMP:e} samples={RAMP_SAMPLES} swing_tol={SWING_TOL:e} pat={n}",
        crate::bank_trap_feol::portable_deck(&text)
    )
}

/// Measure the leakage of `cell` at supply `vdd` (see the module notes).
pub fn cell(tools: &Tools, s: &Setup, cell: Cell, vdd: f64) -> Result<Leak, String> {
    let t = Timing::new(vdd, RAMP);
    let n = s2lal::pattern(cell, false).len();
    let (mut sum, mut wsum, mut lo, mut hi, mut states) = (0.0, 0.0, f64::INFINITY, 0.0f64, 0);
    // (offset within the tick, weight): ramp midpoints, then the plateau
    let mut at: Vec<(f64, f64)> = (0..RAMP_SAMPLES)
        .map(|j| {
            (
                (j as f64 + 0.5) / RAMP_SAMPLES as f64 * t.ramp,
                t.ramp / RAMP_SAMPLES as f64,
            )
        })
        .collect();
    at.push((t.ramp + 0.5 * t.flat, t.flat));
    for c in n..2 * n {
        for k in 0..TICKS {
            for &(dx, w) in &at {
                let x = c as f64 * t.cycle() + k as f64 * t.tick() + dx;
                let (text, srcs, outs) = deck(tools, s, cell, &t, x);
                let out = ngspice::run(&tools.ngspice, &tools.lib_dir, &text)
                    .map_err(|e| e.to_string())?;
                let v = ngspice::values(&out);
                let get = |key: &str| {
                    v.get(key).copied().ok_or(format!(
                        "{}: no {key} at tick {k} of cycle {c}:\n{out}",
                        cell.name()
                    ))
                };
                let mut p = -vdd * get("ivdd")?;
                for (node, level) in &srcs {
                    p -= level * get(&format!("i{node}"))?;
                }
                for (node, want) in &outs {
                    let got = get(&format!("o{node}"))?;
                    if (got - want).abs() > SWING_TOL * vdd {
                        return Err(format!(
                            "{} leakage: {node} = {got} V, expected {want} V at tick {k} of cycle {c}",
                            cell.name()
                        ));
                    }
                }
                if !(p.is_finite() && p > 0.0) {
                    return Err(format!(
                        "{} leakage: power {p} W at tick {k} of cycle {c}",
                        cell.name()
                    ));
                }
                (sum, wsum) = (sum + w * p, wsum + w);
                (lo, hi, states) = (lo.min(p), hi.max(p), states + 1);
            }
        }
    }
    Ok(Leak {
        power: sum / wsum,
        range: (lo, hi),
        states,
    })
}

/// The conventional inverter's leakage power (W): the mean of its two input
/// states ([`devices::run_inverter_leakage`]).
pub fn inverter(tools: &Tools, p: &Pair, temp: f64, vdd: f64) -> Result<f64, String> {
    let lo = devices::run_inverter_leakage(tools, p, temp, vdd, false)?;
    let hi = devices::run_inverter_leakage(tools, p, temp, vdd, true)?;
    Ok(0.5 * (lo + hi) * 1e-12)
}
