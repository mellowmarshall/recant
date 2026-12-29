use crate::{
    Result,
    coils::{self, Coil},
    raw::{JSON_LIMIT, read_bounded},
};
use serde::Deserialize;
use serde_json::Value;
use sha2::Digest;
use std::path::PathBuf;

#[derive(Default, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stimulus {
    #[default]
    Active,
    AllZero,
}

#[derive(Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tank {
    None,
    Four,
    Pair,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeckOnlyField {
    Vio,
    Rows,
    Steps,
    Method,
    Options,
    StarOffsetV,
    Abstol,
    Park,
    Pump,
    Release,
    TrimCode,
    CoreMatchPf,
    DirReqGateP0Low,
    Observer,
    AggressorS,
    DriveGain,
    EsdUm2,
    EsdOhm,
    Sentinel,
    WellOhm,
    NetlistVariant,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Case {
    pub tag: String,
    pub vdd: f64,
    pub freq_hz: f64,
    pub cycles: f64,
    pub enable_s: f64,
    pub ramp_s: f64,
    pub launch: String,
    pub reverse_s: f64,
    #[serde(default)]
    pub endurance_required: bool,
    #[serde(default)]
    pub min_cycles: usize,
    #[serde(default)]
    pub stimulus: Stimulus,
    #[serde(default = "default_quad")]
    pub quad_limit_deg: f64,
    pub tank: Tank,
    pub coil: String,
    pub coil_json: Option<PathBuf>,
    pub coil_id: Option<String>,
    pub coil_h: f64,
    pub coil_loss: f64,
    pub temp: Option<f64>,
    pub corner: String,
    pub coupling: f64,
    pub interwinding_pf: f64,
    pub board_pdn: bool,
    pub supply_ohm: f64,
    pub supply_h: f64,
    pub bulk_esr_ohm: f64,
    pub bulk_f: f64,
    pub vio_ohm: f64,
    pub star_ohm: f64,
    pub star_drive_ohm: f64,
    pub star_release_s: f64,
    pub star_settled_v: Option<f64>,
    pub trace_mm: f64,
    pub jumper: bool,
    pub board_trim_pf: [f64; 4],
    pub drive: bool,
    pub drive_ohm: f64,
    pub shunt_ohm: f64,
    pub probes: Vec<(String, String)>,
    pub aggressor: bool,
    pub crossbar: bool,
    pub wire_mm: f64,
    pub wire_pitch_mm: f64,
    pub wire_ohm: f64,
    pub epad: bool,
    pub decap_core_pf: f64,
    pub decap_pilot_pf: f64,
}

fn default_quad() -> f64 {
    15.
}

fn reject_nonfinite(value: &Value) -> Result<()> {
    match value {
        Value::Number(n) => {
            let raw = n.as_str();
            let finite = if !raw.contains(['.', 'e', 'E']) {
                raw.parse::<u64>().is_ok()
                    || raw.parse::<i64>().is_ok()
                    || raw.parse::<f64>().is_ok_and(f64::is_finite)
            } else {
                raw.parse::<f64>().is_ok_and(f64::is_finite)
            };
            if !finite {
                return Err("non-finite case number".into());
            }
        }
        Value::Array(items) => {
            for item in items {
                reject_nonfinite(item)?;
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                reject_nonfinite(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

impl Case {
    pub fn parse(mut settings: Value) -> Result<Self> {
        reject_nonfinite(&settings)?;
        let fields = settings.as_object_mut().ok_or("expected case object")?;
        fields.retain(|key, _| DeckOnlyField::deserialize(Value::String(key.clone())).is_err());
        let case: Self = serde_json::from_value(settings)?;
        case.validate()?;
        Ok(case)
    }

    pub fn gated(&self) -> bool {
        self.endurance_required || self.stimulus == Stimulus::AllZero
    }
    fn validate(&self) -> Result<()> {
        let scalars = [
            self.vdd,
            self.freq_hz,
            self.cycles,
            self.enable_s,
            self.ramp_s,
            self.reverse_s,
            self.quad_limit_deg,
            self.coil_h,
            self.coil_loss,
            self.coupling,
            self.interwinding_pf,
            self.supply_ohm,
            self.supply_h,
            self.bulk_esr_ohm,
            self.bulk_f,
            self.vio_ohm,
            self.star_ohm,
            self.star_drive_ohm,
            self.star_release_s,
            self.trace_mm,
            self.drive_ohm,
            self.shunt_ohm,
            self.wire_mm,
            self.wire_pitch_mm,
            self.wire_ohm,
            self.decap_core_pf,
            self.decap_pilot_pf,
        ];
        if !scalars.into_iter().all(f64::is_finite)
            || !self.board_trim_pf.into_iter().all(f64::is_finite)
            || self.temp.is_some_and(|t| !t.is_finite())
            || self.star_settled_v.is_some_and(|v| !v.is_finite())
            || self.vdd <= 0.
            || self.freq_hz <= 0.
            || self.cycles <= 0.
            || self.enable_s < 0.
            || self.ramp_s < 0.
            || !matches!(self.launch.as_str(), "oneshot" | "edge")
            || self.quad_limit_deg < 0.
            || self.coil_loss <= 0.
            || self.star_drive_ohm < 0.
            || !(0.0..1.).contains(&self.coupling)
            || self.wire_pitch_mm <= 0.
            || self.board_trim_pf.iter().any(|x| *x < 0.)
            || self
                .star_settled_v
                .is_some_and(|v| v <= 0. || v >= self.vdd)
            || self.reverse_s < 0.
            || self.reverse_s < 1e-3 && (!self.crossbar || self.drive)
        {
            return Err("invalid capture case".into());
        }
        Ok(())
    }
    pub fn winding(&self, hash: &mut sha2::Sha256) -> Result<Option<Coil>> {
        if self.tank == Tank::None {
            return Ok(None);
        }
        let temp = self.temp.unwrap_or(match self.corner.as_str() {
            "TT" => 27.,
            "FF" => 125.,
            "SS" => -40.,
            _ => return Err("unknown corner".into()),
        });
        let mut coil = if let Some(path) = &self.coil_json {
            let contents = read_bounded(path, JSON_LIMIT)?;
            hash.update(sha2::Sha256::digest(&contents));
            let doc = serde_json::from_slice(&contents)?;
            coils::load(&doc, self.coil_id.as_deref(), temp)?
        } else {
            crate::wind::design(&self.coil, self.coil_h, temp)?
        };
        coil.rac_ohm *= self.coil_loss;
        coil.rcore_ohm /= self.coil_loss;
        Ok(Some(coil))
    }
}
