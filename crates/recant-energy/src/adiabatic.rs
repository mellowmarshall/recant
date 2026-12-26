#![doc = r#"Opt-in data-path sensitivity analysis for a profiled kernel.

This is an analytical model `[I]`, independent of the stage-2 calibration gate.
Each forward or uncompute word drives one loaded stage per bit. An active
2LAL symbol pulses one of two rails. An active S2LAL symbol pulses a
complementary pair out of four. All physical rails leak. The comparison
assumes valid symbols every cycle and excludes idle time, clock generation,
memory, control and I/O. Use separate rail parameters for different loads.

For linear ramps, each switched rail dissipates `2 RC / T_ramp · C V²`.
Both families use the eight-phase trapezoid of the cell benches, with
0.8 tick per transition. For frequency f the program costs
`A f + B / f + N_burn E_CMOS`. The minimum and both CMOS crossings are
analytical extrapolations. The RC approximation requires ramps much longer
than RC and does not establish physically attainable clock rates."#]

use crate::{Estimate, WORD_BITS};
use recant_sim::presets::ASAP7;
use recant_sim::presets_asap7::INVX1_LEAKAGE_W;
use recant_sim::presets_tgate::{STAGE_LOAD_F, WIRE_MEDIAN_F};
use recant_sim::ramp::{XI_LINEAR, resistive_loss_per_cycle_j};

const RAMP_FRACTION: f64 = 0.8 / 8.0;

#[doc = "Active-symbol encoding, following the 2LAL and S2LAL cell benches."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    #[doc = "Dual rail, one pulse per bit."]
    Lal2,
    #[doc = "Quad rail, two complementary pulses per bit."]
    S2lal,
}

#[doc = "Effective loaded rail and leakage inputs in SI units."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    #[doc = "Effective resistance including the wire contribution to RC, in ohms."]
    pub resistance_ohm: f64,
    #[doc = "Load per rail in farads."]
    pub capacitance_f: f64,
    #[doc = "Voltage swing in volts."]
    pub vdd_v: f64,
    #[doc = "Static dissipation per physical rail in watts."]
    pub leakage_w: f64,
}

#[doc = "Strictly monotone clock samples in either direction."]
#[derive(Clone, Copy, Debug)]
pub enum Clock<'a> {
    #[doc = "Full clock cycles per second."]
    Hertz(&'a [f64]),
    #[doc = "Duration of one linear transition in seconds."]
    RampSeconds(&'a [f64]),
}

#[doc = "Data-path energy over one complete profile, at one clock."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    #[doc = "Clock frequency in hertz."]
    pub hz: f64,
    #[doc = "Transition time in seconds."]
    pub ramp_s: f64,
    #[doc = "Channel dissipation over charge and recovery, in joules."]
    pub switching_j: f64,
    #[doc = "Leakage over the reversible steps, in joules."]
    pub leakage_j: f64,
    #[doc = "Recovered fraction of switched CV², excluding leakage and burn, floored at zero."]
    pub recovery_efficiency: f64,
    #[doc = "Switched energy recovered in joules."]
    pub recovered_j: f64,
    #[doc = "Switching, leakage and irreversible burn energy in joules."]
    pub total_j: f64,
    #[doc = "Total energy divided by the irreversible CMOS reference."]
    pub ratio: f64,
}

#[doc = "Frequencies at which the model equals the CMOS reference."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crossover {
    #[doc = "All positive frequencies cost more than CMOS."]
    Never,
    #[doc = "Only the minimum touches CMOS, at this frequency in hertz."]
    Tangent(f64),
    #[doc = "The model beats CMOS between the two bounds."]
    Band {
        #[doc = "Leakage-side crossing in hertz, or zero if leakage is absent."]
        low_hz: f64,
        #[doc = "Switching-side crossing in hertz."]
        high_hz: f64,
    },
}

#[doc = "Analytical limits and samples in caller order for one logic family."]
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    #[doc = "Logic family evaluated."]
    pub family: Family,
    #[doc = "Irreversible reference in joules, using the profile's CMOS count."]
    pub cmos_j: f64,
    #[doc = "Frequency-independent floor in joules, one CMOS operation per burned word."]
    pub burn_j: f64,
    #[doc = "Frequency minimizing total energy, absent for zero leakage."]
    pub minimum_hz: Option<f64>,
    #[doc = "CMOS parity, independent of the sample grid."]
    pub crossover: Crossover,
    #[doc = "One energy breakdown per requested clock."]
    pub points: Vec<Point>,
}

fn positive(value: f64, name: &str) -> Result<f64, String> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(format!("{name} must be finite and positive"))
    }
}

fn count(profile: &Estimate, class: &str) -> Result<u64, String> {
    let mut values = profile.counts.iter().filter(|(name, _)| name == class);
    match (values.next(), values.next()) {
        (Some((_, n)), None) => Ok(*n),
        _ => Err(format!("expected one count for {class}")),
    }
}

impl Calibration {
    #[doc = "ASAP7 LVT TT low-R, median-wire proxy `[I]`. Uses the simulated loaded"]
    #[doc = "time constant and one Liberty inverter's leakage per rail for either family."]
    pub fn asap7() -> Self {
        let capacitance_f = STAGE_LOAD_F + WIRE_MEDIAN_F;
        let (tau, _) = ASAP7
            .tau_stage_s()
            .expect("ASAP7 has device and wire terms");
        Self {
            resistance_ohm: tau / capacitance_f,
            capacitance_f,
            vdd_v: ASAP7.vdd_nominal_v,
            leakage_w: INVX1_LEAKAGE_W,
        }
    }

    #[doc = "Sweep the forward, uncompute and burn counts of a standard [Estimate]."]
    #[doc = "Supply the energy in joules of one irreversible reference operation."]
    #[doc = "Requires at least one reversible step, a positive CMOS count and a nonempty"]
    #[doc = "monotone clock grid. Identical per-rail loads give equal recovery fractions"]
    #[doc = "but different switched and recovered energies for the two families."]
    pub fn sweep(
        &self,
        family: Family,
        profile: &Estimate,
        cmos_j_per_op: f64,
        clock: Clock<'_>,
    ) -> Result<Sweep, String> {
        positive(self.resistance_ohm, "resistance")?;
        positive(self.capacitance_f, "capacitance")?;
        positive(self.vdd_v, "supply")?;
        positive(cmos_j_per_op, "CMOS energy per operation")?;
        if !self.leakage_w.is_finite() || self.leakage_w < 0.0 {
            return Err("leakage must be finite and non-negative".into());
        }
        let steps = count(profile, "forward")? as f64 + count(profile, "uncompute")? as f64;
        positive(steps, "reversible data step count")?;
        let active = steps
            * WORD_BITS as f64
            * match family {
                Family::Lal2 => 1.0,
                Family::S2lal => 2.0,
            };
        let swing_j = positive(
            active * self.capacitance_f * self.vdd_v.powi(2),
            "swing energy",
        )?;
        let loss_at_one_hz = resistive_loss_per_cycle_j(
            XI_LINEAR,
            self.resistance_ohm,
            self.capacitance_f,
            RAMP_FRACTION,
            self.vdd_v,
        );
        let a = positive(active * loss_at_one_hz, "switching coefficient")?;
        let b = 2.0 * active * self.leakage_w;
        let cmos_j = positive(profile.n_cmos as f64 * cmos_j_per_op, "CMOS reference")?;
        let burn_j = count(profile, "burn")? as f64 * cmos_j_per_op;
        let minimum_hz = if b == 0.0 {
            None
        } else {
            Some(positive(b.sqrt() / a.sqrt(), "minimum frequency")?)
        };
        let crossover = crossover(a, b, cmos_j - burn_j, minimum_hz)?;
        let samples = match clock {
            Clock::Hertz(xs) | Clock::RampSeconds(xs) => xs,
        };
        if samples.is_empty()
            || !(samples.windows(2).all(|w| w[0] < w[1]) || samples.windows(2).all(|w| w[0] > w[1]))
        {
            return Err("expected a non-empty, strictly monotone clock sweep".into());
        }
        let mut points = Vec::with_capacity(samples.len());
        for &sample in samples {
            positive(sample, "clock sample")?;
            let inverse = positive(RAMP_FRACTION / sample, "reciprocal clock sample")?;
            let (hz, ramp_s) = match clock {
                Clock::Hertz(_) => (sample, inverse),
                Clock::RampSeconds(_) => (inverse, sample),
            };
            let switching_j = positive(a * hz, "switching energy")?;
            let leakage_j = b / hz;
            let total_j = positive(switching_j + leakage_j + burn_j, "total energy")?;
            let recovered_j = (swing_j - switching_j).max(0.0);
            points.push(Point {
                hz,
                ramp_s,
                switching_j,
                leakage_j,
                recovery_efficiency: recovered_j / swing_j,
                recovered_j,
                total_j,
                ratio: positive(total_j / cmos_j, "CMOS ratio")?,
            });
        }
        Ok(Sweep {
            family,
            cmos_j,
            burn_j,
            minimum_hz,
            crossover,
            points,
        })
    }
}

#[doc = "Solve A f² − budget f + B = 0. Obtain the smaller root by division"]
#[doc = "to avoid subtracting nearly equal numbers at low leakage."]
fn crossover(a: f64, b: f64, budget: f64, minimum_hz: Option<f64>) -> Result<Crossover, String> {
    let minimum_j = 2.0 * a.sqrt() * b.sqrt();
    if budget <= 0.0 || budget < minimum_j {
        return Ok(Crossover::Never);
    }
    if budget == minimum_j {
        return Ok(Crossover::Tangent(minimum_hz.expect("positive leakage")));
    }
    let discriminant = (1.0 - (minimum_j / budget).powi(2)).sqrt();
    let q = budget * (0.5 + 0.5 * discriminant);
    let low_hz = if b == 0.0 {
        0.0
    } else {
        positive(b / q, "lower crossover")?
    };
    let high_hz = positive(q / a, "upper crossover")?;
    Ok(Crossover::Band { low_hz, high_hz })
}
