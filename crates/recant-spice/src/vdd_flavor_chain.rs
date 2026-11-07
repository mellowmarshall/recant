//! Series depth and fan-out of the 2LAL pass path (issue #16): a power
//! clock passed through `depth` T-gates in series into `fanout` downstream
//! buffers, and how much of it arrives, and when.
//!
//! **Deck.** The clock `φ̂_0` of [`Timing`] (trapezoid, two cycles, the
//! corner settle source of [`clocks::settle_source`]), `depth` 1-fin T-gates
//! of the bench's devices in series ([`Netlist::tg`]), each fully on (NMOS
//! gate at `Vdd`, PMOS gate at 0: in a 2LAL stage the gate wires are at
//! their levels before the clock moves), and at the end `fanout` ×
//! [`BUFFER_GATES`] 1-fin gates of load ([`crate::s2lal_load`]; no wire
//! capacitance, #17). The internal nodes carry only the devices' own
//! capacitance. Depth 2 is the AND's series pair; depth 3 a three-input
//! AND or an AND feeding an enable T-gate.
//!
//! **Measured, in the second cycle.** Amplitude loss: the larger of
//! `(Vdd − v_out)` at the end of the high plateau and `v_out` at the end of
//! the low plateau, as a fraction of `Vdd`. Phase lag: the time from the
//! clock's `Vdd/2` crossing to the output's, the larger of the rising and
//! the falling edge. The clock rail is checked at `Vdd` mid-plateau, since
//! ngspice can fail without an error.

use crate::clocks::{self, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Table};
use crate::s2lal_bench;
use crate::s2lal_checks::RAIL_TOL;
use crate::s2lal_gates::{Netlist, Rails};
use crate::s2lal_load::BUFFER_GATES;
use crate::s2lal_tran::{col, transient};

/// Series depths measured.
pub const DEPTHS: [usize; 3] = [1, 2, 3];

/// Fan-outs measured (downstream buffers).
pub const FANOUTS: [usize; 4] = [1, 2, 3, 4];

/// Cycles simulated (the first settles the nodes).
const CYCLES: usize = 2;

/// One chain configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chain {
    /// T-gates in series.
    pub depth: usize,
    /// Downstream buffers on the output.
    pub fanout: usize,
}

/// The measured arrival of the clock at the chain's end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrival {
    /// Amplitude loss, fraction of `Vdd`.
    pub loss: f64,
    /// Phase lag, seconds.
    pub lag: f64,
}

/// The chain node `j` (0 = the clock, `depth` = the output).
fn node(c: Chain, j: usize) -> String {
    match j {
        0 => clocks::hat(0),
        j if j == c.depth => "out".into(),
        j => format!("c{j}"),
    }
}

/// The deck body of chain `c` with the 1-fin devices `pair`, gate
/// capacitance `gate_cap` (F) and clocks `t`, and its netlist.
pub fn deck(pair: &Pair, gate_cap: f64, c: Chain, t: &Timing) -> (String, Netlist) {
    let knots = t.knots(CYCLES);
    let mut out = format!(
        "V{0} {0} 0 {1}\n",
        clocks::hat(0),
        clocks::pwl(&knots, |x| t.hat_at(0, x))
    );
    out += &clocks::settle_source(&knots);
    let on = Rails {
        hat: "vdd".into(),
        cup: "0".into(),
    };
    let mut n = Netlist::new(pair, false);
    for j in 0..c.depth {
        n.tg(&node(c, j), &node(c, j + 1), &on);
    }
    out += n.text();
    let load = (c.fanout * BUFFER_GATES) as f64 * gate_cap;
    out += &format!("Cout out 0 {load:e}\n");
    let ns: Vec<String> = (1..=c.depth)
        .map(|j| format!("v({})=0", node(c, j)))
        .collect();
    out += &format!(".nodeset {}\n", ns.join(" "));
    (out, n)
}

/// The first time after `from` at which `v` crosses `level` in the
/// direction `rising`, interpolated.
fn crossing(time: &[f64], v: &[f64], from: f64, level: f64, rising: bool) -> Option<f64> {
    (1..time.len()).find_map(|i| {
        let (a, b) = (v[i - 1] - level, v[i] - level);
        let crossed = if rising {
            a < 0.0 && b >= 0.0
        } else {
            a > 0.0 && b <= 0.0
        };
        (time[i] > from && crossed).then(|| time[i - 1] + (time[i] - time[i - 1]) * a / (a - b))
    })
}

/// [`Arrival`] from a waveform with `v(ph0)` and `v(out)` (see the module
/// notes).
pub fn measure(tab: &Table, t: &Timing) -> Result<Arrival, String> {
    let time = col(tab, "time")?;
    let clk = col(tab, &format!("v({})", clocks::hat(0)))?;
    let out = col(tab, "v(out)")?;
    let c0 = (CYCLES - 1) as f64 * t.cycle();
    let half = 4.0 * t.tick();
    let mid = energy::interp(time, clk, c0 + 0.5 * (t.ramp + half));
    if (mid - t.vdd).abs() > RAIL_TOL * t.vdd {
        return Err(format!(
            "clock at {mid} V mid-plateau, expected {} V",
            t.vdd
        ));
    }
    let high = t.vdd - energy::interp(time, out, c0 + half);
    let low = energy::interp(time, out, c0 + t.cycle());
    let loss = high.abs().max(low.abs()) / t.vdd;
    let mut lag: f64 = 0.0;
    for (from, rising) in [(c0, true), (c0 + half, false)] {
        let x = |v: &[f64]| crossing(time, v, from, 0.5 * t.vdd, rising);
        let (a, b) = (x(clk), x(out));
        let (Some(a), Some(b)) = (a, b) else {
            return Err(format!(
                "no Vdd/2 crossing after {from:e} s (rising {rising})"
            ));
        };
        lag = lag.max(b - a);
    }
    Ok(Arrival { loss, lag })
}

/// Run chain `c` at temperature `temp` °C.
pub fn run(
    tools: &Tools,
    pair: &Pair,
    gate_cap: f64,
    temp: f64,
    c: Chain,
    t: &Timing,
) -> Result<Arrival, String> {
    let (body, _) = deck(pair, gate_cap, c, t);
    let title = format!("2LAL chain depth {} fan-out {}", c.depth, c.fanout);
    let tstop = CYCLES as f64 * t.cycle();
    let vectors = [format!("v({})", clocks::hat(0)), "v(out)".to_string()];
    let tab = transient(
        tools,
        &title,
        temp,
        t.vdd,
        &body,
        tstop,
        s2lal_bench::tmax(t),
        &vectors,
    )?;
    measure(&tab, t)
}

/// The configurations measured: every depth at fan-out 1, then every
/// larger fan-out at depth 1.
pub fn configurations() -> Vec<Chain> {
    let mut v: Vec<Chain> = DEPTHS.map(|depth| Chain { depth, fanout: 1 }).to_vec();
    v.extend(
        FANOUTS[1..]
            .iter()
            .map(|&fanout| Chain { depth: 1, fanout }),
    );
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        }
    }

    #[test]
    fn chain_has_the_stated_depth_and_load() {
        let t = Timing::new(0.5, 1e-9);
        for c in configurations() {
            let (text, n) = deck(&pair(), 1e-16, c, &t);
            assert_eq!(n.transistors(), 2 * c.depth, "{c:?}");
            // the path runs from the clock to the output through every node
            let first = &n.devices()[0];
            assert_eq!((first[0].as_str(), first[1].as_str()), ("ph0", "vdd"));
            let last = &n.devices()[2 * c.depth - 1];
            assert_eq!((last[1].as_str(), last[2].as_str()), ("0", "out"));
            let load = (c.fanout * BUFFER_GATES) as f64 * 1e-16;
            assert!(text.contains(&format!("Cout out 0 {load:e}\n")), "{c:?}");
        }
        assert_eq!(configurations().len(), 6);
    }

    #[test]
    fn measures_loss_and_lag() {
        // the output is the clock delayed by 0.1 ns and 2% short at the top
        let t = Timing::new(0.5, 1e-9);
        let n = 4000;
        let end = CYCLES as f64 * t.cycle();
        let time: Vec<f64> = (0..=n).map(|k| k as f64 * end / n as f64).collect();
        let clk: Vec<f64> = time.iter().map(|&x| t.hat_at(0, x)).collect();
        let out: Vec<f64> = time
            .iter()
            .map(|&x| 0.98 * t.hat_at(0, x - 1e-10))
            .collect();
        let tab: Table = [
            ("time".to_string(), time),
            ("v(ph0)".to_string(), clk),
            ("v(out)".to_string(), out),
        ]
        .into_iter()
        .collect();
        let a = measure(&tab, &t).unwrap();
        assert!((a.loss - 0.02).abs() < 1e-9, "{a:?}");
        // a 2% short output reaches Vdd/2 a little later than the delay
        let extra = 0.5 / 0.98 * t.ramp - 0.5 * t.ramp;
        assert!((a.lag - (1e-10 + extra)).abs() < 2e-12, "{a:?}");
    }
}
