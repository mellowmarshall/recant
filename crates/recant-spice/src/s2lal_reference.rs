//! Reference cases for the S2LAL energy harness (issue #88): the series RC
//! that checks the integration against a closed form, and the conventional
//! CMOS inverter the cells are compared with.
//!
//! **RC check.** The phase-0 clock of [`crate::clocks`] drives a resistor
//! into a capacitor (no transistors). With the flat time long enough for
//! the capacitor to settle (20 τ), each ramp dissipates
//! [`energy::rc_ramp_loss`]; over one cycle (a rise and a fall) the source
//! delivers `½CV² + E` and gets back `½CV² − E`.
//!
//! **Harmonic RC check** (issue #269, [`rc_harmonic`]): the phase-0 clock
//! of a resonator bank ([`crate::harmonic`]) on the same RC, with the
//! bench's PWL sampling and step; the steady-state loss per cycle has the
//! closed form [`harmonic::rc_loss`].
//!
//! **Conventional CMOS.** An inverter of the same 1-fin devices drives a
//! load of a whole number of 1-fin gates ([`crate::s2lal_load`]; fan-out 1
//! is 2 gates, one inverter's NMOS and PMOS) from the constant supply; its
//! input is a square wave with [`CMOS_EDGE`] edges, one output rise and one
//! fall per period (activity `α` = 1). Energy per cycle is the net from the
//! supply and the input source, measured with the same harness (with
//! [`clocks::settle_source`] after each edge); the analytic reference is
//! `α C_L V²`. [`Cmos::at_activity`] scales the switching part to another
//! activity (`α` = 1/4 for random data).

use crate::clocks::{self, Shape, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Flow};
use crate::harmonic::{self, Bank};
use crate::s2lal_bench;
use crate::s2lal_tran::{self, col};

/// Input edge time of the conventional inverter, seconds.
pub const CMOS_EDGE: f64 = 10e-12;

/// Flat time of the RC check in units of `τ`.
pub const RC_SETTLE: f64 = 20.0;

/// The RC check deck body at `vdd`, `r` (Ω), `c` (F) and `ramp` (s).
pub fn rc_body(vdd: f64, r: f64, c: f64, ramp: f64) -> String {
    let t = Timing {
        vdd,
        ramp,
        flat: RC_SETTLE * r * c,
        shape: Shape::Trapezoid,
    };
    let knots = t.knots(2);
    format!(
        "Vph0 ph0 0 {}\nR1 ph0 x {r:e}\nC1 x 0 {c:e}\n{}",
        clocks::pwl(&knots, |x| t.hat_at(0, x)),
        clocks::settle_source(&knots)
    )
}

/// The RC check at `ramp`: `(measured flow over one cycle, closed-form loss
/// per ramp)`, joules.
pub fn rc(tools: &Tools, vdd: f64, r: f64, c: f64, ramp: f64) -> Result<(Flow, f64), String> {
    let tau = r * c;
    let t = Timing {
        vdd,
        ramp,
        flat: RC_SETTLE * tau,
        shape: Shape::Trapezoid,
    };
    let body = rc_body(vdd, r, c, ramp);
    let vectors = ["v(ph0)", "i(vph0)", "v(x)"].map(String::from);
    let tab = s2lal_tran::transient(
        tools,
        &format!("RC check, ramp {ramp:e} s"),
        25.0,
        vdd,
        &body,
        2.0 * t.cycle(),
        ramp.max(tau) / s2lal_bench::STEPS_PER_RAMP,
        &vectors,
    )?;
    let f = s2lal_tran::source_flow(&tab, "vph0", "ph0", t.cycle(), 2.0 * t.cycle())?;
    Ok((f, energy::rc_ramp_loss(c, vdd, tau, ramp)))
}

/// The harmonic RC check at `ramp` (cycle = 8 ticks of [`Timing::new`]):
/// `(measured flow over the third cycle, closed-form loss per cycle)`,
/// joules.
pub fn rc_harmonic(
    tools: &Tools,
    vdd: f64,
    r: f64,
    c: f64,
    ramp: f64,
    bank: &Bank,
) -> Result<(Flow, f64), String> {
    let t = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(*bank));
    let body = format!(
        "Vph0 ph0 0 {}\nR1 ph0 x {r:e}\nC1 x 0 {c:e}\n",
        clocks::pwl(&t.knots(3), |x| t.hat_at(0, x)),
    );
    let vectors = ["v(ph0)", "i(vph0)", "v(x)"].map(String::from);
    let tab = s2lal_tran::transient(
        tools,
        &format!("harmonic RC check, ramp {ramp:e} s"),
        25.0,
        vdd,
        &body,
        3.0 * t.cycle(),
        s2lal_bench::tmax(&t),
        &vectors,
    )?;
    let f = s2lal_tran::source_flow(&tab, "vph0", "ph0", 2.0 * t.cycle(), 3.0 * t.cycle())?;
    let rc = t.ramp / t.cycle();
    Ok((f, harmonic::rc_loss(bank, rc, t.cycle(), vdd, r, c)))
}

/// The activity of random data (output `0 → 1` transitions per operation)
/// of the conventional baseline "CMOS FO1, α = ¼".
pub const RANDOM_ALPHA: f64 = 0.25;

/// One conventional inverter run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cmos {
    /// Net energy per cycle (supply and input source), joules.
    pub per_cycle: f64,
    /// The supply's share, joules per cycle.
    pub supply: f64,
    /// Worst output deviation from its level, fraction of `Vdd`.
    pub swing_error: f64,
}

impl Cmos {
    /// Energy per operation at activity `alpha` (output `0 → 1` transitions
    /// per operation) for a cycle of `cycle` seconds with leakage power
    /// `p_leak` (W): `α (E_cycle − P T) + P T`, joules.
    pub fn at_activity(&self, alpha: f64, cycle: f64, p_leak: f64) -> f64 {
        let leak = p_leak * cycle;
        alpha * (self.per_cycle - leak) + leak
    }
}

/// The conventional inverter deck body for `p` at `vdd`, load `load` (F),
/// and input period `period` (s).
pub fn cmos_body(p: &Pair, vdd: f64, load: f64, period: f64) -> String {
    let (e, half) = (CMOS_EDGE, period / 2.0);
    let mut pts = Vec::new();
    for k in 0..3 {
        let t0 = k as f64 * period;
        pts.extend([
            (t0, 0.0),
            (t0 + e, vdd),
            (t0 + half, vdd),
            (t0 + half + e, 0.0),
        ]);
    }
    pts.push((3.0 * period, 0.0));
    let pwl: Vec<String> = pts.iter().map(|(t, v)| format!("{t:.6e} {v}")).collect();
    let corners: Vec<f64> = pts.iter().map(|p| p.0).collect();
    format!(
        "Vin a 0 PWL({})\n{}{}{}Cy y 0 {load:e}\n.nodeset v(y)={vdd}\n",
        pwl.join(" "),
        clocks::settle_source(&corners),
        p.nmos.instance("0", "y", "a", "0", "0"),
        p.pmos.instance("1", "y", "a", "vdd", "vdd"),
    )
}

/// The conventional inverter of the devices `p` at `vdd`, `temp` °C, load
/// `load` (F), input period `period` (s): warm-up one period, measure two.
pub fn cmos(
    tools: &Tools,
    p: &Pair,
    temp: f64,
    vdd: f64,
    load: f64,
    period: f64,
) -> Result<Cmos, String> {
    let body = cmos_body(p, vdd, load, period);
    let vectors = ["v(vdd)", "i(vdd)", "v(a)", "i(vin)", "v(y)"].map(String::from);
    let tmax = (CMOS_EDGE / 10.0).max(period / 4000.0);
    let tab = s2lal_tran::transient(
        tools,
        "conventional inverter",
        temp,
        vdd,
        &body,
        3.0 * period,
        tmax,
        &vectors,
    )?;
    let (t0, t1) = (period, 3.0 * period);
    let supply = s2lal_tran::source_flow(&tab, "vdd", "vdd", t0, t1)?;
    let input = s2lal_tran::source_flow(&tab, "vin", "a", t0, t1)?;
    let (time, y) = (col(&tab, "time")?, col(&tab, "v(y)")?);
    let mut swing_error: f64 = 0.0;
    for k in 1..3 {
        let t = k as f64 * period;
        let lo = energy::interp(time, y, t + 0.45 * period) / vdd;
        let hi = 1.0 - energy::interp(time, y, t + 0.95 * period) / vdd;
        swing_error = swing_error.max(lo.abs()).max(hi.abs());
    }
    Ok(Cmos {
        per_cycle: (supply.net() + input.net()) / 2.0,
        supply: supply.net() / 2.0,
        swing_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_scaling() {
        let c = Cmos {
            per_cycle: 100.0,
            supply: 100.0,
            swing_error: 0.0,
        };
        assert_eq!(c.at_activity(1.0, 2.0, 5.0), 100.0);
        assert_eq!(c.at_activity(0.25, 2.0, 5.0), 0.25 * 90.0 + 10.0);
    }
}
