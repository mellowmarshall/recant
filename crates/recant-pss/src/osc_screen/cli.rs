use super::{
    CornerKind, CornerLoad, CornerResult, OscScreenReport, OscScreenSpec, TankInput,
    calibrated_spec, screen,
};
use crate::Result;
use recant_em3d::{Family, ReferencePlane};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
};

const USAGE: &str =
    "recant-pss osc-screen [--spec FILE|-] [--freq-mhz F] [--family air|pcb|package]
  [--plane keepout|solid] [--node gf180|gf22fdx] [--height-um H] [--thickness-um T]
  [--gm-start-ms G] [--lab-root DIR]
  Screen autonomous LC oscillator startup margin, loaded Q, frequency pull and
  steady-state energy across TT, SS and FF corners. Fails closed if M_start < 1.5.
  Uses the local lab.db when present. An explicit DIR must contain lab.db.";

impl CornerResult {
    fn json(&self) -> Value {
        json!({
            "corner": self.corner.as_str(),
            "temp_c": self.temp_c,
            "f_osc_hz": self.f_osc_hz,
            "freq_pull": self.freq_pull,
            "freq_pull_ppm": self.freq_pull_ppm,
            "c_eff_f": self.c_eff_f,
            "r_p_tank_ohm": self.r_p_tank_ohm,
            "r_p_eff_ohm": self.r_p_eff_ohm,
            "q_loaded": self.q_loaded,
            "g_m_crit_s": self.g_m_crit_s,
            "m_start": self.m_start,
            "startup_ok": self.startup_ok,
            "hb_amplitude_ratio": self.hb_amplitude_ratio,
            "hb_residual": self.hb_residual,
            "e_core_ohmic_fj": self.e_core_ohmic_fj,
            "e_leakage_fj": self.e_leakage_fj,
            "e_tank_1q_fj": self.e_tank_1q_fj,
            "e_total_fj": self.e_total_fj,
            "corner_collapse_risk": self.corner_collapse_risk,
            "risk_reasons": self.risk_reasons
        })
    }
}

impl OscScreenReport {
    #[doc = "Return deterministic JSON for this oscillator margin screening report."]
    pub fn json(&self) -> Value {
        json!({
            "schema_version": "recant.osc_screen.v1",
            "node": self.node,
            "family": self.family,
            "plane": self.plane,
            "f_target_hz": self.f_target_hz,
            "tank": {
                "l_eff_h": self.tank.l_eff_h,
                "c_total_f": self.tank.c_total_f,
                "q_eff": self.tank.q_eff,
                "f_target_hz": self.tank.f_target_hz,
                "phases": self.tank.phases,
                "n_cores": self.tank.n_cores
            },
            "min_startup_margin": self.min_startup_margin,
            "worst_startup_corner": self.worst_startup_corner.as_str(),
            "worst_energy_corner": self.worst_energy_corner.as_str(),
            "max_abs_freq_pull": self.max_abs_freq_pull,
            "corner_freq_spread": self.corner_freq_spread,
            "startup_passed": self.startup_passed,
            "corner_collapse_risk": self.corner_collapse_risk,
            "collapse_reasons": self.collapse_reasons,
            "corners": self.corners.iter().map(CornerResult::json).collect::<Vec<_>>()
        })
    }
}

fn req_f64(v: &Value, key: &str) -> Result<f64> {
    v.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("missing or invalid numeric field {key}"))
}

fn req_i32(v: &Value, key: &str) -> Result<i32> {
    let n = v
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("missing or invalid integer field {key}"))?;
    i32::try_from(n).map_err(|_| format!("integer field {key} out of range"))
}

fn parse_spec_json(raw: &str) -> Result<OscScreenSpec> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("invalid spec JSON: {e}"))?;
    let tank_v = v.get("tank").ok_or("missing tank object")?;
    let tank = TankInput {
        l_eff_h: req_f64(tank_v, "l_eff_h")?,
        c_total_f: req_f64(tank_v, "c_total_f")?,
        q_eff: req_f64(tank_v, "q_eff")?,
        f_target_hz: req_f64(tank_v, "f_target_hz")?,
        phases: tank_v
            .get("phases")
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).map_err(|_| "invalid phases"))
            .transpose()?
            .unwrap_or(4),
        n_cores: tank_v.get("n_cores").and_then(Value::as_u64).unwrap_or(1),
    };
    let arr = v
        .get("corners")
        .and_then(Value::as_array)
        .ok_or("missing corners array")?;
    if arr.len() != 3 {
        return Err("corners array must contain exactly 3 entries (TT, SS, FF)".into());
    }
    let mut parsed = Vec::with_capacity(3);
    for item in arr {
        let name = item
            .get("corner")
            .and_then(Value::as_str)
            .ok_or("missing corner name")?;
        parsed.push(CornerLoad {
            corner: CornerKind::parse(name)?,
            temp_c: req_i32(item, "temp_c")?,
            r_on_eff_ohm: req_f64(item, "r_on_eff_ohm")?,
            c_core_f: req_f64(item, "c_core_f")?,
            v_swing_v: req_f64(item, "v_swing_v")?,
            g_m_start_s: req_f64(item, "g_m_start_s")?,
            i_leak_a: req_f64(item, "i_leak_a")?,
        });
    }
    let corners: [CornerLoad; 3] = parsed
        .try_into()
        .map_err(|_| "expected exactly 3 corners")?;
    Ok(OscScreenSpec {
        node: v
            .get("node")
            .and_then(Value::as_str)
            .unwrap_or("custom")
            .to_owned(),
        family: v.get("family").and_then(Value::as_str).map(str::to_owned),
        plane: v.get("plane").and_then(Value::as_str).map(str::to_owned),
        tank,
        corners,
    })
}

fn read_spec(path: &str) -> Result<OscScreenSpec> {
    let text = if path == "-" {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read stdin spec: {e}"))?;
        buf
    } else {
        fs::read_to_string(path).map_err(|e| format!("failed to read {path}: {e}"))?
    };
    parse_spec_json(&text)
}

pub(crate) fn cli(mut args: impl Iterator<Item = String>) -> Result<String> {
    let mut spec_path = None;
    let mut mhz = None;
    let mut family = None;
    let mut plane_kind = None;
    let mut node = None;
    let mut height_um = None;
    let mut thickness_um = None;
    let mut gm_start_ms = None;
    let mut lab = None;
    while let Some(key) = args.next() {
        match key.as_str() {
            "-h" | "--help" => return Ok(USAGE.into()),
            "--spec" | "--freq-mhz" | "--family" | "--plane" | "--node" | "--height-um"
            | "--thickness-um" | "--gm-start-ms" | "--lab-root" => {
                let value = args
                    .next()
                    .filter(|s| !s.is_empty() && (s == "-" || !s.starts_with('-')))
                    .ok_or_else(|| format!("missing value for {key}"))?;
                match key.as_str() {
                    "--spec" if spec_path.is_none() => spec_path = Some(value),
                    "--freq-mhz" if mhz.is_none() => {
                        mhz = Some(value.parse::<f64>().map_err(|_| "invalid frequency")?);
                    }
                    "--family" if family.is_none() => {
                        family = Some(match value.to_ascii_lowercase().as_str() {
                            "air" => Family::Air,
                            "pcb" => Family::Pcb,
                            "package" => Family::Package,
                            _ => return Err("expected air, pcb or package".into()),
                        });
                    }
                    "--plane" if plane_kind.is_none() => {
                        plane_kind = Some(match value.to_ascii_lowercase().as_str() {
                            "keepout" => false,
                            "solid" => true,
                            _ => return Err("expected keepout or solid".into()),
                        });
                    }
                    "--node" if node.is_none() => node = Some(value),
                    "--height-um" if height_um.is_none() => {
                        height_um = Some(value.parse::<f64>().map_err(|_| "invalid height")?);
                    }
                    "--thickness-um" if thickness_um.is_none() => {
                        thickness_um = Some(value.parse::<f64>().map_err(|_| "invalid thickness")?);
                    }
                    "--gm-start-ms" if gm_start_ms.is_none() => {
                        gm_start_ms = Some(value.parse::<f64>().map_err(|_| "invalid gm_start")?);
                    }
                    "--lab-root" if lab.is_none() => lab = Some(PathBuf::from(value)),
                    _ => return Err(format!("unknown or repeated option {key}")),
                }
            }
            _ => return Err(format!("unknown or repeated option {key}")),
        }
    }
    let spec = if let Some(path) = spec_path {
        if mhz.is_some()
            || family.is_some()
            || plane_kind.is_some()
            || node.is_some()
            || height_um.is_some()
            || thickness_um.is_some()
            || gm_start_ms.is_some()
        {
            return Err("cannot combine --spec with calibrated coil options".into());
        }
        read_spec(&path)?
    } else {
        let f_mhz = mhz.unwrap_or(10.0);
        if !f_mhz.is_finite() || f_mhz <= 0.0 {
            return Err("invalid frequency".into());
        }
        let f_hz = (f_mhz * 1e6).round();
        let fam = family.unwrap_or(Family::Package);
        let solid = plane_kind.unwrap_or(false);
        let plane = if solid {
            let default_h = if fam == Family::Package {
                250.0
            } else {
                1600.0
            };
            ReferencePlane::SolidCopper {
                height_m: height_um.unwrap_or(default_h) * 1e-6,
                thickness_m: thickness_um.unwrap_or(35.0) * 1e-6,
            }
        } else {
            ReferencePlane::KeepOut
        };
        let gm_s = gm_start_ms.map(|v| v * 1e-3);
        calibrated_spec(node.as_deref().unwrap_or("gf180"), f_hz, fam, plane, gm_s)?
    };
    let workspace = env::current_dir().map_err(|e| e.to_string())?;
    Ok(screen(&spec, &workspace, lab.as_deref())?
        .json()
        .to_string())
}
