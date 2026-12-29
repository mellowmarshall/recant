use super::{CoilSource, Result};
use recant_em3d::{Family, Geometry, ReferencePlane, Search, evaluate_with_plane};
use serde_json::{Value, json};
use std::f64::consts::TAU;

pub(super) struct Coil {
    pub source: CoilSource,
    pub geometry: Option<Geometry>,
    pub l_eff_h: f64,
    pub q_eff: f64,
    pub srf_hz: f64,
    pub r_plane_ohm: f64,
}

pub(super) fn qualified(grid: &[Search], family: Family) -> Result<Geometry> {
    grid.iter()
        .find(|s| s.family == family)
        .and_then(|s| s.best.as_ref())
        .map(|p| p.design)
        .ok_or_else(|| format!("no qualified {family:?} coil"))
}

impl Coil {
    #[doc = "Refer the shunted winding to a parallel tank at the drive frequency."]
    #[doc = "For port admittance G - jB, B = Q_eff G and L_eff = 1/(omega B)."]
    #[doc = "This includes the winding capacitance exactly once, including the chip substrate."]
    pub fn physical(source: CoilSource, grid: &[Search], hz: f64) -> Result<Self> {
        let (geometry, plane) = match source {
            CoilSource::Qualified { family, plane } => (qualified(grid, family)?, plane),
            CoilSource::Custom { geometry, plane } => (geometry, plane),
            CoilSource::CertifiedInterfaceB { .. } => {
                return Err("expected winding geometry".into());
            }
        };
        let p = evaluate_with_plane(geometry, hz, plane)?;
        let w = TAU * hz;
        let g = p.r_ac_ohm / (p.r_ac_ohm.powi(2) + (w * p.l_h).powi(2)) + p.g_loss_s;
        Self {
            source,
            geometry: Some(geometry),
            l_eff_h: (w * p.q_eff * g).recip(),
            q_eff: p.q_eff,
            srf_hz: p.f_srf_hz,
            r_plane_ohm: p.r_plane_ohm,
        }
        .validate(hz)
    }

    pub fn certified(entry: &Value, hz: f64) -> Result<Self> {
        if entry["f_hz"].as_f64() != Some(hz) {
            return Err("Interface B frequency mismatch".into());
        }
        let number = |key: &str| entry[key].as_f64().ok_or("missing Interface B value");
        let w = TAU * hz;
        let x = w * number("l_h")?;
        let r = number("r_ac_ohm")?;
        let b = x / (r * r + x * x) - w * number("c_p_f")?;
        Self {
            source: CoilSource::CertifiedInterfaceB {
                id: entry["id"].as_str().ok_or("missing Interface B id")?.into(),
            },
            geometry: None,
            l_eff_h: (w * b).recip(),
            q_eff: number("q_eff")?,
            srf_hz: number("f_srf_hz")?,
            r_plane_ohm: 0.,
        }
        .validate(hz)
    }

    pub(super) fn validate(self, hz: f64) -> Result<Self> {
        if ![self.l_eff_h, self.q_eff, self.srf_hz]
            .into_iter()
            .all(super::positive)
            || !self.r_plane_ohm.is_finite()
            || self.r_plane_ohm < 0.
        {
            return Err("invalid coil inductance, quality factor, SRF or plane resistance".into());
        }
        if self.srf_hz <= 2. * hz {
            return Err("coil SRF must exceed twice the operating frequency".into());
        }
        Ok(self)
    }
}

fn family_name(family: Family) -> &'static str {
    match family {
        Family::Air => "Air",
        Family::Pcb => "Pcb",
        Family::Package => "Package",
        Family::Chip => "Chip",
    }
}

fn plane_name(plane: &ReferencePlane) -> &'static str {
    match plane {
        ReferencePlane::KeepOut => "keepout",
        ReferencePlane::SolidCopper { .. } => "solid",
    }
}

impl CoilSource {
    pub(super) fn screen_labels(&self) -> (&'static str, &'static str) {
        match self {
            Self::Qualified { family, plane } => (family_name(*family), plane_name(plane)),
            Self::Custom { geometry, plane } => (family_name(geometry.family), plane_name(plane)),
            Self::CertifiedInterfaceB { .. } => ("InterfaceB", "keepout"),
        }
    }

    pub(super) fn json(&self) -> Value {
        let (kind, family, plane) = match self {
            Self::Qualified { family, plane } => ("qualified", *family, plane),
            Self::Custom { geometry, plane } => ("custom", geometry.family, plane),
            Self::CertifiedInterfaceB { id } => return json!({"kind":"interface_b","id":id}),
        };
        match plane {
            ReferencePlane::KeepOut => json!({"kind":kind,"family":family,"plane":"keepout"}),
            ReferencePlane::SolidCopper {
                height_m,
                thickness_m,
            } => json!({
                "kind":kind, "family":family, "plane":"solid",
                "height_m":height_m, "thickness_m":thickness_m
            }),
        }
    }
}

pub(super) fn catalog() -> Result<Vec<Value>> {
    let mut catalog = recant_em3d::interface_b::export()?;
    match catalog["entries"].take() {
        Value::Array(entries) => Ok(entries),
        _ => Err("missing Interface B entries".into()),
    }
}
