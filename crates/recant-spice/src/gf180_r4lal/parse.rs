#![doc = "Strict ngspice 45.2 log parsers for GF180MCU R4LAL and matched CMOS control runs."]

use std::collections::{BTreeMap, BTreeSet};

use super::Gf180Error;
use super::cmos_deck::cmos_title;
use super::deck::r4lal_title;
use super::identity::expected_check_count;
use super::metrics::{CmosMetrics, R4lalMetrics};
use super::spec::{CmosControlSpec, DriveKind, R4lalSpec};
use Gf180Error::{InvalidLog, InvalidMeasurement, MissingMeasurement};

const OPTIONAL_CODE_MODELS: [&str; 7] = [
    "/spice2poly.cm",
    "/analog.cm",
    "/digital.cm",
    "/xtradev.cm",
    "/xtraevt.cm",
    "/table.cm",
    "/tlines.cm",
];

#[derive(Clone, Copy, Debug)]
struct MeasuredLine {
    val: f64,
    from: Option<f64>,
    to: Option<f64>,
    at: Option<f64>,
}

fn is_optional_cm_warning(line: &str) -> bool {
    if let Some(rest) = line
        .strip_prefix("error: library ")
        .and_then(|s| s.strip_suffix(" couldn't be loaded!"))
    {
        return OPTIONAL_CODE_MODELS.iter().any(|suf| rest.ends_with(suf));
    }
    if let Some(rest) = line
        .strip_prefix("error opening code model \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        return OPTIONAL_CODE_MODELS.iter().any(|suf| rest.ends_with(suf));
    }
    false
}

fn parse_finite_f64(tok: &str, key: &'static str) -> Result<f64, Gf180Error> {
    tok.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or(InvalidMeasurement(key))
}

fn parse_measured_rhs(rest: &str) -> Result<MeasuredLine, Gf180Error> {
    let mut iter = rest.split_whitespace();
    let val = parse_finite_f64(iter.next().ok_or(InvalidLog)?, "scalar")?;
    let mut from = None;
    let mut to = None;
    let mut at = None;
    while let Some(tok) = iter.next() {
        let (slot, raw, field) = if tok == "from=" {
            (&mut from, iter.next().ok_or(InvalidLog)?, "from")
        } else if let Some(s) = tok.strip_prefix("from=") {
            (&mut from, s, "from")
        } else if tok == "to=" {
            (&mut to, iter.next().ok_or(InvalidLog)?, "to")
        } else if let Some(s) = tok.strip_prefix("to=") {
            (&mut to, s, "to")
        } else if tok == "at=" {
            (&mut at, iter.next().ok_or(InvalidLog)?, "at")
        } else if let Some(s) = tok.strip_prefix("at=") {
            (&mut at, s, "at")
        } else {
            return Err(InvalidLog);
        };
        if slot.is_some() {
            return Err(InvalidLog);
        }
        *slot = Some(parse_finite_f64(raw, field)?);
    }
    Ok(MeasuredLine { val, from, to, at })
}

fn scan_log(
    expected_title: &str,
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
        if !(line.starts_with("r4_") || line.starts_with("cm_")) {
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

fn req_scalar(map: &BTreeMap<String, MeasuredLine>, key: &'static str) -> Result<f64, Gf180Error> {
    let line = req(map, key)?;
    if line.from.is_some() || line.to.is_some() || line.at.is_some() {
        return Err(InvalidLog);
    }
    Ok(line.val)
}

fn ngspice_6sig_tol(t: f64) -> f64 {
    if t == 0.0 {
        return 1e-15;
    }
    let exp = (t.abs() * (1.0 + 1e-12)).log10().floor() as i32;
    0.6 * 10.0_f64.powi(exp - 5)
}

fn check_window(
    line: MeasuredLine,
    t_a: f64,
    t_b: f64,
    key: &'static str,
) -> Result<(), Gf180Error> {
    if line.at.is_some() {
        return Err(InvalidLog);
    }
    let from = line.from.ok_or(InvalidMeasurement(key))?;
    let to = line.to.ok_or(InvalidMeasurement(key))?;
    if (from - t_a).abs() > ngspice_6sig_tol(t_a) || (to - t_b).abs() > ngspice_6sig_tol(t_b) {
        return Err(InvalidMeasurement(key));
    }
    Ok(())
}

fn check_extremum(
    line: MeasuredLine,
    t_a: f64,
    t_b: f64,
    key: &'static str,
) -> Result<f64, Gf180Error> {
    if line.from.is_some() || line.to.is_some() {
        return Err(InvalidLog);
    }
    if let Some(at) = line.at
        && (at < t_a - ngspice_6sig_tol(t_a) || at > t_b + ngspice_6sig_tol(t_b))
    {
        return Err(InvalidMeasurement(key));
    }
    Ok(line.val)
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

    let m = scan_log(&r4lal_title(spec), expected_circuits, &allowed, log)?;
    let expected_stop = spec.expected_stop_s();
    let (_, max_step) = spec.tran_steps_s();
    let stop_tol = (expected_stop * 1e-4).max(2.0 * max_step);
    let stop = req_scalar(&m, "r4_stop")?;
    if (stop - expected_stop).abs() > stop_tol {
        return Err(InvalidMeasurement("r4_stop"));
    }

    let (t_a, t_b) = spec.measurement_window_s();
    let window_cycles = (spec.measure_end_cycle - spec.measure_start_cycle) as f64;
    let n_ops = (spec.rings * spec.topology.ops_per_cycle()) as f64 * window_cycles;
    let bat_line = req(&m, "r4_bat_e")?;
    check_window(bat_line, t_a, t_b, "r4_bat_e")?;
    let battery_fj_per_op = finite_fj(bat_line.val, n_ops, "r4_bat_e")?;

    let max_logic_err_v = finite_nonneg(req_scalar(&m, "r4_err_max")?, "r4_err_max")?;
    let raw_checks = req_scalar(&m, "r4_checks")?;
    let expected_checks = expected_check_count(spec);
    if raw_checks != expected_checks as f64 {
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
        let lo = check_extremum(req(&m, min_k)?, t_a, t_b, min_k)?;
        let hi = check_extremum(req(&m, max_k)?, t_a, t_b, max_k)?;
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
                let va = req_scalar(&m, "r4_star_a")?;
                let vb = req_scalar(&m, "r4_star_b")?;
                let vbat_a = req_scalar(&m, "r4_bat_a")?;
                let vbat_b = req_scalar(&m, "r4_bat_b")?;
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
        } => Some(finite_nonneg(req_scalar(&m, "r4_rev_err")?, "r4_rev_err")?),
        _ => None,
    };
    let pause_drift_v = match spec.drive {
        DriveKind::IdealFlatTop {
            pause_injection_na: Some(_),
            ..
        } => Some(finite_nonneg(
            req_scalar(&m, "r4_pause_drift")?,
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
    let m = scan_log(&cmos_title(spec), 1, &allowed, log)?;
    let period = 1.0 / spec.freq_hz;
    let expected_stop = 14.0 * period;
    let stop_tol = (expected_stop * 1e-4).max(2.0 * spec.tran_step_s());
    let stop = req_scalar(&m, "cm_stop")?;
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
    let max_logic_err_v = finite_nonneg(req_scalar(&m, "cm_err_max")?, "cm_err_max")?;
    Ok(CmosMetrics {
        vdd_fj_per_op,
        clock_fj_per_op,
        total_fj_per_op,
        max_logic_err_v,
    })
}
