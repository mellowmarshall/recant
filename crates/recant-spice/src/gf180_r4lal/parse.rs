#![doc = "Strict ngspice 45.2 log parsers for GF180MCU R4LAL and matched CMOS control runs."]

use std::collections::BTreeMap;

use super::Gf180Error;
use super::cmos_deck::cmos_title;
use super::deck::r4lal_title;
use super::spec::{CmosControlSpec, DriveKind, R4lalSpec};
use Gf180Error::{InvalidLog, InvalidMeasurement, MissingMeasurement};

#[doc = "Parsed steady-window electrical and functional metrics for one GF180MCU R4LAL simulation."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct R4lalMetrics {
    #[doc = "Total battery or source energy per nominal Fredkin evaluation in fJ/op."]
    pub battery_fj_per_op: f64,
    #[doc = "Sustainer rail energy per nominal Fredkin evaluation in fJ/op (coupled tank only)."]
    pub sustainer_fj_per_op: Option<f64>,
    #[doc = "Sustainer gate-driver rail energy per nominal Fredkin evaluation in fJ/op (coupled tank only)."]
    pub driver_fj_per_op: Option<f64>,
    #[doc = "Logic supply rail energy per nominal Fredkin evaluation in fJ/op (coupled tank only)."]
    pub logic_rail_fj_per_op: Option<f64>,
    #[doc = "Split star-divider stored energy delta across the measurement window in fJ/op."]
    pub delta_star_fj_per_op: Option<f64>,
    #[doc = "Minimum clock voltage across all four phases in the measurement window."]
    pub clock_min_v: f64,
    #[doc = "Maximum clock voltage across all four phases in the measurement window."]
    pub clock_max_v: f64,
    #[doc = "Worst sampled logic rail error across the measurement window in volts."]
    pub max_logic_err_v: f64,
    #[doc = "Count of sampled logic checks executed in the measurement window."]
    pub logic_checks: usize,
    #[doc = "Worst time-mirror discrepancy in volts when physical clock reversal is active."]
    pub reverse_mirror_err_v: Option<f64>,
    #[doc = "Worst node voltage drift in volts across a 50 us clock pause with current injection."]
    pub pause_drift_v: Option<f64>,
}

impl R4lalMetrics {
    #[doc = "Return true when energy, rails, logic accuracy, and star-settling meet all physical bounds."]
    pub fn is_passing(self, spec: &R4lalSpec) -> bool {
        let limit = 0.1 * spec.vdd_v;
        let basic = self.battery_fj_per_op.is_finite()
            && self.battery_fj_per_op > 0.0
            && self.clock_min_v.is_finite()
            && self.clock_max_v.is_finite()
            && self.clock_min_v > -0.35
            && self.clock_max_v < spec.vdd_v + 0.35
            && self.max_logic_err_v.is_finite()
            && self.max_logic_err_v < limit
            && self.logic_checks > 0;
        let star_ok = self
            .delta_star_fj_per_op
            .is_none_or(|d| d.is_finite() && d.abs() <= 0.2);
        let rev_ok = self
            .reverse_mirror_err_v
            .is_none_or(|e| e.is_finite() && e < limit);
        let pause_ok = self
            .pause_drift_v
            .is_none_or(|e| e.is_finite() && e < limit);
        basic && star_ok && rev_ok && pause_ok
    }
}

#[doc = "Parsed steady-window metrics for the matched 140-FET two-Fredkin pipelined static CMOS control."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CmosMetrics {
    #[doc = "VDD rail energy per Fredkin evaluation in fJ/op."]
    pub vdd_fj_per_op: f64,
    #[doc = "Clock input energy per Fredkin evaluation in fJ/op."]
    pub clock_fj_per_op: f64,
    #[doc = "Total energy per Fredkin evaluation in fJ/op."]
    pub total_fj_per_op: f64,
    #[doc = "Worst sampled logic rail error in volts."]
    pub max_logic_err_v: f64,
}

impl CmosMetrics {
    #[doc = "Return true when the CMOS reference switched cleanly with physical positive energy."]
    pub fn is_passing(self, spec: &CmosControlSpec) -> bool {
        self.vdd_fj_per_op.is_finite()
            && self.vdd_fj_per_op > 0.0
            && self.clock_fj_per_op.is_finite()
            && self.clock_fj_per_op >= 0.0
            && self.total_fj_per_op.is_finite()
            && self.total_fj_per_op > 0.0
            && self.max_logic_err_v.is_finite()
            && self.max_logic_err_v < 0.05 * spec.vdd_v
    }
}

fn scan_log(
    expected_title: &str,
    prefix: &str,
    expected_circuits: usize,
    log: &str,
) -> Result<BTreeMap<String, f64>, Gf180Error> {
    if log.len() > 2 * 1024 * 1024 {
        return Err(InvalidLog);
    }
    let expected = format!("circuit: * {expected_title}").to_ascii_lowercase();
    let expected_plain = format!("circuit: {expected_title}").to_ascii_lowercase();
    let mut circuits = 0usize;
    let mut done = false;
    let mut values = BTreeMap::new();

    for raw in log.lines() {
        let line = raw.trim().to_ascii_lowercase();
        if line.starts_with("circuit:") {
            if circuits >= expected_circuits
                || done
                || !values.is_empty()
                || (line != expected && line != expected_plain)
            {
                return Err(InvalidLog);
            }
            circuits += 1;
            continue;
        }
        if line == "ngspice-45.2 done" {
            if done || circuits != expected_circuits {
                return Err(InvalidLog);
            }
            done = true;
            continue;
        }
        if line.contains("aborted")
            || line.contains("timestep too small")
            || line.contains("fatal")
            || line.contains("no convergence")
            || line.contains("meas tran") && line.contains("failed")
            || (line.starts_with("error:")
                && !(line.starts_with("error: library ")
                    && line.ends_with(".cm couldn't be loaded!")))
        {
            return Err(InvalidLog);
        }
        if !line.starts_with(prefix) {
            continue;
        }
        if circuits != expected_circuits || done {
            return Err(InvalidLog);
        }
        let (key, rest) = line.split_once('=').ok_or(InvalidLog)?;
        let val_tok = rest.split_whitespace().next().ok_or(InvalidLog)?;
        let val = val_tok
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or(InvalidMeasurement("scalar"))?;
        let key_s = key.trim().to_string();
        if values.insert(key_s, val).is_some() {
            return Err(InvalidLog);
        }
    }
    if circuits != expected_circuits || !done {
        return Err(InvalidLog);
    }
    Ok(values)
}

fn req(map: &BTreeMap<String, f64>, key: &'static str) -> Result<f64, Gf180Error> {
    map.get(key).copied().ok_or(MissingMeasurement(key))
}

#[doc = "Parse and validate an ngspice 45.2 batch log produced by build_r4lal_deck."]
pub fn parse_r4lal_log(spec: &R4lalSpec, log: &str) -> Result<R4lalMetrics, Gf180Error> {
    spec.validate()?;
    let expected_circuits = if spec.mc_seed.is_some() { 2 } else { 1 };
    let m = scan_log(&r4lal_title(spec), "r4_", expected_circuits, log)?;
    let period = 1.0 / spec.freq_hz;
    let pause_extra = match spec.drive {
        DriveKind::IdealFlatTop {
            pause_injection_na: Some(_),
            ..
        } => 50.0e-6,
        _ => 0.0,
    };
    let expected_stop = (spec.total_cycles as f64) * period + pause_extra;
    let stop = req(&m, "r4_stop")?;
    if stop < 0.999 * expected_stop {
        return Err(InvalidMeasurement("r4_stop"));
    }

    let window_cycles = (spec.measure_end_cycle - spec.measure_start_cycle) as f64;
    let n_ops = (spec.rings * spec.topology.ops_per_cycle()) as f64 * window_cycles;
    let battery_fj_per_op = req(&m, "r4_bat_e")? * 1e15 / n_ops;
    let max_logic_err_v = req(&m, "r4_err_max")?;
    let logic_checks = req(&m, "r4_checks")?.round() as usize;

    let mut clock_min_v = f64::INFINITY;
    let mut clock_max_v = f64::NEG_INFINITY;
    for k in 0..4 {
        let lo = m
            .get(&format!("r4_p{k}_min"))
            .copied()
            .ok_or(MissingMeasurement("r4_p_min"))?;
        let hi = m
            .get(&format!("r4_p{k}_max"))
            .copied()
            .ok_or(MissingMeasurement("r4_p_max"))?;
        clock_min_v = clock_min_v.min(lo);
        clock_max_v = clock_max_v.max(hi);
    }

    let (sustainer_fj_per_op, driver_fj_per_op, logic_rail_fj_per_op, delta_star_fj_per_op) =
        match spec.drive {
            DriveKind::SingleBatterySplitDivider(tank) => {
                let sus = req(&m, "r4_sus_e")? * 1e15 / n_ops;
                let drv = req(&m, "r4_drv_e")? * 1e15 / n_ops;
                let vdd = req(&m, "r4_vdd_e")? * 1e15 / n_ops;
                let va = req(&m, "r4_star_a")?;
                let vb = req(&m, "r4_star_b")?;
                let ea = 0.5 * tank.split_cap_f * (va * va + (spec.vdd_v - va).powi(2));
                let eb = 0.5 * tank.split_cap_f * (vb * vb + (spec.vdd_v - vb).powi(2));
                (
                    Some(sus),
                    Some(drv),
                    Some(vdd),
                    Some((eb - ea) * 1e15 / n_ops),
                )
            }
            DriveKind::IdealFlatTop { .. } => (None, None, None, None),
        };

    let reverse_mirror_err_v = match spec.drive {
        DriveKind::IdealFlatTop {
            reverse_at_cycle: Some(_),
            ..
        } => Some(req(&m, "r4_rev_err")?),
        _ => None,
    };
    let pause_drift_v = match spec.drive {
        DriveKind::IdealFlatTop {
            pause_injection_na: Some(_),
            ..
        } => Some(req(&m, "r4_pause_drift")?),
        _ => None,
    };

    Ok(R4lalMetrics {
        battery_fj_per_op,
        sustainer_fj_per_op,
        driver_fj_per_op,
        logic_rail_fj_per_op,
        delta_star_fj_per_op,
        clock_min_v,
        clock_max_v,
        max_logic_err_v,
        logic_checks,
        reverse_mirror_err_v,
        pause_drift_v,
    })
}

#[doc = "Parse and validate an ngspice 45.2 batch log produced by build_cmos_deck."]
pub fn parse_cmos_log(spec: &CmosControlSpec, log: &str) -> Result<CmosMetrics, Gf180Error> {
    spec.validate()?;
    let m = scan_log(&cmos_title(spec), "cm_", 1, log)?;
    let expected_stop = 14.0 / spec.freq_hz;
    if req(&m, "cm_stop")? < 0.999 * expected_stop {
        return Err(InvalidMeasurement("cm_stop"));
    }
    let n_ops = 18.0;
    let vdd_fj_per_op = req(&m, "cm_vdd_e")? * 1e15 / n_ops;
    let clock_fj_per_op = req(&m, "cm_ck_e")? * 1e15 / n_ops;
    let max_logic_err_v = req(&m, "cm_err_max")?;
    Ok(CmosMetrics {
        vdd_fj_per_op,
        clock_fj_per_op,
        total_fj_per_op: vdd_fj_per_op + clock_fj_per_op,
        max_logic_err_v,
    })
}
