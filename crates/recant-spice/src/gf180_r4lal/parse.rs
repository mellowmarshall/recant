#![doc = "Strict ngspice 45.2 log parsers for GF180MCU R4LAL and matched CMOS control runs."]

use std::collections::{BTreeMap, BTreeSet};

use super::Gf180Error;
use super::cmos_deck::cmos_title;
use super::deck::r4lal_title;
use super::identity::expected_check_count;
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
    #[doc = "Return true when all drive-required energy, rail, logic, and settling invariants pass."]
    pub fn is_passing(self, spec: &R4lalSpec) -> bool {
        if spec.validate().is_err() {
            return false;
        }
        let limit = 0.1 * spec.vdd_v;
        let basic = self.battery_fj_per_op.is_finite()
            && self.battery_fj_per_op > 0.0
            && self.clock_min_v.is_finite()
            && self.clock_max_v.is_finite()
            && self.clock_min_v <= self.clock_max_v
            && self.clock_min_v > -0.35
            && self.clock_max_v < spec.vdd_v + 0.35
            && self.max_logic_err_v.is_finite()
            && self.max_logic_err_v >= 0.0
            && self.max_logic_err_v < limit
            && self.logic_checks == expected_check_count(spec)
            && self.logic_checks > 0;
        if !basic {
            return false;
        }
        match spec.drive {
            DriveKind::SingleBatterySplitDivider(_) => {
                let tank_ok = matches!(
                    (
                        self.sustainer_fj_per_op,
                        self.driver_fj_per_op,
                        self.logic_rail_fj_per_op,
                        self.delta_star_fj_per_op,
                    ),
                    (Some(s), Some(d), Some(l), Some(ds))
                        if s.is_finite() && d.is_finite() && l.is_finite() && ds.is_finite() && ds.abs() <= 0.2
                );
                tank_ok && self.reverse_mirror_err_v.is_none() && self.pause_drift_v.is_none()
            }
            DriveKind::IdealFlatTop {
                reverse_at_cycle,
                pause_injection_na,
                ..
            } => {
                let no_tank = self.sustainer_fj_per_op.is_none()
                    && self.driver_fj_per_op.is_none()
                    && self.logic_rail_fj_per_op.is_none()
                    && self.delta_star_fj_per_op.is_none();
                let rev_ok = match (reverse_at_cycle, self.reverse_mirror_err_v) {
                    (Some(_), Some(e)) => e.is_finite() && e >= 0.0 && e < limit,
                    (None, None) => true,
                    _ => false,
                };
                let pause_ok = match (pause_injection_na, self.pause_drift_v) {
                    (Some(_), Some(e)) => e.is_finite() && e >= 0.0 && e < limit,
                    (None, None) => true,
                    _ => false,
                };
                no_tank && rev_ok && pause_ok
            }
        }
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
    #[doc = "Return true when the CMOS reference switched cleanly with physical positive finite energy."]
    pub fn is_passing(self, spec: &CmosControlSpec) -> bool {
        spec.validate().is_ok()
            && self.vdd_fj_per_op.is_finite()
            && self.vdd_fj_per_op > 0.0
            && self.clock_fj_per_op.is_finite()
            && self.clock_fj_per_op >= 0.0
            && self.total_fj_per_op.is_finite()
            && self.total_fj_per_op > 0.0
            && self.max_logic_err_v.is_finite()
            && self.max_logic_err_v >= 0.0
            && self.max_logic_err_v < 0.05 * spec.vdd_v
    }
}

#[derive(Clone, Copy, Debug)]
struct MeasuredLine {
    val: f64,
    from: Option<f64>,
    to: Option<f64>,
}

fn is_optional_cm_warning(line: &str) -> bool {
    (line.starts_with("error: library ") && line.ends_with(".cm couldn't be loaded!"))
        || (line.starts_with("error opening code model \"") && line.ends_with(".cm\""))
}

fn parse_measured_rhs(rest: &str) -> Result<MeasuredLine, Gf180Error> {
    let mut iter = rest.split_whitespace();
    let val_tok = iter.next().ok_or(InvalidLog)?;
    let val = val_tok
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or(InvalidMeasurement("scalar"))?;
    let mut from = None;
    let mut to = None;
    while let Some(tok) = iter.next() {
        if tok == "from=" {
            let v = iter
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or(InvalidMeasurement("from"))?;
            from = Some(v);
        } else if let Some(s) = tok.strip_prefix("from=") {
            let v = s
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or(InvalidMeasurement("from"))?;
            from = Some(v);
        } else if tok == "to=" {
            let v = iter
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or(InvalidMeasurement("to"))?;
            to = Some(v);
        } else if let Some(s) = tok.strip_prefix("to=") {
            let v = s
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or(InvalidMeasurement("to"))?;
            to = Some(v);
        }
    }
    Ok(MeasuredLine { val, from, to })
}

fn scan_log(
    expected_title: &str,
    prefix: &str,
    expected_circuits: usize,
    allowed_keys: &BTreeSet<&'static str>,
    log: &str,
) -> Result<BTreeMap<String, MeasuredLine>, Gf180Error> {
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
            || line.contains("error on line")
            || (line.contains("meas tran") && line.contains("failed"))
            || ((line.starts_with("error:") || line.starts_with("error "))
                && !is_optional_cm_warning(&line))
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
        let key_s = key.trim();
        if !allowed_keys.contains(key_s) {
            return Err(InvalidLog);
        }
        let parsed = parse_measured_rhs(rest)?;
        if values.insert(key_s.to_string(), parsed).is_some() {
            return Err(InvalidLog);
        }
    }
    if circuits != expected_circuits || !done {
        return Err(InvalidLog);
    }
    Ok(values)
}

fn req(
    map: &BTreeMap<String, MeasuredLine>,
    key: &'static str,
) -> Result<MeasuredLine, Gf180Error> {
    map.get(key).copied().ok_or(MissingMeasurement(key))
}

fn check_window(
    line: MeasuredLine,
    t_a: f64,
    t_b: f64,
    key: &'static str,
) -> Result<(), Gf180Error> {
    let from = line.from.ok_or(InvalidMeasurement(key))?;
    let to = line.to.ok_or(InvalidMeasurement(key))?;
    let tol_a = (t_a.abs() * 1e-4).max(1e-12);
    let tol_b = (t_b.abs() * 1e-4).max(1e-12);
    if (from - t_a).abs() > tol_a || (to - t_b).abs() > tol_b {
        return Err(InvalidMeasurement(key));
    }
    Ok(())
}

fn finite_fj(joules: f64, n_ops: f64, key: &'static str) -> Result<f64, Gf180Error> {
    let out = joules * 1e15 / n_ops;
    if !out.is_finite() {
        return Err(InvalidMeasurement(key));
    }
    Ok(out)
}

fn finite_nonneg(val: f64, key: &'static str) -> Result<f64, Gf180Error> {
    if !val.is_finite() || val < 0.0 {
        return Err(InvalidMeasurement(key));
    }
    Ok(val)
}

#[doc = "Parse and validate an ngspice 45.2 batch log produced by build_r4lal_deck."]
pub fn parse_r4lal_log(spec: &R4lalSpec, log: &str) -> Result<R4lalMetrics, Gf180Error> {
    spec.validate()?;
    let expected_circuits = if spec.mc_seed.is_some() { 2 } else { 1 };
    let mut allowed: BTreeSet<&'static str> = [
        "r4_stop",
        "r4_bat_e",
        "r4_p0_min",
        "r4_p0_max",
        "r4_p1_min",
        "r4_p1_max",
        "r4_p2_min",
        "r4_p2_max",
        "r4_p3_min",
        "r4_p3_max",
        "r4_err_max",
        "r4_checks",
    ]
    .into_iter()
    .collect();
    match spec.drive {
        DriveKind::SingleBatterySplitDivider(_) => {
            allowed.extend([
                "r4_sus_e",
                "r4_drv_e",
                "r4_vdd_e",
                "r4_star_a",
                "r4_star_b",
                "r4_bat_a",
                "r4_bat_b",
            ]);
        }
        DriveKind::IdealFlatTop {
            reverse_at_cycle,
            pause_injection_na,
            ..
        } => {
            if reverse_at_cycle.is_some() {
                allowed.insert("r4_rev_err");
            }
            if pause_injection_na.is_some() {
                allowed.insert("r4_pause_drift");
            }
        }
    }

    let m = scan_log(&r4lal_title(spec), "r4_", expected_circuits, &allowed, log)?;
    let expected_stop = spec.expected_stop_s();
    let (_, max_step) = spec.tran_steps_s();
    let stop_tol = (expected_stop * 1e-4).max(2.0 * max_step);
    let stop = req(&m, "r4_stop")?.val;
    if (stop - expected_stop).abs() > stop_tol {
        return Err(InvalidMeasurement("r4_stop"));
    }

    let (t_a, t_b) = spec.measurement_window_s();
    let window_cycles = (spec.measure_end_cycle - spec.measure_start_cycle) as f64;
    let n_ops = (spec.rings * spec.topology.ops_per_cycle()) as f64 * window_cycles;
    let bat_line = req(&m, "r4_bat_e")?;
    check_window(bat_line, t_a, t_b, "r4_bat_e")?;
    let battery_fj_per_op = finite_fj(bat_line.val, n_ops, "r4_bat_e")?;

    let max_logic_err_v = finite_nonneg(req(&m, "r4_err_max")?.val, "r4_err_max")?;
    let raw_checks = req(&m, "r4_checks")?.val;
    let expected_checks = expected_check_count(spec);
    if !raw_checks.is_finite()
        || raw_checks < 0.0
        || (raw_checks - raw_checks.round()).abs() > 1e-6
        || raw_checks.round() as usize != expected_checks
    {
        return Err(InvalidMeasurement("r4_checks"));
    }
    let logic_checks = expected_checks;

    let mut clock_min_v = f64::INFINITY;
    let mut clock_max_v = f64::NEG_INFINITY;
    for (min_k, max_k) in [
        ("r4_p0_min", "r4_p0_max"),
        ("r4_p1_min", "r4_p1_max"),
        ("r4_p2_min", "r4_p2_max"),
        ("r4_p3_min", "r4_p3_max"),
    ] {
        let lo = req(&m, min_k)?.val;
        let hi = req(&m, max_k)?.val;
        if !lo.is_finite() || !hi.is_finite() || lo > hi {
            return Err(InvalidMeasurement("r4_p_range"));
        }
        clock_min_v = clock_min_v.min(lo);
        clock_max_v = clock_max_v.max(hi);
    }

    let (sustainer_fj_per_op, driver_fj_per_op, logic_rail_fj_per_op, delta_star_fj_per_op) =
        match spec.drive {
            DriveKind::SingleBatterySplitDivider(tank) => {
                let sus_l = req(&m, "r4_sus_e")?;
                let drv_l = req(&m, "r4_drv_e")?;
                let vdd_l = req(&m, "r4_vdd_e")?;
                check_window(sus_l, t_a, t_b, "r4_sus_e")?;
                check_window(drv_l, t_a, t_b, "r4_drv_e")?;
                check_window(vdd_l, t_a, t_b, "r4_vdd_e")?;
                let sus = finite_fj(sus_l.val, n_ops, "r4_sus_e")?;
                let drv = finite_fj(drv_l.val, n_ops, "r4_drv_e")?;
                let vdd = finite_fj(vdd_l.val, n_ops, "r4_vdd_e")?;
                let va = req(&m, "r4_star_a")?.val;
                let vb = req(&m, "r4_star_b")?.val;
                let vbat_a = req(&m, "r4_bat_a")?.val;
                let vbat_b = req(&m, "r4_bat_b")?.val;
                let ea = 0.5 * tank.split_cap_f * (va * va + (vbat_a - va).powi(2));
                let eb = 0.5 * tank.split_cap_f * (vb * vb + (vbat_b - vb).powi(2));
                let ds = finite_fj(eb - ea, n_ops, "r4_star_delta")?;
                (Some(sus), Some(drv), Some(vdd), Some(ds))
            }
            DriveKind::IdealFlatTop { .. } => (None, None, None, None),
        };

    let reverse_mirror_err_v = match spec.drive {
        DriveKind::IdealFlatTop {
            reverse_at_cycle: Some(_),
            ..
        } => Some(finite_nonneg(req(&m, "r4_rev_err")?.val, "r4_rev_err")?),
        _ => None,
    };
    let pause_drift_v = match spec.drive {
        DriveKind::IdealFlatTop {
            pause_injection_na: Some(_),
            ..
        } => Some(finite_nonneg(
            req(&m, "r4_pause_drift")?.val,
            "r4_pause_drift",
        )?),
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
    let allowed: BTreeSet<&'static str> = ["cm_stop", "cm_vdd_e", "cm_ck_e", "cm_err_max"]
        .into_iter()
        .collect();
    let m = scan_log(&cmos_title(spec), "cm_", 1, &allowed, log)?;
    let period = 1.0 / spec.freq_hz;
    let expected_stop = 14.0 * period;
    let stop_tol = (expected_stop * 1e-4).max(2.0 * spec.tran_step_s());
    let stop = req(&m, "cm_stop")?.val;
    if (stop - expected_stop).abs() > stop_tol {
        return Err(InvalidMeasurement("cm_stop"));
    }
    let t_a = 2.25 * period;
    let t_b = 11.25 * period;
    let vdd_l = req(&m, "cm_vdd_e")?;
    let ck_l = req(&m, "cm_ck_e")?;
    check_window(vdd_l, t_a, t_b, "cm_vdd_e")?;
    check_window(ck_l, t_a, t_b, "cm_ck_e")?;
    let n_ops = 18.0;
    let vdd_fj_per_op = finite_fj(vdd_l.val, n_ops, "cm_vdd_e")?;
    let clock_fj_per_op = finite_fj(ck_l.val, n_ops, "cm_ck_e")?;
    let total_fj_per_op = vdd_fj_per_op + clock_fj_per_op;
    if !total_fj_per_op.is_finite() {
        return Err(InvalidMeasurement("cm_total_e"));
    }
    let max_logic_err_v = finite_nonneg(req(&m, "cm_err_max")?.val, "cm_err_max")?;
    Ok(CmosMetrics {
        vdd_fj_per_op,
        clock_fj_per_op,
        total_fj_per_op,
        max_logic_err_v,
    })
}
