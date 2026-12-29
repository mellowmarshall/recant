use super::{CodesignPoint, CodesignReport, CornerEnergy, Planes, Result, core, run_codesign};
use serde_json::{Value, json};
use std::{env, path::PathBuf};

impl CornerEnergy {
    fn json(&self) -> Value {
        json!({
            "corner":self.corner, "temp_c":self.temp_c, "bits":self.bits, "bit_errors":0,
            "rail_deviation_v":self.rail_deviation_v, "phase_err_deg":self.phase_err_deg,
            "phase_margin_deg":self.phase_margin_deg, "tellegen_pct":self.tellegen_pct,
            "c_clk_f":self.c_clk_f, "c_trim_f":self.c_trim_f,
            "e_core_fj":self.e_core_fj, "e_tree_fj":self.e_tree_fj,
            "e_tank_fj":self.e_tank_fj, "e_total_fj":self.e_total_fj,
            "cmos_ref_fj":self.cmos_ref_fj,"system_advantage_x":self.system_advantage_x
        })
    }
}

impl CodesignPoint {
    #[doc = "Return coil parameters and the three checked per-core energy budgets."]
    pub fn json(&self) -> Value {
        let mut out = json!({
            "source":self.source.json(), "f_hz":self.f_hz,
            "l_eff_nh":self.l_eff_nh, "q_eff":self.q_eff, "srf_mhz":self.srf_mhz,
            "r_plane_ohm":self.r_plane_ohm, "c_res_f":self.c_res_f,
            "i_reactive_rms_a":self.i_reactive_rms_a,
            "n_cores":self.n_cores, "e_stored_fj":self.e_stored_fj,
            "corners":self.corners.iter().map(CornerEnergy::json).collect::<Vec<_>>()
        });
        if let Some(d) = self.geometry {
            out["geometry"] = json!(d);
        }
        if let Some(worst) = self
            .corners
            .iter()
            .max_by(|a, b| a.e_total_fj.total_cmp(&b.e_total_fj))
        {
            out["worst_energy_corner"] = json!(worst.corner);
        }
        if let Some(worst) = self
            .corners
            .iter()
            .min_by(|a, b| a.phase_margin_deg.total_cmp(&b.phase_margin_deg))
        {
            out["worst_phase_corner"] = json!(worst.corner);
        }
        out
    }
}

impl CodesignReport {
    #[doc = "Return deterministic JSON without host, timing or laboratory metadata."]
    pub fn json(&self) -> Value {
        json!({
            "f_hz":self.f_hz, "circuit":"fredkin", "seed":5, "vdd_v":1.9,
            "steps":core::STEPS, "intervals":48, "phase_limit_deg":core::PHASE_LIMIT_DEG,
            "model":"driven sine, four parallel tanks, per-phase and per-corner lossless trim",
            "energy_basis":"fJ per core per clock, core plus tank only, excludes tree and driver",
            "em3d_basis":"geometry at 25 C ambient and 10 mA RMS winding current, catalog at certified conditions",
            "cmos_control":"GF180 static Q2, two Fredkin operations per clock, edges scaled to 0.2% of period",
            "cmos_reference":if self.cmos_interpolated {"period_interpolation"} else {"ngspice"},
            "points":self.points.iter().map(CodesignPoint::json).collect::<Vec<_>>(),
            "interface_b_off_frequency":self.off_frequency.iter().map(|(id,f)|json!({"id":id,"f_hz":f})).collect::<Vec<_>>()
        })
    }
}

pub(crate) fn cli(mut args: impl Iterator<Item = String>) -> Result<Value> {
    let mut mhz = None;
    let mut planes = None;
    let mut lab = None;
    while let Some(key) = args.next() {
        let value = args
            .next()
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .ok_or_else(|| format!("missing value for {key}"))?;
        match key.as_str() {
            "--freq-mhz" if mhz.is_none() => {
                mhz = Some(value.parse::<f64>().map_err(|_| "invalid frequency")?);
            }
            "--plane" if planes.is_none() => {
                planes = Some(match value.as_str() {
                    "keepout" => Planes::KeepOut,
                    "solid" => Planes::Solid,
                    "both" => Planes::Both,
                    _ => return Err("expected keepout, solid or both".into()),
                });
            }
            "--lab-root" if lab.is_none() => lab = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown or repeated option {key}")),
        }
    }
    let workspace = env::current_dir().map_err(|e| e.to_string())?;
    Ok(run_codesign(
        &workspace,
        mhz.unwrap_or(10.) * 1e6,
        planes.unwrap_or(Planes::Both),
        lab.as_deref(),
    )?
    .json())
}
