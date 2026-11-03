//! The measurement of a power-clock generator run (issue #105): energies
//! per cycle of the window, the rails' flatness and transition times, and
//! for the flying inductor the time of its current's zero and the energy
//! its series resistance and its transfer gate dissipate (from the inductor
//! current; the rest of the supply's net is the clamps' refill and
//! leakage). The definitions are in [`crate::clockgen_run`].

use crate::clockgen::{GDD, Gate, Generator, Inductor, Net};
use crate::clockgen_cell::{MAIN, sense, x_node};
use crate::clockgen_wave;
use crate::clocks::Timing;
use crate::energy::{self, Table};
use crate::s2lal_tran::{col, source_flow};

/// One gate's pulses: its fins, whether it is a PMOS, pulses per cycle.
pub type Pulse = (u32, bool, f64);

/// The fixed numbers of [`GenRun::numbers`] before the gates'.
const FIXED: usize = 12;

/// A generator run's measurement (see the module notes; energies per cycle).
#[derive(Debug, Clone, PartialEq)]
pub struct GenRun {
    /// Energy delivered into the loads, joules per cycle.
    pub circulated: f64,
    /// The loads' net, joules per cycle.
    pub load_net: f64,
    /// The generator supply's net, joules per cycle.
    pub supply: f64,
    /// The ideal gate sources' net, joules per cycle.
    pub gate_ideal: f64,
    /// Gain of the tanks' stored energy, joules per cycle.
    pub tanks: f64,
    /// Largest deviation of a rail from its level during its holds, volts.
    pub hold_dev: f64,
    /// RMS deviation of the worse rail from its level in the ticks in which
    /// the inputs of the cells it clocks move
    /// ([`clockgen_wave::input_rms`]), volts.
    pub input_rms: f64,
    /// Largest deviation of a rail from its level when the clamps turn on
    /// (flying inductor; `NaN` otherwise), volts.
    pub residual: f64,
    /// Mean 10–90% time of the swaps, seconds.
    pub ramp: f64,
    /// Mean time from a swap's start to the inductor current's first zero
    /// (`NaN` if none, or no inductor), seconds.
    pub i_zero: f64,
    /// Energy dissipated in the inductor's series resistance (flying
    /// inductor; `NaN` otherwise), joules per cycle.
    pub r_loss: f64,
    /// Energy dissipated in the transfer gate's channel (flying inductor;
    /// `NaN` otherwise), joules per cycle.
    pub switch_loss: f64,
    /// Per gate: fins, PMOS, pulses per cycle.
    pub pulses: Vec<Pulse>,
}

impl GenRun {
    /// The loss per cycle with gate drive energy `gate` per cycle, joules.
    pub fn loss(&self, gate: f64) -> f64 {
        self.supply - self.tanks - self.load_net + gate
    }

    /// The efficiency with gate drive energy `gate` per cycle.
    pub fn eta(&self, gate: f64) -> f64 {
        1.0 - self.loss(gate) / self.circulated
    }

    /// As numbers (for the cache).
    pub fn numbers(&self) -> Vec<f64> {
        let mut v = vec![
            self.circulated,
            self.load_net,
            self.supply,
            self.gate_ideal,
            self.tanks,
            self.hold_dev,
            self.input_rms,
            self.residual,
            self.ramp,
            self.i_zero,
            self.r_loss,
            self.switch_loss,
        ];
        for &(f, p, n) in &self.pulses {
            v.extend([f as f64, if p { 1.0 } else { 0.0 }, n]);
        }
        v
    }

    /// From [`GenRun::numbers`].
    pub fn from_numbers(v: &[f64]) -> Result<GenRun, String> {
        if v.len() < FIXED || !(v.len() - FIXED).is_multiple_of(3) {
            return Err(format!("generator run: {} numbers", v.len()));
        }
        Ok(GenRun {
            circulated: v[0],
            load_net: v[1],
            supply: v[2],
            gate_ideal: v[3],
            tanks: v[4],
            hold_dev: v[5],
            input_rms: v[6],
            residual: v[7],
            ramp: v[8],
            i_zero: v[9],
            r_loss: v[10],
            switch_loss: v[11],
            pulses: v[FIXED..]
                .chunks(3)
                .map(|c| (c[0] as u32, c[1] != 0.0, c[2]))
                .collect(),
        })
    }
}

/// The first zero of `i` after `from` and before `to`.
pub fn first_zero(time: &[f64], i: &[f64], from: f64, to: f64) -> Option<f64> {
    let lo = time.partition_point(|&x| x < from).max(1);
    let hi = time.partition_point(|&x| x <= to);
    (lo..hi).find_map(|k| {
        let (a, b) = (i[k - 1], i[k]);
        ((a < 0.0) != (b < 0.0)).then(|| time[k - 1] + (time[k] - time[k - 1]) * a / (a - b))
    })
}

/// The gate sources `gates` over `[t0, t1]` (whole periods of `cycles`):
/// their net energy per cycle and, per gate, its fins, whether it is a
/// PMOS, and its pulses per cycle (turn-ons in the window).
pub fn gate_flows(
    tab: &Table,
    gates: &[Gate],
    t0: f64,
    t1: f64,
    cycles: f64,
) -> Result<(f64, Vec<Pulse>), String> {
    let mut net = 0.0;
    let mut pulses = Vec::new();
    for g in gates {
        net += source_flow(tab, &g.source, &g.node, t0, t1)?.net() / cycles;
        let n = g.on.iter().filter(|(s, _)| *s >= t0 && *s < t1).count() as f64;
        pulses.push((g.fins, g.pmos, n / cycles));
    }
    Ok((net, pulses))
}

/// Measure a generator run over `[t0, t1]` (whole periods); `ind` is the
/// flying inductor, if it is one. `circulated` and `load_net` are left 0.
pub fn measure(
    tab: &Table,
    t: &Timing,
    net: &Net,
    rails: [&str; 2],
    t0: f64,
    t1: f64,
    ind: Option<&Inductor>,
) -> Result<GenRun, String> {
    let t_on = ind.map(|g| g.t_on);
    let cycles = ((t1 - t0) / t.cycle()).round();
    let time = col(tab, "time")?;
    let supply = source_flow(tab, "vgdd", GDD, t0, t1)?.net() / cycles;
    let (gate_ideal, pulses) = gate_flows(tab, &net.gates, t0, t1, cycles)?;
    let mut tanks = 0.0;
    for (node, c) in &net.tanks {
        let v = col(tab, &format!("v({node})"))?;
        let (a, b) = (energy::interp(time, v, t0), energy::interp(time, v, t1));
        tanks += 0.5 * c * (b * b - a * a) / cycles;
    }
    let p = net.phase;
    let (rise, fall) = crate::clockgen::swaps(t, p, (t1 / t.cycle()).round() as usize);
    let starts: Vec<f64> = rise
        .iter()
        .chain(&fall)
        .copied()
        .filter(|&s| s >= t0 && s < t1)
        .collect();
    let (va, vb) = (
        col(tab, &format!("v({})", rails[0]))?,
        col(tab, &format!("v({})", rails[1]))?,
    );
    let input_rms = clockgen_wave::input_rms(t, p, p, time, va, t0, t1)
        .max(clockgen_wave::input_rms(t, p, p + 4, time, vb, t0, t1));
    let hold_dev = clockgen_wave::hold_deviation(t, p, time, va, t0, t1)
        .max(clockgen_wave::hold_deviation(t, p + 4, time, vb, t0, t1));
    let mut ramps = Vec::new();
    let mut residual = f64::NAN;
    for &s in &starts {
        ramps.extend(clockgen_wave::ramp_time(time, va, s, t.tick(), t.vdd));
        if let Some(d) = t_on {
            let x = s + d;
            let (ya, yb) = (energy::interp(time, va, x), energy::interp(time, vb, x));
            let (wa, wb) = if ya > 0.5 * t.vdd {
                (t.vdd, 0.0)
            } else {
                (0.0, t.vdd)
            };
            let r = (ya - wa).abs().max((yb - wb).abs());
            residual = if residual.is_nan() {
                r
            } else {
                residual.max(r)
            };
        }
    }
    let mean = |v: &[f64]| {
        if v.is_empty() {
            f64::NAN
        } else {
            v.iter().sum::<f64>() / v.len() as f64
        }
    };
    let i_zero = match tab.get(&sense(MAIN)) {
        Some(i) => {
            let z: Vec<f64> = starts
                .iter()
                .filter_map(|&s| {
                    first_zero(time, i, s + 0.25 * t.ramp, s + t.tick()).map(|x| x - s)
                })
                .collect();
            if z.len() == starts.len() {
                mean(&z)
            } else {
                f64::NAN
            }
        }
        None => f64::NAN,
    };
    let (mut r_loss, mut switch_loss) = (f64::NAN, f64::NAN);
    if let (Some(g), Some(i)) = (ind, tab.get(&sense(MAIN))) {
        r_loss = g.r(t.ramp) * energy::integrate(time, i, i, 1.0, t0, t1).net() / cycles;
        let vx = col(tab, &format!("v({})", x_node(MAIN)))?;
        let drop: Vec<f64> = vx.iter().zip(vb).map(|(x, y)| x - y).collect();
        switch_loss = energy::integrate(time, &drop, i, 1.0, t0, t1).net() / cycles;
    }
    Ok(GenRun {
        circulated: 0.0,
        load_net: 0.0,
        supply,
        gate_ideal,
        tanks,
        hold_dev,
        input_rms,
        residual,
        ramp: mean(&ramps),
        i_zero,
        r_loss,
        switch_loss,
        pulses,
    })
}

/// The flying inductor of `generator`, if it is one.
pub fn inductor(generator: &Generator) -> Option<&Inductor> {
    match generator {
        Generator::Inductor(g) => Some(g),
        Generator::Stepwise(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip() {
        let r = GenRun {
            circulated: 1e-11,
            load_net: 1e-15,
            supply: 2e-12,
            gate_ideal: 1e-14,
            tanks: -1e-16,
            hold_dev: 1e-4,
            input_rms: 2e-5,
            residual: f64::NAN,
            ramp: 8e-10,
            i_zero: 1.01e-9,
            r_loss: 3e-13,
            switch_loss: f64::NAN,
            pulses: vec![(1000, true, 2.0), (300, false, 1.0)],
        };
        let back = GenRun::from_numbers(&r.numbers()).expect("parse");
        assert_eq!(back.pulses, r.pulses);
        assert!(back.residual.is_nan() && back.i_zero == r.i_zero && back.r_loss == r.r_loss);
        assert!((r.loss(1e-13) - (2e-12 + 1e-16 - 1e-15 + 1e-13)).abs() < 1e-27);
        assert!((r.eta(0.0) - (1.0 - r.loss(0.0) / 1e-11)).abs() < 1e-15);
        assert!(GenRun::from_numbers(&[1.0; 10]).is_err());
        assert!(GenRun::from_numbers(&[1.0; 14]).is_err());
    }

    #[test]
    fn zeros() {
        let time = [0.0, 1.0, 2.0, 3.0];
        assert_eq!(
            first_zero(&time, &[-1.0, -1.0, 1.0, 1.0], 0.5, 3.0),
            Some(1.5)
        );
        assert_eq!(first_zero(&time, &[1.0, 1.0, 1.0, 1.0], 0.0, 3.0), None);
    }
}
