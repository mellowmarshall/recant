#![doc = "Fail-closed Engine 2 3D EM/magnetics/thermal resonator JSON ingestion and physical validation."]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::asta_json::{JsonVal, parse_json_object, req_bool, req_num, req_str};

#[doc = "Schema identifier for Engine 2 3D EM/magnetics/thermal resonator payloads."]
pub const ENGINE2_RESONATOR_SCHEMA: &str = "recant.em3d_resonator.v1";

#[doc = "Maximum physically permitted resonator quality factor Q."]
pub const MAX_RESONATOR_Q: f64 = 1.0e5;

const MAX_SOLVER_ERR_PCT: f64 = 5.0;

#[doc = "Single 3D EM/magnetics/thermal resonator entry from Engine 2 (`recant.em3d_resonator.v1`)."]
#[derive(Clone, Debug, PartialEq)]
pub struct Em3dResonatorEntry {
    #[doc = "Resonator physical domain (e.g. `wound_coil_1mhz`, `interposer_spiral`)."]
    pub domain: String,
    #[doc = "Unique resonator identifier."]
    pub id: String,
    #[doc = "Operating evaluation frequency in Hz."]
    pub f_hz: f64,
    #[doc = "Effective inductance in henries."]
    pub l_h: f64,
    #[doc = "AC resistance at `f_hz` in ohms."]
    pub r_ac_ohm: f64,
    #[doc = "DC winding resistance in ohms."]
    pub r_dc_ohm: f64,
    #[doc = "Self-parasitic capacitance in farads (strictly positive for finite `f_srf_hz`)."]
    pub c_p_f: f64,
    #[doc = "Effective electromagnetic quality factor at nominal temperature."]
    pub q_eff: f64,
    #[doc = "Self-resonant frequency in Hz."]
    pub f_srf_hz: f64,
    #[doc = "Steady-state thermal rise in kelvin."]
    pub delta_t_k: f64,
    #[doc = "Thermally derated quality factor."]
    pub q_thermal_derated: f64,
    #[doc = "Surrogate vs exact PDE solver error in percent."]
    pub solver_err_pct: f64,
    #[doc = "True only when verified by an exact PDE field solver (mandatory for A-STA signoff)."]
    pub verified_by_exact_pde: bool,
}

#[doc = "Top-level Engine 2 resonator characterization payload (`recant.em3d_resonator.v1`)."]
#[derive(Clone, Debug, PartialEq)]
pub struct Em3dResonatorPayload {
    #[doc = "Schema version token (`recant.em3d_resonator.v1`)."]
    pub schema_version: String,
    #[doc = "Parsed and physically validated exact-PDE resonator entries."]
    pub entries: Vec<Em3dResonatorEntry>,
}

#[doc = "Validate physical bounds on an Engine 2 resonator entry (shared across ingestion and A-STA)."]
pub fn validate_resonator_entry(e: &Em3dResonatorEntry) -> Result<(), String> {
    if e.id.trim().is_empty() || e.domain.trim().is_empty() {
        return Err("resonator requires non-empty id and domain".into());
    }
    if !e.verified_by_exact_pde {
        return Err(format!(
            "resonator {} rejected: verified_by_exact_pde == false",
            e.id
        ));
    }
    for (k, v) in [
        ("f_hz", e.f_hz),
        ("l_h", e.l_h),
        ("r_ac_ohm", e.r_ac_ohm),
        ("c_p_f", e.c_p_f),
        ("q_eff", e.q_eff),
        ("f_srf_hz", e.f_srf_hz),
        ("q_thermal_derated", e.q_thermal_derated),
    ] {
        if !v.is_finite() || v <= 0.0 {
            return Err(format!("resonator {} invalid {k}={v}", e.id));
        }
    }
    for (k, v) in [
        ("r_dc_ohm", e.r_dc_ohm),
        ("delta_t_k", e.delta_t_k),
        ("solver_err_pct", e.solver_err_pct),
    ] {
        if !v.is_finite() || v < 0.0 {
            return Err(format!("resonator {} invalid {k}={v}", e.id));
        }
    }
    if e.r_dc_ohm > e.r_ac_ohm * 1.000_001 {
        return Err(format!(
            "resonator {} r_dc_ohm ({:.4}) exceeds r_ac_ohm ({:.4})",
            e.id, e.r_dc_ohm, e.r_ac_ohm
        ));
    }
    if e.q_eff > MAX_RESONATOR_Q || e.q_thermal_derated > MAX_RESONATOR_Q {
        return Err(format!(
            "resonator {} Q ({:.1}/{:.1}) exceeds physical ceiling {MAX_RESONATOR_Q}",
            e.id, e.q_eff, e.q_thermal_derated
        ));
    }
    if e.q_thermal_derated > e.q_eff * 1.001 {
        return Err(format!(
            "resonator {} q_thermal_derated ({:.2}) exceeds q_eff ({:.2})",
            e.id, e.q_thermal_derated, e.q_eff
        ));
    }
    if e.solver_err_pct > MAX_SOLVER_ERR_PCT {
        return Err(format!(
            "resonator {} solver_err_pct {:.3}% exceeds {MAX_SOLVER_ERR_PCT}% limit",
            e.id, e.solver_err_pct
        ));
    }
    let f_srf_calc = 1.0 / (2.0 * PI * (e.l_h * e.c_p_f).sqrt());
    let rel = ((e.f_srf_hz - f_srf_calc) / f_srf_calc).abs();
    if !rel.is_finite() || rel > 0.10 {
        return Err(format!(
            "resonator {} f_srf_hz ({:.3e} Hz) inconsistent with L*C_p ({:.3e} Hz)",
            e.id, e.f_srf_hz, f_srf_calc
        ));
    }
    let q_rl = (2.0 * PI * e.f_hz * e.l_h) / e.r_ac_ohm;
    if e.q_eff > 1.15 * q_rl {
        return Err(format!(
            "resonator {} q_eff ({:.1}) exceeds 1.15 * w*L/R_ac ({:.1})",
            e.id, e.q_eff, q_rl
        ));
    }
    Ok(())
}

fn parse_resonator_entry(m: &BTreeMap<String, JsonVal>) -> Result<Em3dResonatorEntry, String> {
    let entry = Em3dResonatorEntry {
        domain: req_str(m, "domain")?.to_string(),
        id: req_str(m, "id")?.to_string(),
        f_hz: req_num(m, "f_hz")?,
        l_h: req_num(m, "l_h")?,
        r_ac_ohm: req_num(m, "r_ac_ohm")?,
        r_dc_ohm: req_num(m, "r_dc_ohm")?,
        c_p_f: req_num(m, "c_p_f")?,
        q_eff: req_num(m, "q_eff")?,
        f_srf_hz: req_num(m, "f_srf_hz")?,
        delta_t_k: req_num(m, "delta_t_k")?,
        q_thermal_derated: req_num(m, "q_thermal_derated")?,
        solver_err_pct: req_num(m, "solver_err_pct")?,
        verified_by_exact_pde: req_bool(m, "verified_by_exact_pde")?,
    };
    validate_resonator_entry(&entry)?;
    Ok(entry)
}

#[doc = "Parse Engine 2 Interface B JSON (`schema_version: \"recant.em3d_resonator.v1\"`) fail-closed."]
pub fn parse_em3d_resonator_json(json: &str) -> Result<Em3dResonatorPayload, String> {
    let obj = parse_json_object(json)?;
    let schema = req_str(&obj, "schema_version")?;
    if schema != ENGINE2_RESONATOR_SCHEMA {
        return Err(format!(
            "unsupported Engine 2 schema {schema:?}, expected {ENGINE2_RESONATOR_SCHEMA:?}"
        ));
    }
    let mut entries = Vec::new();
    for key in ["entries", "resonators"] {
        if let Some(val) = obj.get(key) {
            let JsonVal::Arr(items) = val else {
                return Err(format!("Engine 2 field {key:?} must be an array"));
            };
            for item in items {
                let JsonVal::Obj(m) = item else {
                    return Err(format!("Engine 2 {key} item must be an object"));
                };
                entries.push(parse_resonator_entry(m)?);
            }
        }
    }
    if entries.is_empty() && obj.contains_key("id") {
        entries.push(parse_resonator_entry(&obj)?);
    }
    if entries.is_empty() {
        return Err("Engine 2 payload contains no resonator entries".into());
    }
    Ok(Em3dResonatorPayload {
        schema_version: schema.to_string(),
        entries,
    })
}
