use super::{CornerKind, CornerLoad, MAX_EXACT_HZ, OscScreenSpec, TankInput};
use crate::Result;
use recant_em3d::Family;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[doc = "Validated and normalized semiconductor node label for oscillator screening."]
pub enum OscNode {
    #[doc = "GlobalFoundries GF180MCU 180 nm 5LM 9K node."]
    Gf180,
    #[doc = "GlobalFoundries 22FDX 22 nm FD-SOI node."]
    Gf22Fdx,
    #[doc = "User-supplied custom process node."]
    Custom,
}

impl OscNode {
    #[doc = "Canonical lowercase node identifier used in reports and recant-lab records."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gf180 => "gf180",
            Self::Gf22Fdx => "gf22fdx",
            Self::Custom => "custom",
        }
    }

    #[doc = "Parse and normalize a node label strictly against the supported allowlist."]
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "gf180" | "gf180mcu" => Ok(Self::Gf180),
            "gf22fdx" | "22nm" | "22fdx" => Ok(Self::Gf22Fdx),
            "custom" => Ok(Self::Custom),
            _ => Err(format!(
                "invalid node {s:?}, expected gf180, gf180mcu, gf22fdx, 22nm, 22fdx or custom"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[doc = "Validated resonator family label for oscillator screening."]
pub enum OscFamily {
    #[doc = "Single-layer air solenoid."]
    Air,
    #[doc = "Printed circuit board copper spiral."]
    Pcb,
    #[doc = "Package wire spiral."]
    Package,
}

impl OscFamily {
    #[doc = "Canonical family identifier matching recant-pss codesign and recant-lab."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Air => "Air",
            Self::Pcb => "Pcb",
            Self::Package => "Package",
        }
    }

    #[doc = "Parse a family label strictly against Air, Pcb or Package."]
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "air" => Ok(Self::Air),
            "pcb" => Ok(Self::Pcb),
            "package" => Ok(Self::Package),
            _ => Err(format!(
                "invalid family {s:?}, expected air, pcb or package"
            )),
        }
    }

    #[doc = "Convert to the corresponding recant-em3d winding family."]
    pub const fn em3d(self) -> Family {
        match self {
            Self::Air => Family::Air,
            Self::Pcb => Family::Pcb,
            Self::Package => Family::Package,
        }
    }

    #[doc = "Convert from a recant-em3d winding family, rejecting Chip."]
    pub fn try_from_em3d(family: Family) -> Result<Self> {
        match family {
            Family::Air => Ok(Self::Air),
            Family::Pcb => Ok(Self::Pcb),
            Family::Package => Ok(Self::Package),
            Family::Chip => Err("osc-screen supports Air, Pcb or Package families".into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[doc = "Validated magnetic reference plane label for oscillator screening."]
pub enum OscPlane {
    #[doc = "Magnetic keep-out."]
    KeepOut,
    #[doc = "Continuous solid copper plane."]
    Solid,
}

impl OscPlane {
    #[doc = "Canonical lowercase plane label."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeepOut => "keepout",
            Self::Solid => "solid",
        }
    }

    #[doc = "Parse a plane label strictly against keepout or solid."]
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "keepout" => Ok(Self::KeepOut),
            "solid" => Ok(Self::Solid),
            _ => Err(format!("invalid plane {s:?}, expected keepout or solid")),
        }
    }
}

#[doc = "Parse a decimal MHz CLI string into an exact positive integer Hz without float drift."]
pub fn parse_mhz_to_exact_hz(raw: &str) -> Result<u64> {
    let s = raw.trim();
    if s.is_empty()
        || s.starts_with('-')
        || s.starts_with('+')
        || s.contains(['e', 'E'])
        || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        return Err(format!(
            "invalid frequency {raw:?}: expected positive decimal MHz resolving to exact integer Hz"
        ));
    }
    let mut parts = s.split('.');
    let whole_str = parts.next().unwrap_or("");
    let frac_str = parts.next();
    if parts.next().is_some() || (whole_str.is_empty() && frac_str.is_none_or(str::is_empty)) {
        return Err(format!("invalid frequency {raw:?}"));
    }
    let whole: u128 = if whole_str.is_empty() {
        0
    } else {
        whole_str
            .parse()
            .map_err(|_| format!("invalid frequency {raw:?}"))?
    };
    let mut frac_hz: u128 = 0;
    if let Some(frac) = frac_str {
        if frac.is_empty() {
            return Err(format!("invalid frequency {raw:?}"));
        }
        let mut scale: u128 = 100_000;
        for (idx, b) in frac.bytes().enumerate() {
            let digit = u128::from(b - b'0');
            if idx < 6 {
                frac_hz += digit * scale;
                scale /= 10;
            } else if digit != 0 {
                return Err(format!(
                    "frequency {raw} MHz has fractional hertz; exact integer Hz required"
                ));
            }
        }
    }
    let total = whole
        .checked_mul(1_000_000)
        .and_then(|v| v.checked_add(frac_hz))
        .ok_or_else(|| format!("frequency {raw} MHz overflows integer Hz"))?;
    if total == 0 || total > u128::from(MAX_EXACT_HZ) {
        return Err(format!(
            "frequency {raw} MHz outside exact integer Hz range 1..={MAX_EXACT_HZ}"
        ));
    }
    Ok(total as u64)
}

fn default_phases() -> usize {
    4
}

fn default_n_cores() -> u64 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTank {
    l_eff_h: f64,
    c_total_f: f64,
    q_eff: f64,
    f_target_hz: u64,
    #[serde(default = "default_phases")]
    phases: usize,
    #[serde(default = "default_n_cores")]
    n_cores: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCorner {
    corner: String,
    temp_c: i32,
    r_on_eff_ohm: f64,
    c_core_f: f64,
    v_swing_v: f64,
    gm_start_s: f64,
    i_leak_a: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOscSpec {
    node: String,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    plane: Option<String>,
    tank: RawTank,
    corners: [RawCorner; 3],
}

#[doc = "Parse a strict JSON oscillator screening specification, rejecting unknown or malformed fields."]
pub fn parse_spec_json(raw: &str) -> Result<OscScreenSpec> {
    let parsed: RawOscSpec =
        serde_json::from_str(raw).map_err(|e| format!("invalid spec JSON: {e}"))?;
    let node = OscNode::parse(&parsed.node)?;
    let family = parsed.family.as_deref().map(OscFamily::parse).transpose()?;
    let plane = parsed.plane.as_deref().map(OscPlane::parse).transpose()?;
    let tank = TankInput {
        l_eff_h: parsed.tank.l_eff_h,
        c_total_f: parsed.tank.c_total_f,
        q_eff: parsed.tank.q_eff,
        f_target_hz: parsed.tank.f_target_hz,
        phases: parsed.tank.phases,
        n_cores: parsed.tank.n_cores,
    };
    tank.validate()?;
    let mut corners = Vec::with_capacity(3);
    for c in parsed.corners {
        let load = CornerLoad {
            corner: CornerKind::parse(&c.corner)?,
            temp_c: c.temp_c,
            r_on_eff_ohm: c.r_on_eff_ohm,
            c_core_f: c.c_core_f,
            v_swing_v: c.v_swing_v,
            gm_start_s: c.gm_start_s,
            i_leak_a: c.i_leak_a,
        };
        load.validate()?;
        corners.push(load);
    }
    let corners: [CornerLoad; 3] = corners
        .try_into()
        .map_err(|_| "expected exactly 3 corners")?;
    Ok(OscScreenSpec {
        node,
        family,
        plane,
        gm_source: "explicit_spec".into(),
        load_provenance: "[U] EXPLICIT_SPEC".into(),
        tank,
        corners,
    })
}
