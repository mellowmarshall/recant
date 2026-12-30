use super::spec::parse_scaled_decimal;
use super::{
    CornerResult, FREQ_PULL_MODEL, OscFamily, OscNode, OscPlane, OscScreenReport, OscScreenSpec,
    calibrated_spec, parse_mhz_to_exact_hz, parse_spec_json, screen,
};
use crate::Result;
use recant_em3d::ReferencePlane;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
};

const MAX_SPEC_BYTES: u64 = 1_048_576;

const USAGE: &str =
    "recant-pss osc-screen (--spec FILE|- | --gm-start-ms G [--freq-mhz F] [--family air|pcb|package]
  [--plane keepout|solid] [--node gf180|gf22fdx] [--height-um H] [--thickness-um T]) [--lab-root DIR]
  Screen autonomous LC oscillator startup margin, loaded Q, linear small-signal LC pull and
  steady-state energy across TT, SS and FF corners. Fails closed if M_start < 1.5.
  Requires explicit --gm-start-ms in calibrated mode and explicit gm_start_s in --spec JSON.
  --height-um and --thickness-um require --plane solid.
  Uses the local lab.db when present. An explicit DIR must contain lab.db.";

impl CornerResult {
    fn json(&self) -> Value {
        json!({
            "corner": self.corner.as_str(),
            "temp_c": self.temp_c,
            "f_osc_hz": self.f_osc_hz,
            "freq_pull": self.freq_pull,
            "freq_pull_pct": self.freq_pull_pct,
            "freq_pull_ppm": self.freq_pull_ppm,
            "c_eff_f": self.c_eff_f,
            "r_p_tank_ohm": self.r_p_tank_ohm,
            "r_p_eff_ohm": self.r_p_eff_ohm,
            "q_loaded": self.q_loaded,
            "gm_start_s": self.gm_start_s,
            "gm_crit_s": self.gm_crit_s,
            "m_start": self.m_start,
            "startup_ok": self.startup_ok,
            "low_q_collapse_risk": self.low_q_collapse_risk,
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
        let gm_start_tt_s = self.corners.first().map(|c| c.gm_start_s);
        json!({
            "schema_version": "recant.osc_screen.v1",
            "node": self.node.as_str(),
            "family": self.family.map(OscFamily::as_str),
            "plane": self.plane.map(OscPlane::as_str),
            "gm_start_s": gm_start_tt_s,
            "gm_source": self.gm_source,
            "load_provenance": self.load_provenance,
            "freq_pull_model": FREQ_PULL_MODEL,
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
            "low_q_collapse_risk": self.low_q_collapse_risk,
            "corner_collapse_risk": self.corner_collapse_risk,
            "collapse_reasons": self.collapse_reasons,
            "corners": self.corners.iter().map(CornerResult::json).collect::<Vec<_>>()
        })
    }
}

fn read_spec(path: &str) -> Result<OscScreenSpec> {
    let text = if path == "-" {
        let mut buf = String::new();
        io::stdin()
            .take(MAX_SPEC_BYTES + 1)
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read stdin spec: {e}"))?;
        if buf.len() as u64 > MAX_SPEC_BYTES {
            return Err("stdin spec exceeds 1 MiB limit".into());
        }
        buf
    } else {
        let meta = fs::metadata(path).map_err(|e| format!("failed to stat {path}: {e}"))?;
        if !meta.is_file() {
            return Err(format!(
                "spec path {path} must be a regular file (refusing FIFO, directory or special file)"
            ));
        }
        if meta.len() > MAX_SPEC_BYTES {
            return Err(format!("spec file {path} exceeds 1 MiB limit"));
        }
        fs::read_to_string(path).map_err(|e| format!("failed to read {path}: {e}"))?
    };
    parse_spec_json(&text)
}

pub(crate) fn cli(mut args: impl Iterator<Item = String>) -> Result<String> {
    let mut spec_path = None;
    let mut freq_mhz_raw = None;
    let mut family = None;
    let mut plane_kind = None;
    let mut node_raw = None;
    let mut height_um_raw = None;
    let mut thickness_um_raw = None;
    let mut gm_start_ms_raw = None;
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
                    "--freq-mhz" if freq_mhz_raw.is_none() => freq_mhz_raw = Some(value),
                    "--family" if family.is_none() => family = Some(OscFamily::parse(&value)?),
                    "--plane" if plane_kind.is_none() => {
                        plane_kind = Some(OscPlane::parse(&value)?)
                    }
                    "--node" if node_raw.is_none() => node_raw = Some(value),
                    "--height-um" if height_um_raw.is_none() => height_um_raw = Some(value),
                    "--thickness-um" if thickness_um_raw.is_none() => {
                        thickness_um_raw = Some(value);
                    }
                    "--gm-start-ms" if gm_start_ms_raw.is_none() => gm_start_ms_raw = Some(value),
                    "--lab-root" if lab.is_none() => lab = Some(PathBuf::from(value)),
                    _ => return Err(format!("unknown or repeated option {key}")),
                }
            }
            _ => return Err(format!("unknown or repeated option {key}")),
        }
    }
    let spec = if let Some(path) = spec_path {
        if freq_mhz_raw.is_some()
            || family.is_some()
            || plane_kind.is_some()
            || node_raw.is_some()
            || height_um_raw.is_some()
            || thickness_um_raw.is_some()
            || gm_start_ms_raw.is_some()
        {
            return Err("cannot combine --spec with calibrated coil options".into());
        }
        read_spec(&path)?
    } else {
        let gm_raw = gm_start_ms_raw
            .ok_or("missing required --gm-start-ms <mS> for calibrated osc-screen mode")?;
        let gm_ms: f64 = gm_raw
            .trim()
            .parse()
            .map_err(|_| "invalid --gm-start-ms value")?;
        if !gm_ms.is_finite() || gm_ms <= 0.0 {
            return Err("--gm-start-ms must be positive finite".into());
        }
        let gm_start_s = parse_scaled_decimal(&gm_raw, -3)?;
        if !gm_start_s.is_finite() || gm_start_s <= 0.0 {
            return Err("--gm-start-ms must be positive finite".into());
        }
        let f_hz = match freq_mhz_raw.as_deref() {
            Some(raw) => parse_mhz_to_exact_hz(raw)?,
            None => 10_000_000,
        };
        let fam = family.unwrap_or(OscFamily::Package);
        let plane_mode = plane_kind.unwrap_or(OscPlane::KeepOut);
        if plane_mode != OscPlane::Solid && (height_um_raw.is_some() || thickness_um_raw.is_some())
        {
            return Err("--height-um and --thickness-um require --plane solid".into());
        }
        let plane = match plane_mode {
            OscPlane::KeepOut => ReferencePlane::KeepOut,
            OscPlane::Solid => {
                let default_h = if fam == OscFamily::Package {
                    250.0
                } else {
                    1600.0
                };
                let height_m = match height_um_raw {
                    Some(raw) => {
                        let h_um: f64 = raw
                            .trim()
                            .parse()
                            .map_err(|_| "invalid --height-um value")?;
                        if !h_um.is_finite() || h_um <= 0.0 {
                            return Err(
                                "--height-um and --thickness-um must be positive finite".into()
                            );
                        }
                        parse_scaled_decimal(&raw, -6)?
                    }
                    None => default_h / 1_000_000.0,
                };
                let thickness_m = match thickness_um_raw {
                    Some(raw) => {
                        let t_um: f64 = raw
                            .trim()
                            .parse()
                            .map_err(|_| "invalid --thickness-um value")?;
                        if !t_um.is_finite() || t_um <= 0.0 {
                            return Err(
                                "--height-um and --thickness-um must be positive finite".into()
                            );
                        }
                        parse_scaled_decimal(&raw, -6)?
                    }
                    None => 35.0 / 1_000_000.0,
                };
                if !height_m.is_finite()
                    || height_m <= 0.0
                    || !thickness_m.is_finite()
                    || thickness_m <= 0.0
                {
                    return Err("--height-um and --thickness-um must be positive finite".into());
                }
                ReferencePlane::SolidCopper {
                    height_m,
                    thickness_m,
                }
            }
        };
        let node = match node_raw.as_deref() {
            Some(raw) => OscNode::parse(raw)?,
            None => OscNode::Gf180,
        };
        let mut built = calibrated_spec(node, f_hz, fam, plane, gm_start_s)?;
        built.gm_source = "explicit_cli_gm_start_ms".into();
        built
    };
    let workspace = env::current_dir().map_err(|e| e.to_string())?;
    Ok(screen(&spec, &workspace, lab.as_deref())?
        .json()
        .to_string())
}
