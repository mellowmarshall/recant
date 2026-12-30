use super::{CornerKind, CornerLoad, MAX_EXACT_HZ, OscScreenSpec, TankInput};
use crate::Result;
use recant_em3d::Family;
use serde::Deserialize;
use serde_json::Value;

pub(crate) fn parse_scaled_decimal(raw: &str, exp10: i32) -> Result<f64> {
    let s = raw.trim();
    let val = s
        .parse::<f64>()
        .map_err(|_| format!("invalid decimal {raw:?}"))?;
    if !val.is_finite() || exp10 == 0 {
        return Ok(val);
    }
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(idx) => {
            let exp = s[idx + 1..]
                .parse::<i64>()
                .map_err(|_| format!("invalid exponent in {raw:?}"))?;
            (&s[..idx], exp)
        }
        None => (s, 0_i64),
    };
    let shifted = exp.saturating_add(i64::from(exp10));
    format!("{mantissa}e{shifted}")
        .parse::<f64>()
        .map_err(|_| format!("invalid scaled decimal {raw:?}"))
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n') {
        *i += 1;
    }
}

fn scan_json_string<'a>(s: &'a str, i: &mut usize) -> Option<&'a str> {
    let b = s.as_bytes();
    if *i >= b.len() || b[*i] != b'"' {
        return None;
    }
    let start = *i;
    *i += 1;
    while *i < b.len() {
        match b[*i] {
            b'\\' => {
                if *i + 1 >= b.len() {
                    return None;
                }
                *i += 2;
            }
            b'"' => {
                *i += 1;
                return Some(&s[start..*i]);
            }
            _ => *i += 1,
        }
    }
    None
}

fn skip_json_value(s: &str, i: &mut usize) {
    let b = s.as_bytes();
    skip_ws(b, i);
    if *i >= b.len() {
        return;
    }
    match b[*i] {
        b'"' => {
            let _ = scan_json_string(s, i);
        }
        b'{' | b'[' => {
            let mut depth = 0usize;
            while *i < b.len() {
                match b[*i] {
                    b'"' => {
                        if scan_json_string(s, i).is_none() {
                            return;
                        }
                    }
                    b'{' | b'[' => {
                        depth += 1;
                        *i += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.saturating_sub(1);
                        *i += 1;
                        if depth == 0 {
                            return;
                        }
                    }
                    _ => *i += 1,
                }
            }
        }
        _ => {
            while *i < b.len()
                && !matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n' | b',' | b'}' | b']')
            {
                *i += 1;
            }
        }
    }
}

fn scan_json_number_token<'a>(s: &'a str, i: &mut usize) -> Option<&'a str> {
    let b = s.as_bytes();
    skip_ws(b, i);
    let start = *i;
    while *i < b.len() && !matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n' | b',' | b'}' | b']') {
        *i += 1;
    }
    (*i > start).then_some(&s[start..*i])
}

fn extract_tank_tokens(raw: &str) -> (Option<&str>, Option<&str>) {
    let b = raw.as_bytes();
    let mut i = 0;
    skip_ws(b, &mut i);
    if i >= b.len() || b[i] != b'{' {
        return (None, None);
    }
    i += 1;
    loop {
        skip_ws(b, &mut i);
        if i >= b.len() || b[i] == b'}' {
            return (None, None);
        }
        let Some(key_raw) = scan_json_string(raw, &mut i) else {
            return (None, None);
        };
        let Ok(key) = serde_json::from_str::<String>(key_raw) else {
            return (None, None);
        };
        skip_ws(b, &mut i);
        if i >= b.len() || b[i] != b':' {
            return (None, None);
        }
        i += 1;
        skip_ws(b, &mut i);
        if key == "tank" && i < b.len() && b[i] == b'{' {
            i += 1;
            let (mut l_tok, mut c_tok) = (None, None);
            loop {
                skip_ws(b, &mut i);
                if i >= b.len() || b[i] == b'}' {
                    return (l_tok, c_tok);
                }
                let Some(tk_raw) = scan_json_string(raw, &mut i) else {
                    return (l_tok, c_tok);
                };
                let Ok(tk) = serde_json::from_str::<String>(tk_raw) else {
                    return (l_tok, c_tok);
                };
                skip_ws(b, &mut i);
                if i >= b.len() || b[i] != b':' {
                    return (l_tok, c_tok);
                }
                i += 1;
                match tk.as_str() {
                    "l_eff_h" => l_tok = scan_json_number_token(raw, &mut i),
                    "c_total_f" => c_tok = scan_json_number_token(raw, &mut i),
                    _ => skip_json_value(raw, &mut i),
                }
                skip_ws(b, &mut i);
                if i < b.len() && b[i] == b',' {
                    i += 1;
                }
            }
        } else {
            skip_json_value(raw, &mut i);
        }
        skip_ws(b, &mut i);
        if i < b.len() && b[i] == b',' {
            i += 1;
        }
    }
}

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
    family: String,
    plane: String,
    tank: RawTank,
    corners: [RawCorner; 3],
}

fn ensure_named_objects(raw: &str) -> Result<()> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("invalid spec JSON: {e}"))?;
    let obj = val
        .as_object()
        .ok_or("invalid spec JSON: top-level specification must be a JSON object")?;
    if !obj.get("tank").is_some_and(Value::is_object) {
        return Err("invalid spec JSON: tank must be a JSON object".into());
    }
    let corners = obj
        .get("corners")
        .and_then(Value::as_array)
        .ok_or("invalid spec JSON: corners must be an array of 3 JSON objects")?;
    if corners.len() != 3 || !corners.iter().all(Value::is_object) {
        return Err("invalid spec JSON: each corner entry must be a JSON object".into());
    }
    Ok(())
}

#[doc = "Parse a strict JSON oscillator screening specification, rejecting unknown or malformed fields."]
pub fn parse_spec_json(raw: &str) -> Result<OscScreenSpec> {
    ensure_named_objects(raw)?;
    let parsed: RawOscSpec =
        serde_json::from_str(raw).map_err(|e| format!("invalid spec JSON: {e}"))?;
    let node = OscNode::parse(&parsed.node)?;
    let family = Some(OscFamily::parse(&parsed.family)?);
    let plane = Some(OscPlane::parse(&parsed.plane)?);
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
    let (l_tok, c_tok) = extract_tank_tokens(raw);
    let exact_l_nh = l_tok
        .and_then(|t| parse_scaled_decimal(t, 9).ok())
        .filter(|v| v.is_finite())
        .map(|v| (tank.l_eff_h.to_bits(), v));
    let exact_c_pf = c_tok
        .and_then(|t| parse_scaled_decimal(t, 12).ok())
        .filter(|v| v.is_finite())
        .map(|v| (tank.c_total_f.to_bits(), v));
    Ok(OscScreenSpec {
        node,
        family,
        plane,
        gm_source: "explicit_spec".into(),
        load_provenance: "[U] EXPLICIT_SPEC".into(),
        tank,
        corners,
        exact_l_nh,
        exact_c_pf,
    })
}
