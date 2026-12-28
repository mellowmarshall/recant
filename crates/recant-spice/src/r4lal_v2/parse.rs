#![doc = "Fail-closed ngspice 45.2 transcript verifier and matched CMOS reference log parser for R4LAL-v2."]

use std::collections::BTreeMap;

use super::R4lalV2Error;
use super::report::CmosRefMetrics;
use super::spec::{AluCell, CmosRefSpec};
use R4lalV2Error::{InvalidLog, InvalidMeasurement, MissingMeasurement};

const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;

const OPTIONAL_CODE_MODELS: [&str; 7] = [
    "/spice2poly.cm",
    "/analog.cm",
    "/digital.cm",
    "/xtradev.cm",
    "/xtraevt.cm",
    "/table.cm",
    "/tlines.cm",
];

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

#[doc = "Verify that an ngspice 45.2 batch transcript matches `expected_title` with zero solver errors."]
pub fn verify_ngspice_transcript(expected_title: &str, log: &str) -> Result<(), R4lalV2Error> {
    if log.len() > MAX_LOG_BYTES {
        return Err(InvalidLog);
    }
    let exp_star = format!("circuit: * {expected_title}").to_ascii_lowercase();
    let exp_plain = format!("circuit: {expected_title}").to_ascii_lowercase();
    let mut circuits = 0usize;
    let mut done = false;

    for raw in log.lines() {
        let line = raw.trim().to_ascii_lowercase();
        if line.starts_with("circuit:") {
            if circuits >= 1 || done || (line != exp_star && line != exp_plain) {
                return Err(InvalidLog);
            }
            circuits += 1;
            continue;
        }
        if line == "ngspice-45.2 done" {
            if done || circuits != 1 {
                return Err(InvalidLog);
            }
            done = true;
            continue;
        }
        if line.contains("aborted")
            || line.contains("timestep too small")
            || line.contains("simulation interrupted")
            || line.contains("fatal error")
            || line.contains("unknown subckt")
            || line.contains("couldn't open")
            || (line.contains("error:") && !is_optional_cm_warning(&line))
            || (line.contains("error opening code model") && !is_optional_cm_warning(&line))
            || line.ends_with("failed!")
        {
            return Err(InvalidLog);
        }
    }
    if circuits != 1 || !done {
        return Err(InvalidLog);
    }
    Ok(())
}

#[doc = "Parse a matched static CMOS reference transcript with strict title, stop-time, and window checks."]
pub fn parse_cmos_ref_log(
    spec: &CmosRefSpec,
    device_count: usize,
    log: &str,
) -> Result<CmosRefMetrics, R4lalV2Error> {
    spec.validate()?;
    verify_ngspice_transcript(&spec.deck_title(), log)?;

    let mut scalars: BTreeMap<String, (f64, Option<f64>, Option<f64>)> = BTreeMap::new();
    for raw in log.lines() {
        let line = raw.trim().to_ascii_lowercase();
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        if !matches!(
            key,
            "cm_tstop" | "cm_vdd_e" | "cm_ck_e" | "cm_err" | "cm_ops"
        ) {
            continue;
        }
        if scalars.contains_key(key) {
            return Err(InvalidLog);
        }
        let mut iter = rhs.split_whitespace();
        let val = iter
            .next()
            .ok_or(InvalidLog)?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or(InvalidMeasurement("scalar"))?;
        let mut from = None;
        let mut to = None;
        let mut at = None;
        while let Some(tok) = iter.next() {
            let (slot, raw_val, field) = if tok == "from=" {
                (&mut from, iter.next().ok_or(InvalidLog)?, "from")
            } else if let Some(raw_f) = tok.strip_prefix("from=") {
                (&mut from, raw_f, "from")
            } else if tok == "to=" {
                (&mut to, iter.next().ok_or(InvalidLog)?, "to")
            } else if let Some(raw_t) = tok.strip_prefix("to=") {
                (&mut to, raw_t, "to")
            } else if tok == "at=" {
                (&mut at, iter.next().ok_or(InvalidLog)?, "at")
            } else if let Some(raw_a) = tok.strip_prefix("at=") {
                (&mut at, raw_a, "at")
            } else {
                return Err(InvalidLog);
            };
            if slot.is_some() {
                return Err(InvalidLog);
            }
            *slot = Some(
                raw_val
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or(InvalidMeasurement(field))?,
            );
        }
        scalars.insert(key.to_string(), (val, from, to));
    }

    let (meas_cycles, expected_ops) = match spec.cell {
        AluCell::Q2Fredkin | AluCell::Xor2Cnot => (9usize, 18.0),
        AluCell::CuccaroMaj => (6usize, 6.0),
    };
    let tper = 1.0 / spec.freq_hz;
    let exp_stop = (meas_cycles + 5) as f64 * tper;
    let exp_from = 2.25 * tper;
    let exp_to = (2.25 + meas_cycles as f64) * tper;

    let (tstop, _, _) = *scalars
        .get("cm_tstop")
        .ok_or(MissingMeasurement("cm_tstop"))?;
    if tstop < exp_stop * (1.0 - 1.5e-5) || tstop > exp_stop * (1.0 + 1.5e-5) {
        return Err(InvalidMeasurement("cm_tstop"));
    }

    let check_win = |key: &'static str| -> Result<f64, R4lalV2Error> {
        let (v, f, t) = *scalars.get(key).ok_or(MissingMeasurement(key))?;
        let f = f.ok_or(InvalidMeasurement(key))?;
        let t = t.ok_or(InvalidMeasurement(key))?;
        let tol_f = exp_from.abs().max(tper) * 1.5e-5;
        let tol_t = exp_to.abs().max(tper) * 1.5e-5;
        if (f - exp_from).abs() > tol_f || (t - exp_to).abs() > tol_t {
            return Err(InvalidMeasurement(key));
        }
        Ok(v)
    };
    let e_vdd = check_win("cm_vdd_e")?;
    let e_ck = check_win("cm_ck_e")?;
    let (ops, _, _) = *scalars.get("cm_ops").ok_or(MissingMeasurement("cm_ops"))?;
    if (ops - expected_ops).abs() > 1.0e-6 {
        return Err(InvalidMeasurement("cm_ops"));
    }
    let (err_v, _, _) = *scalars.get("cm_err").ok_or(MissingMeasurement("cm_err"))?;
    if err_v < 0.0 || err_v > spec.vdd_v {
        return Err(InvalidMeasurement("cm_err"));
    }
    let total_fj = (e_vdd + e_ck) / ops * 1.0e15;
    if !total_fj.is_finite() || total_fj <= 0.0 {
        return Err(InvalidMeasurement("cm_energy"));
    }

    Ok(CmosRefMetrics {
        energy_fj_per_op: total_fj,
        worst_rail_err_mv: err_v * 1.0e3,
        total_fets: device_count,
    })
}
