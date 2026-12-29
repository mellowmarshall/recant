use crate::Result;
use recant_em3d::interface_b;
use serde::Serialize;
use serde_json::Value;
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, Serialize)]
#[doc = "Series winding, shunt resistance and one parallel capacitance."]
pub struct Coil {
    #[doc = "Winding inductance in henries."]
    pub l_h: f64,
    #[doc = "Series AC resistance at operating temperature, in ohms."]
    pub rac_ohm: f64,
    #[doc = "Parallel core resistance, in ohms."]
    pub rcore_ohm: f64,
    #[doc = "Shunt capacitance in farads."]
    pub cp_f: f64,
}

impl Coil {
    #[doc = "Port Q after shunt loading at the specified frequency."]
    pub fn port_q(&self, f_hz: f64) -> f64 {
        let w = TAU * f_hz;
        let x = w * self.l_h;
        let denom = self.rac_ohm.powi(2) + x * x;
        (x / denom - w * self.cp_f) / (self.rac_ohm / denom + 1. / self.rcore_ohm)
    }
}

fn number(entry: &Value, k: &str) -> Result<f64> {
    entry[k]
        .as_f64()
        .filter(|x| x.is_finite() && *x > 0.)
        .ok_or_else(|| format!("invalid {k}").into())
}

fn select<'a>(doc: &'a Value, id: Option<&str>) -> Result<&'a Value> {
    if doc["schema_version"] != "recant.em3d_resonator.v1" {
        return Err("invalid schema_version".into());
    }
    let pool = match (doc.get("entries"), doc.get("resonators")) {
        (Some(_), Some(_)) => return Err("ambiguous resonator collections".into()),
        (Some(a), None) | (None, Some(a)) => {
            let entries = a.as_array().ok_or("expected resonator array")?;
            if entries.iter().any(|e| {
                e.get("c_p_provenance").is_some()
                    || e.get("mesh_err_pct").is_some()
                    || e.get("design").is_some()
                    || matches!(
                        e["domain"].as_str(),
                        Some("glass_interposer_rf" | "thermal_stack")
                    )
            }) {
                interface_b::validate(doc)?;
            }
            entries.as_slice()
        }
        _ => std::slice::from_ref(doc),
    };
    let mut selected = None;
    let mut wound = 0;
    for e in pool {
        if !e.is_object()
            || (e.get("id").is_some() && e.get("coil_id").is_some() && e["id"] != e["coil_id"])
        {
            return Err("invalid record or conflicting ids".into());
        }
        let name = e
            .get("id")
            .or_else(|| e.get("coil_id"))
            .and_then(Value::as_str);
        if e["domain"] != "wound_coil_1mhz" {
            continue;
        }
        if id.is_some() && id != name {
            if e["verified_by_exact_pde"] == true {
                winding(e, 27.)?;
            }
            continue;
        }
        wound += 1;
        if e["verified_by_exact_pde"] == true && selected.replace(e).is_some() {
            return Err("ambiguous verified coil".into());
        }
    }
    if id.is_some() && wound != 1 {
        return Err("need one matching wound coil".into());
    }
    selected.ok_or_else(|| "no verified wound coil".into())
}

#[doc = "Load one certified winding. Full frozen catalogs must also pass Engine 2 validation."]
pub fn load(doc: &Value, id: Option<&str>, temp_c: f64) -> Result<Coil> {
    winding(select(doc, id)?, temp_c)
}

fn winding(e: &Value, temp_c: f64) -> Result<Coil> {
    let f = number(e, "f_hz")?;
    let l = number(e, "l_h")?;
    let r = number(e, "r_ac_ohm")?;
    let dc = number(e, "r_dc_ohm")?;
    let c = number(e, "c_p_f")?;
    let q = number(e, "q_eff")?;
    let series_q = number(e, "q_winding")?;
    let srf = number(e, "f_srf_hz")?;
    number(e, "q_thermal_derated")?;
    let w = TAU * f;
    let x = w * l;
    if (f / 1e6 - 1.).abs() > 0.001
        || r < dc
        || srf <= f
        || (1. / (TAU * (l * c).sqrt()) / srf - 1.).abs() > 0.05
        || (series_q / (x / r) - 1.).abs() > 1e-6
        || !e["solver_err_pct"]
            .as_f64()
            .is_some_and(|v| (0.0..=5.).contains(&v))
    {
        return Err("invalid winding, SRF or solver error".into());
    }
    let seen = match e["q_eff_basis"].as_str() {
        Some("port_with_cp") => c,
        Some("winding_before_cp") => 0.,
        _ => return Err("invalid q_eff_basis".into()),
    };
    let denom = r * r + x * x;
    let conductance = r / denom;
    let extra = (x / denom - w * seen) / q - conductance;
    if !extra.is_finite()
        || conductance <= 0.
        || extra < -1e-6 * conductance
        || (e.get("c_p_provenance").is_some() && extra.abs() > 1e-6 * conductance)
    {
        return Err("inconsistent q_eff".into());
    }
    let reference = match e.get("temp_c") {
        None => 27.,
        Some(t) => t
            .as_f64()
            .filter(|t| t.is_finite() && *t > -273.15)
            .ok_or("invalid reference temperature")?,
    };
    let rac = r + dc * 0.00393 * (temp_c - reference);
    if !rac.is_finite() || rac <= 0. || temp_c <= -273.15 {
        return Err("invalid copper temperature".into());
    }
    Ok(Coil {
        l_h: l,
        rac_ohm: rac,
        rcore_ohm: if extra > 1e-6 * conductance {
            1. / extra
        } else {
            1e15
        },
        cp_f: c,
    })
}

#[doc = "Validate all domains and return the number of entries in a frozen catalog."]
pub fn check(doc: &Value) -> Result<usize> {
    interface_b::validate(doc)?;
    let entries = doc["entries"].as_array().ok_or("missing entries")?;
    for entry in entries.iter().filter(|e| e["domain"] == "wound_coil_1mhz") {
        winding(entry, 27.)?;
    }
    Ok(entries.len())
}
