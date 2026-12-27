use std::collections::BTreeMap;

use super::{LinkFabric, LinkSignoffError, LinkSpec, deck};
use LinkSignoffError::{InvalidLog, InvalidMeasurement, MissingMeasurement};

#[doc = "Steady-window electrical telemetry. Serial and optical swing is a sampled alternating-pattern eye, without a statistical jitter margin."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkTransientMetrics {
    #[doc = "Electrical dissipation after stored-energy correction in fJ per transferred bit."]
    pub energy_fj_per_bit: f64,
    #[doc = "Fraction saved relative to a full CV² cycle for recoverable ramps."]
    pub eta_recovery: Option<f64>,
    #[doc = "Worst high sample minus worst low sample in volts."]
    pub swing_v: f64,
    #[doc = "Source to receiver midpoint crossing delay in ps."]
    pub delay_ps: f64,
    #[doc = "Peak magnitude of the driver or combined supply current in A."]
    pub peak_a: f64,
    #[doc = "RMS current in A."]
    pub rms_a: f64,
    #[doc = "Absolute stored energy change divided by net input energy."]
    pub stored_energy_drift_ratio: f64,
}

impl LinkTransientMetrics {
    pub(super) fn is_physical(self, spec: &LinkSpec) -> bool {
        let recovery_ok = match (spec.fabric, self.eta_recovery) {
            (LinkFabric::Wire | LinkFabric::HybridBond, Some(x)) => (0.0..1.0).contains(&x),
            (LinkFabric::SerDes | LinkFabric::Wdm, None) => true,
            _ => false,
        };
        recovery_ok
            && (0.0..=0.01).contains(&self.stored_energy_drift_ratio)
            && self.rms_a <= self.peak_a
            && self.delay_ps < 0.5 * spec.period_s * 1e12
            && self.swing_v <= 3.0 * spec.vdd_v
            && [
                self.energy_fj_per_bit,
                self.delay_ps,
                self.swing_v,
                self.peak_a,
                self.rms_a,
            ]
            .into_iter()
            .all(|v| v.is_normal() && v > 0.0)
    }
}

const KEYS: [&str; 11] = [
    "sl_energy",
    "sl_start",
    "sl_end",
    "sl_peak",
    "sl_rms",
    "sl_delay",
    "sl_high0",
    "sl_low0",
    "sl_high1",
    "sl_low1",
    "sl_stop",
];

fn measurements(
    spec: &LinkSpec,
    log: &str,
) -> Result<BTreeMap<&'static str, f64>, LinkSignoffError> {
    if log.len() > 256 * 1024 {
        return Err(InvalidLog);
    }
    let (from, to) = spec.window_s()?;
    let trigger = from + 0.5 * spec.rise_time_s;
    let expected = format!("circuit: {}", deck::title(spec));
    let mut circuit = false;
    let mut done = false;
    let mut values = BTreeMap::new();
    for raw in log.lines() {
        let line = raw.trim().to_ascii_lowercase();
        if line.starts_with("circuit:") {
            if circuit || line != expected {
                return Err(InvalidLog);
            }
            circuit = true;
        }
        if line == "ngspice-45.2 done" {
            if done || !circuit {
                return Err(InvalidLog);
            }
            done = true;
        }
        if line.contains("aborted")
            || line.contains("failed")
            || line.contains("timestep too small")
            || line.contains("fatal")
            || line.contains("no convergence")
            || (line.starts_with("error:")
                && !(line.starts_with("error: library ")
                    && line.ends_with(".cm couldn't be loaded!")))
        {
            return Err(InvalidLog);
        }
        if !line.starts_with("sl_") {
            continue;
        }
        if !circuit || done {
            return Err(InvalidLog);
        }
        let (key, rest) = line.split_once('=').ok_or(InvalidLog)?;
        let key = KEYS
            .into_iter()
            .find(|k| *k == key.trim())
            .ok_or(InvalidLog)?;
        let mut tokens = rest.split_whitespace();
        let number = |v: Option<&str>| {
            v.and_then(|x| x.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or(InvalidMeasurement(key))
        };
        let v = number(tokens.next())?;
        let mut time = |label: &str, lo: f64, hi: f64| {
            let tolerance = to * 5e-6;
            if tokens.next() != Some(label)
                || !(lo - tolerance..=hi + tolerance).contains(&number(tokens.next())?)
            {
                return Err(InvalidMeasurement(key));
            }
            Ok(())
        };
        match key {
            "sl_energy" | "sl_rms" => {
                time("from=", from, from)?;
                time("to=", to, to)?;
            }
            "sl_peak" => time("at=", from, to)?,
            "sl_delay" => {
                time("targ=", trigger + v, trigger + v)?;
                time("trig=", trigger, trigger)?;
            }
            _ => {}
        }
        if tokens.next().is_some() || values.insert(key, v).is_some() {
            return Err(InvalidMeasurement(key));
        }
    }
    if !done {
        return Err(InvalidLog);
    }
    for key in KEYS {
        if !values.contains_key(key) {
            return Err(MissingMeasurement(key));
        }
    }
    Ok(values)
}

fn positive(k: &'static str, x: f64) -> Result<f64, LinkSignoffError> {
    if x.is_normal() && x > 0.0 {
        Ok(x)
    } else {
        Err(InvalidMeasurement(k))
    }
}

#[doc = "Validate a complete ngspice 45.2 batch transcript against its source geometry. Reject ambiguous, incomplete or nonphysical measurements."]
pub fn parse_log(spec: &LinkSpec, log: &str) -> Result<LinkTransientMetrics, LinkSignoffError> {
    let (_, stop) = spec.window_s()?;
    let m = measurements(spec, log)?;
    if (m["sl_stop"] - stop).abs() > stop * 1e-9 {
        return Err(InvalidMeasurement("sl_stop"));
    }
    let energy = positive("sl_energy", m["sl_energy"])?;
    let change = m["sl_end"] - m["sl_start"];
    let drift = change.abs() / energy;
    if m["sl_start"] < 0.0 || m["sl_end"] < 0.0 || !drift.is_finite() || drift > 0.01 {
        return Err(InvalidMeasurement("stored_energy_drift_ratio"));
    }
    let bits = 2 * spec.fabric.bits_per_cycle();
    let energy_fj_per_bit = positive("energy_fj_per_bit", (energy - change) * 1e15 / bits as f64)?;
    let eta_recovery = match spec.fabric {
        LinkFabric::Wire | LinkFabric::HybridBond => {
            let eta = 1.0 - energy_fj_per_bit / spec.reference_fj()?;
            if !(0.0..1.0).contains(&eta) {
                return Err(InvalidMeasurement("eta_recovery"));
            }
            Some(eta)
        }
        _ => None,
    };
    let peak_a = positive("sl_peak", m["sl_peak"])?;
    let rms_a = positive("sl_rms", m["sl_rms"])?;
    if energy > 2.001 * spec.period_s * spec.vdd_v * rms_a {
        return Err(InvalidMeasurement("sl_rms"));
    }
    let high = m["sl_high0"].min(m["sl_high1"]);
    let low = m["sl_low0"].max(m["sl_low1"]);
    let swing_v = positive("swing_v", high - low)?;
    let delay_ps = positive("delay_ps", m["sl_delay"] * 1e12)?;
    let result = LinkTransientMetrics {
        energy_fj_per_bit,
        eta_recovery,
        swing_v,
        delay_ps,
        peak_a,
        rms_a,
        stored_energy_drift_ratio: drift,
    };
    if !result.is_physical(spec) {
        return Err(InvalidMeasurement("aggregate metrics"));
    }
    Ok(result)
}
