#![doc = "Frozen Interface B catalog. Glass and thermal entries use archived FastHenry series impedances. Export recomputes capacitance and response without running FastHenry."]
use crate::{
    Result, Stack, catalog::*, coil_fem::Prepared, glass::Caps, positive, solve_stack, srf,
};
use serde_json::{Value, json};
use std::f64::consts::TAU;

const SCHEMA: &str = "recant.em3d_resonator.v1";
const WOUND: &str = "wound_coil_1mhz";
const SPIRAL: &str = "glass_interposer_rf";
const THERMAL: &str = "thermal_stack";
const CAP: &str = "axisymmetric_electrostatic_fem";
const RF_CAP: &str = "axisymmetric_spiral_and_2d_overlap_fem";

fn rounded(x: f64) -> f64 {
    (x * 1000.).round_ties_even() / 1000.
}

fn wound(i: usize) -> Result<Value> {
    let d = coil(i, 1e6);
    let prepared = Prepared::new(&d)?;
    let v = prepared.at(d.freq_hz, 25., false)?;
    let design = winding_design(&d);
    let hot = prepared.at(d.freq_hz, 65., false)?;
    let mut entry = json!({
        "domain": WOUND,
        "id": COIL_IDS[i],
        "f_hz": d.freq_hz,
        "l_h": v.l_h,
        "r_ac_ohm": v.r_ac_ohm,
        "r_dc_ohm": v.r_dc_ohm,
        "c_p_f": v.c_p_f,
        "q_eff": v.q_eff,
        "q_winding": v.q_winding,
        "q_eff_basis": "port_with_cp",
        "f_srf_hz": v.f_srf_hz,
        "delta_t_k": v.delta_t_k,
        "q_thermal_derated": rounded(hot.q_eff),
        "c_p_provenance": CAP,
        "design": design
    });
    if d.material != "air" {
        entry["q_worst_core_loss"] = json!(rounded(prepared.at(d.freq_hz, 25., true)?.q_eff));
    }
    Ok(entry)
}

fn glass(i: usize, c: Caps) -> Result<Value> {
    let d = spiral(i);
    let f = d.mhz as f64 * 1e6;
    let port = c.evaluate(f, FASTHENRY_X_R_DC_OHM[2 * i])?;
    let hot = c.evaluate(f, FASTHENRY_X_R_DC_OHM[2 * i + 1])?;
    Ok(json!({
        "domain": SPIRAL,
        "id": format!("glass_rf_opt_{}_{}mhz", i + 1, d.mhz),
        "f_hz": f,
        "l_h": port.l,
        "l_eff_h": port.effective_l,
        "r_ac_ohm": port.r,
        "r_eff_ohm": port.effective_r,
        "r_dc_ohm": port.dc,
        "c_p_f": c.total,
        "q_eff": port.q,
        "q_eff_basis": "port_with_cp",
        "q_winding": port.winding,
        "f_srf_hz": port.resonance,
        "delta_t_k": 40.0,
        "q_thermal_derated": rounded(hot.q),
        "c_p_provenance": RF_CAP,
        "design": d.design()
    }))
}

fn thermal(i: usize, c: Caps, q: f64) -> Result<Value> {
    let tiers = i + 8;
    let fraction = [0.0609, 0.0708, 0.079, 0.0888, 0.0977][i];
    let d = Stack {
        tiers,
        si_thick_um: 16.64,
        beol_bond_thick_um: 6.73,
        tsv_area_frac: fraction,
        h_sink_w_m2k: 22210.,
        p_circ_per_tier_w: 24.,
        q_tank_ref: q,
        ..Stack::default()
    };
    let t = solve_stack(&d, 6)?;
    let port = c.evaluate(5e8, FASTHENRY_X_R_DC_OHM[10 + i])?;
    Ok(json!({
        "domain": THERMAL,
        "id": format!("thermal_stack_{tiers}tier_opt_{}", i + 1),
        "f_hz": 5e8,
        "l_h": port.l,
        "r_ac_ohm": port.r,
        "r_eff_ohm": port.effective_r,
        "r_dc_ohm": port.dc,
        "c_p_f": c.total,
        "q_eff": q,
        "q_eff_basis": "port_with_cp_at_25c",
        "q_winding": port.winding,
        "f_srf_hz": port.resonance,
        "delta_t_k": t.max_dt_k,
        "q_thermal_derated": port.q,
        "c_p_provenance": RF_CAP,
        "tier_detune_spread_ppm": t.tier_detune_spread_ppm,
        "max_abs_detune_ppm": t.max_abs_detune_ppm,
        "lock_margin_rel": t.lock_margin_rel,
        "lock_margin_abs": t.lock_margin_abs,
        "fixed_workload_spec": {
            "p_circ_per_tier_w": d.p_circ_per_tier_w,
            "p_active_per_tier_w": d.p_active_per_tier_w,
            "hotspot_ratio": d.hotspot_ratio,
            "q_tank_ref_25c": q
        },
        "design": {
            "tiers": tiers,
            "si_thick_um": d.si_thick_um,
            "beol_bond_thick_um": d.beol_bond_thick_um,
            "tsv_area_frac": fraction,
            "h_sink_w_m2k": d.h_sink_w_m2k
        }
    }))
}

fn number(e: &Value, key: &str) -> Result<f64> {
    e[key]
        .as_f64()
        .filter(|v| positive(*v))
        .ok_or("invalid resonator value")
}

fn physics(e: &Value) -> Result<()> {
    let f = number(e, "f_hz")?;
    let l = number(e, "l_h")?;
    let r = number(e, "r_ac_ohm")?;
    let c = number(e, "c_p_f")?;
    let q = number(e, "q_eff")?;
    let winding = number(e, "q_winding")?;
    let resonance = number(e, "f_srf_hz")?;
    let w = TAU * f;
    let x = w * l;
    if !positive(x)
        || resonance <= f
        || r < number(e, "r_dc_ohm")?
        || (resonance / srf(l, c, r)? - 1.).abs() > 1e-9
        || (x / r / winding - 1.).abs() > 1e-9
    {
        return Err("invalid series Q or SRF");
    }
    let hot = number(e, "q_thermal_derated")?;
    let (basis, cap) = match e["domain"].as_str() {
        Some(WOUND) => {
            let denom = r * r + x * x;
            let q_port = (x / denom - w * c) / (r / denom);
            if !positive(q_port)
                || (q_port / q - 1.).abs() > 1e-6
                || (q / winding - (1. - (f / resonance).powi(2))).abs() > 1e-9
            {
                return Err("wound port Q mismatch");
            }
            ("port_with_cp", CAP)
        }
        Some(SPIRAL) => {
            if (w * number(e, "l_eff_h")? / number(e, "r_eff_ohm")? / q - 1.).abs() > 1e-9 {
                return Err("glass port Q mismatch");
            }
            ("port_with_cp", RF_CAP)
        }
        Some(THERMAL) => {
            if q != number(&e["fixed_workload_spec"], "q_tank_ref_25c")? || hot >= winding {
                return Err("thermal Q basis mismatch");
            }
            ("port_with_cp_at_25c", RF_CAP)
        }
        _ => return Err("unknown domain"),
    };
    if e["q_eff_basis"] != basis
        || e["c_p_provenance"] != cap
        || e["verified_by_exact_pde"] != true
        || !e["solver_err_pct"]
            .as_f64()
            .is_some_and(|v| (0.0..3.).contains(&v))
        || !e["mesh_err_pct"]
            .as_f64()
            .is_some_and(|v| (0.0..2.).contains(&v))
    {
        return Err("invalid Interface B certification");
    }
    Ok(())
}

#[doc = "Recompute the frozen catalog from its geometry, signoff metadata and FastHenry series impedances."]
pub fn export() -> Result<Value> {
    let mut entries = (0..6).map(wound).collect::<Result<Vec<_>>>()?;
    let caps = (0..5)
        .map(|i| spiral(i).capacitance())
        .collect::<Result<Vec<_>>>()?;
    for (i, &c) in caps.iter().enumerate() {
        entries.push(glass(i, c)?);
    }
    let q = rounded(number(&entries[7], "q_eff")?);
    for i in 0..5 {
        entries.push(thermal(i, caps[1], q)?);
    }
    for (entry, [error, mesh]) in entries.iter_mut().zip(SIGNOFF_MESH_PCT) {
        entry["solver_err_pct"] = json!(error);
        entry["mesh_err_pct"] = json!(mesh);
        entry["verified_by_exact_pde"] = json!(true);
        physics(entry)?;
    }
    Ok(json!({
        "schema_version": SCHEMA,
        "entries": entries
    }))
}

fn matches_reference(input: &Value, reference: &Value) -> bool {
    match (input, reference) {
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && b.iter()
                    .all(|(key, v)| a.get(key).is_some_and(|x| matches_reference(x, v)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| matches_reference(x, y))
        }
        (Value::Number(a), Value::Number(b)) if b.is_f64() => a
            .as_f64()
            .zip(b.as_f64())
            .is_some_and(|(x, y)| (x - y).abs() <= 1e-8 * y.abs()),
        _ => input == reference,
    }
}

#[doc = "Check all fields and operating points of a frozen Interface B catalog."]
pub fn validate(input: &Value) -> Result<()> {
    let entries = input["entries"].as_array().ok_or("missing entries")?;
    if input["schema_version"] != SCHEMA || entries.len() != 16 {
        return Err("invalid Interface B catalog");
    }
    for entry in entries {
        physics(entry)?;
    }
    let reference = export()?;
    if !matches_reference(input, &reference) {
        return Err("catalog differs from frozen Interface B");
    }
    Ok(())
}

#[doc = "Select the highest-Q wound design with threefold resonance headroom at each frequency."]
pub fn sweep(frequencies: &[f64]) -> Result<Vec<Value>> {
    if frequencies.is_empty() || frequencies.iter().any(|f| !(5e5..=5e8).contains(f)) {
        return Err("invalid sweep frequency");
    }
    let coils: Vec<_> = (0..6).map(|i| coil(i, frequencies[0])).collect();
    let prepared = coils
        .iter()
        .map(Prepared::new)
        .collect::<Result<Vec<_>>>()?;
    frequencies
        .iter()
        .map(|&f| {
            let mut best = None;
            let mut score = 0.;
            for (i, wind) in prepared.iter().enumerate() {
                let v = match wind.at(f, 25., false) {
                    Ok(v) => v,
                    Err("winding at or above resonance" | "invalid or overdamped resonator") => {
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                if v.f_srf_hz >= 3. * f && v.q_eff > score {
                    score = v.q_eff;
                    best = Some(json!({
                        "index": i,
                        "q_eff": score,
                        "l_h": v.l_h,
                        "f_srf_hz": v.f_srf_hz
                    }));
                }
            }
            best.ok_or("no wound design meets the SRF margin")
        })
        .collect()
}
