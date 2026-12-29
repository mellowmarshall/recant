#![doc = "GlobalFoundries GF180MCU 5LM 9K 3.3V design rules parser (`rules/gf180mcu.rules`)."]

use std::collections::BTreeMap;

use crate::rules::{Dbu, Layer};

const MAX_RULES_BYTES: usize = 64 * 1024;
const MAX_RULES_KEYS: usize = 256;
const MAX_DECIMAL_LEN: usize = 24;
const MAX_FRAC_DIGITS: usize = 9;

#[doc = "Embedded GF180MCU 5LM 9K 3.3V PDK design rule file."]
pub const GF180MCU: &str = include_str!("../rules/gf180mcu.rules");

#[doc = "Official GF180MCU 5LM 9K 3.3V GDSII drawing, marker, and label layers."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gf180Layers {
    #[doc = "PR_bndry (0/0)."]
    pub boundary: Layer,
    #[doc = "Nwell (21/0)."]
    pub nwell: Layer,
    #[doc = "COMP active diffusion (22/0)."]
    pub comp: Layer,
    #[doc = "Poly2 3.3V transistor gate (30/0)."]
    pub poly2: Layer,
    #[doc = "Pplus implant (31/0)."]
    pub pplus: Layer,
    #[doc = "Nplus implant (32/0)."]
    pub nplus: Layer,
    #[doc = "Contact (33/0)."]
    pub contact: Layer,
    #[doc = "Metal1 (34/0)."]
    pub m1: Layer,
    #[doc = "Via1 (35/0)."]
    pub v1: Layer,
    #[doc = "Metal2 (36/0)."]
    pub m2: Layer,
    #[doc = "Via2 (38/0)."]
    pub v2: Layer,
    #[doc = "Metal3 (42/0)."]
    pub m3: Layer,
    #[doc = "Via3 (40/0)."]
    pub v3: Layer,
    #[doc = "Metal4 (46/0)."]
    pub m4: Layer,
    #[doc = "Via4 (41/0)."]
    pub v4: Layer,
    #[doc = "Metal5 9K TopMetal (81/0)."]
    pub m5: Layer,
    #[doc = "FuseTop MIM top plate (75/0)."]
    pub fusetop: Layer,
    #[doc = "CAP_MK MIM capacitor recognition marker (117/5)."]
    pub cap_mk: Layer,
    #[doc = "Metal1 label/pin (34/10)."]
    pub m1_pin: Layer,
    #[doc = "Metal2 label/pin (36/10)."]
    pub m2_pin: Layer,
    #[doc = "Metal3 label/pin (42/10)."]
    pub m3_pin: Layer,
    #[doc = "Metal4 label/pin (46/10)."]
    pub m4_pin: Layer,
    #[doc = "Metal5 label/pin (81/10)."]
    pub m5_pin: Layer,
}

#[doc = "Parsed GF180MCU 5LM 9K 3.3V design rules with all lengths in positive integer database units."]
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub struct Gf180Rules {
    pub dbu: Dbu,
    pub row_height: i64,
    pub cpp: i64,
    pub poly_w: i64,
    pub poly_space: i64,
    pub poly_ext: i64,
    pub comp_w: i64,
    pub comp_space: i64,
    pub nmos_w: i64,
    pub pmos_w: i64,
    pub nwell_enc: i64,
    pub implant_enc: i64,
    pub contact_w: i64,
    pub contact_space: i64,
    pub contact_comp_enc: i64,
    pub contact_poly_enc: i64,
    pub contact_m1_enc: i64,
    pub co_poly_space: i64,
    pub m1_w: i64,
    pub m1_space: i64,
    pub m1_pitch: i64,
    pub rail_w: i64,
    pub v1_w: i64,
    pub v1_space: i64,
    pub v1_m1_enc: i64,
    pub v1_m2_enc: i64,
    pub m2_w: i64,
    pub m2_space: i64,
    pub m2_pitch: i64,
    pub v2_w: i64,
    pub v2_space: i64,
    pub v2_m2_enc: i64,
    pub v2_m3_enc: i64,
    pub m3_w: i64,
    pub m3_space: i64,
    pub m3_pitch: i64,
    pub v3_w: i64,
    pub v3_space: i64,
    pub v3_m3_enc: i64,
    pub v3_m4_enc: i64,
    pub m4_w: i64,
    pub m4_space: i64,
    pub m4_pitch: i64,
    pub v4_w: i64,
    pub v4_space: i64,
    pub v4_m4_enc: i64,
    pub v4_m5_enc: i64,
    pub m5_w: i64,
    pub m5_space: i64,
    pub m5_pitch: i64,
    pub htree_m5_w: i64,
    pub htree_shield_w: i64,
    pub htree_shield_space: i64,
    pub mim_min_side: i64,
    pub mim_max_side: i64,
    pub mim_bottom_enc: i64,
    pub mim_via_enc: i64,
    pub mim_space: i64,
    pub guard_ring_w: i64,
    pub mim_cap_ff_per_um2: f64,
    pub r_sq_m1: f64,
    pub r_sq_m2: f64,
    pub r_sq_m3: f64,
    pub r_sq_m4: f64,
    pub r_sq_m5: f64,
    pub r_contact: f64,
    pub r_v1: f64,
    pub r_v2: f64,
    pub r_v3: f64,
    pub r_v4: f64,
    pub c_m1_per_um_af: f64,
    pub c_m2_per_um_af: f64,
    pub c_m3_per_um_af: f64,
    pub c_m4_per_um_af: f64,
    pub c_m5_per_um_af: f64,
    pub layers: Gf180Layers,
}

fn decimal(s: &str) -> Result<(i64, i64), String> {
    if s.is_empty() || s.len() > MAX_DECIMAL_LEN {
        return Err(format!("bad decimal length in {s:?}"));
    }
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => {
            if i.is_empty() || f.is_empty() || f.contains('.') {
                return Err(format!("malformed decimal {s:?}"));
            }
            (i, f)
        }
        None => (s, ""),
    };
    if frac.len() > MAX_FRAC_DIGITS
        || !int.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(format!("invalid positive decimal {s:?}"));
    }
    let scale = 10i64
        .checked_pow(frac.len() as u32)
        .ok_or_else(|| format!("decimal scale overflow in {s:?}"))?;
    let mut m: i64 = 0;
    for b in int.bytes().chain(frac.bytes()) {
        m = m
            .checked_mul(10)
            .and_then(|v| v.checked_add(i64::from(b - b'0')))
            .ok_or_else(|| format!("decimal overflow in {s:?}"))?;
    }
    Ok((m, scale))
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

fn validate_drm_invariants(r: &Gf180Rules) -> Result<(), String> {
    if r.dbu.nm(r.contact_poly_enc) < 70.0 - 1e-9 {
        return Err("contact_poly_enc violates DRM CO.3 minimum 70 nm".into());
    }
    if r.dbu.nm(r.contact_comp_enc) < 70.0 - 1e-9 {
        return Err("contact_comp_enc violates DRM CO.4 minimum 70 nm".into());
    }
    if r.dbu.nm(r.co_poly_space) < 150.0 - 1e-9 {
        return Err("co_poly_space violates DRM CO.7 minimum 150 nm".into());
    }
    if r.dbu.nm(r.implant_enc) < 230.0 - 1e-9 {
        return Err("implant_enc violates DRM NP.5a/PP.5a minimum 230 nm".into());
    }
    if r.layers.poly2 == Layer(55, 0) {
        return Err("layer.poly2 cannot be overridden to 5V Dualgate (55/0)".into());
    }
    let min_cpp = r
        .co_poly_space
        .checked_mul(2)
        .and_then(|v| v.checked_add(r.poly_w))
        .and_then(|v| v.checked_add(r.contact_w))
        .ok_or("cpp invariant overflow")?;
    if r.cpp < min_cpp {
        return Err(format!("cpp ({}) violates DRM CO.7 min ({min_cpp})", r.cpp));
    }
    for (name, pitch, w, sp) in [
        ("m1_pitch", r.m1_pitch, r.m1_w, r.m1_space),
        ("m2_pitch", r.m2_pitch, r.m2_w, r.m2_space),
        ("m3_pitch", r.m3_pitch, r.m3_w, r.m3_space),
        ("m4_pitch", r.m4_pitch, r.m4_w, r.m4_space),
        ("m5_pitch", r.m5_pitch, r.m5_w, r.m5_space),
    ] {
        let min_p = w
            .checked_add(sp)
            .ok_or_else(|| format!("{name} overflow"))?;
        if pitch < min_p {
            return Err(format!("{name} ({pitch}) < width + space ({min_p})"));
        }
    }
    if r.htree_shield_space < r.m5_space || r.mim_max_side < r.mim_min_side {
        return Err("htree_shield_space or mim_max_side violates DRM".into());
    }
    Ok(())
}

#[doc = "Parse a GF180MCU rule file fail-closed on missing, duplicate, unknown, off-grid, or invalid entries."]
pub fn parse_gf180(text: &str) -> Result<Gf180Rules, String> {
    if text.len() > MAX_RULES_BYTES {
        return Err(format!("gf180 rules exceed {MAX_RULES_BYTES} byte cap"));
    }
    let mut map = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: no '=' in {line:?}", n + 1))?;
        let key = k.trim();
        if map.len() >= MAX_RULES_KEYS {
            return Err(format!("gf180 rules exceed {MAX_RULES_KEYS} key cap"));
        }
        if map.insert(key.to_string(), v.trim().to_string()).is_some() {
            return Err(format!("line {}: {key} given twice", n + 1));
        }
    }
    let mut take = |k: &str| map.remove(k).ok_or_else(|| format!("gf180 rules: no {k}"));
    let (dn, dd) = decimal(&take("dbu")?)?;
    if dn <= 0 || dd <= 0 {
        return Err(format!("gf180 rules: dbu must be positive, got {dn}/{dd}"));
    }
    let g = gcd(dn, dd);
    let dbu = Dbu {
        num: dn / g,
        den: dd / g,
    };
    let len = |k: &str, v: String| -> Result<i64, String> {
        let (m, s) = decimal(&v)?;
        if m <= 0 {
            return Err(format!("{k} = {v} nm must be > 0"));
        }
        let top = m
            .checked_mul(dbu.den)
            .ok_or_else(|| format!("{k} numerator overflow"))?;
        let bottom = s
            .checked_mul(dbu.num)
            .ok_or_else(|| format!("{k} denominator overflow"))?;
        if bottom <= 0 || top % bottom != 0 {
            return Err(format!("{k} = {v} nm is off the {dn}/{dd} nm grid"));
        }
        let du = top / bottom;
        if du <= 0 {
            return Err(format!("{k} = {v} nm must be >= 1 dbu"));
        }
        Ok(du)
    };
    let real = |k: &str, v: String| -> Result<f64, String> {
        if v.len() > 32 {
            return Err(format!("{k}: float literal too long"));
        }
        let val = v.parse::<f64>().map_err(|e| format!("{k}: {e}"))?;
        if !val.is_finite() || val <= 0.0 {
            return Err(format!("{k} = {v} must be finite and > 0"));
        }
        Ok(val)
    };
    let layer = |k: &str, v: String| -> Result<Layer, String> {
        let (a, b) = v
            .split_once('/')
            .ok_or_else(|| format!("{k}: not layer/datatype"))?;
        let p = |x: &str| x.trim().parse::<u16>().map_err(|e| format!("{k}: {e}"));
        Ok(Layer(p(a)?, p(b)?))
    };
    macro_rules! l {
        ($k:literal) => {
            len($k, take($k)?)?
        };
    }
    macro_rules! r {
        ($k:literal) => {
            real($k, take($k)?)?
        };
    }
    macro_rules! y {
        ($k:literal) => {
            layer(concat!("layer.", $k), take(concat!("layer.", $k))?)?
        };
    }

    let layers = Gf180Layers {
        boundary: y!("boundary"),
        nwell: y!("nwell"),
        comp: y!("comp"),
        poly2: y!("poly2"),
        pplus: y!("pplus"),
        nplus: y!("nplus"),
        contact: y!("contact"),
        m1: y!("m1"),
        v1: y!("v1"),
        m2: y!("m2"),
        v2: y!("v2"),
        m3: y!("m3"),
        v3: y!("v3"),
        m4: y!("m4"),
        v4: y!("v4"),
        m5: y!("m5"),
        fusetop: y!("fusetop"),
        cap_mk: y!("cap_mk"),
        m1_pin: y!("m1_pin"),
        m2_pin: y!("m2_pin"),
        m3_pin: y!("m3_pin"),
        m4_pin: y!("m4_pin"),
        m5_pin: y!("m5_pin"),
    };

    let out = Gf180Rules {
        dbu,
        row_height: l!("row_height"),
        cpp: l!("cpp"),
        poly_w: l!("poly_w"),
        poly_space: l!("poly_space"),
        poly_ext: l!("poly_ext"),
        comp_w: l!("comp_w"),
        comp_space: l!("comp_space"),
        nmos_w: l!("nmos_w"),
        pmos_w: l!("pmos_w"),
        nwell_enc: l!("nwell_enc"),
        implant_enc: l!("implant_enc"),
        contact_w: l!("contact_w"),
        contact_space: l!("contact_space"),
        contact_comp_enc: l!("contact_comp_enc"),
        contact_poly_enc: l!("contact_poly_enc"),
        contact_m1_enc: l!("contact_m1_enc"),
        co_poly_space: l!("co_poly_space"),
        m1_w: l!("m1_w"),
        m1_space: l!("m1_space"),
        m1_pitch: l!("m1_pitch"),
        rail_w: l!("rail_w"),
        v1_w: l!("v1_w"),
        v1_space: l!("v1_space"),
        v1_m1_enc: l!("v1_m1_enc"),
        v1_m2_enc: l!("v1_m2_enc"),
        m2_w: l!("m2_w"),
        m2_space: l!("m2_space"),
        m2_pitch: l!("m2_pitch"),
        v2_w: l!("v2_w"),
        v2_space: l!("v2_space"),
        v2_m2_enc: l!("v2_m2_enc"),
        v2_m3_enc: l!("v2_m3_enc"),
        m3_w: l!("m3_w"),
        m3_space: l!("m3_space"),
        m3_pitch: l!("m3_pitch"),
        v3_w: l!("v3_w"),
        v3_space: l!("v3_space"),
        v3_m3_enc: l!("v3_m3_enc"),
        v3_m4_enc: l!("v3_m4_enc"),
        m4_w: l!("m4_w"),
        m4_space: l!("m4_space"),
        m4_pitch: l!("m4_pitch"),
        v4_w: l!("v4_w"),
        v4_space: l!("v4_space"),
        v4_m4_enc: l!("v4_m4_enc"),
        v4_m5_enc: l!("v4_m5_enc"),
        m5_w: l!("m5_w"),
        m5_space: l!("m5_space"),
        m5_pitch: l!("m5_pitch"),
        htree_m5_w: l!("htree_m5_w"),
        htree_shield_w: l!("htree_shield_w"),
        htree_shield_space: l!("htree_shield_space"),
        mim_min_side: l!("mim_min_side"),
        mim_max_side: l!("mim_max_side"),
        mim_bottom_enc: l!("mim_bottom_enc"),
        mim_via_enc: l!("mim_via_enc"),
        mim_space: l!("mim_space"),
        guard_ring_w: l!("guard_ring_w"),
        mim_cap_ff_per_um2: r!("mim_cap_ff_per_um2"),
        r_sq_m1: r!("r_sq_m1"),
        r_sq_m2: r!("r_sq_m2"),
        r_sq_m3: r!("r_sq_m3"),
        r_sq_m4: r!("r_sq_m4"),
        r_sq_m5: r!("r_sq_m5"),
        r_contact: r!("r_contact"),
        r_v1: r!("r_v1"),
        r_v2: r!("r_v2"),
        r_v3: r!("r_v3"),
        r_v4: r!("r_v4"),
        c_m1_per_um_af: r!("c_m1_per_um_af"),
        c_m2_per_um_af: r!("c_m2_per_um_af"),
        c_m3_per_um_af: r!("c_m3_per_um_af"),
        c_m4_per_um_af: r!("c_m4_per_um_af"),
        c_m5_per_um_af: r!("c_m5_per_um_af"),
        layers,
    };
    if let Some(k) = map.keys().next() {
        return Err(format!("gf180 rules: unknown key {k}"));
    }
    validate_drm_invariants(&out)?;
    Ok(out)
}

impl Gf180Rules {
    #[doc = "Load the built-in GF180MCU 5LM 9K 3.3V rule file."]
    pub fn gf180mcu_5lm_9k() -> Self {
        parse_gf180(GF180MCU).expect("rules/gf180mcu.rules parses")
    }

    #[doc = "Convert finite nanometres to integer database units."]
    pub fn du(&self, nm: f64) -> Result<i64, String> {
        if !nm.is_finite() {
            return Err(format!("non-finite nanometre length {nm}"));
        }
        let v = (nm * self.dbu.den as f64 / self.dbu.num as f64).round();
        if v < i64::MIN as f64 || v > i64::MAX as f64 {
            return Err(format!("nanometre length overflow {nm}"));
        }
        Ok(v as i64)
    }

    #[doc = "Convert database units to micrometres."]
    pub fn um(&self, du: i64) -> f64 {
        self.dbu.nm(du) * 1e-3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_gf180_rules_enforce_co7_and_3p3v_oxide() {
        let r = Gf180Rules::gf180mcu_5lm_9k();
        assert_eq!(r.dbu, Dbu { num: 5, den: 1 });
        assert_eq!(r.co_poly_space, 30);
        assert_eq!(r.implant_enc, 46);
        assert_eq!(r.cpp, 160);
        assert!(r.cpp >= r.poly_w + r.contact_w + 2 * r.co_poly_space);
        assert!((r.r_sq_m5 - 0.040).abs() < 1e-9);
        assert!(!GF180MCU.contains("layer.dualgate"));
    }

    #[test]
    fn parser_fails_closed_on_zero_dbu_co7_violation_bad_floats_and_oversized_input() {
        assert!(parse_gf180(&GF180MCU.replace("dbu = 5", "dbu = 0")).is_err());
        assert!(parse_gf180(&GF180MCU.replace("cpp = 800", "cpp = 560")).is_err());
        assert!(
            parse_gf180(&GF180MCU.replace("co_poly_space = 150", "co_poly_space = 100")).is_err()
        );
        assert!(
            parse_gf180(&GF180MCU.replace("contact_poly_enc = 70", "contact_poly_enc = 5"))
                .is_err()
        );
        assert!(
            parse_gf180(&GF180MCU.replace("contact_comp_enc = 70", "contact_comp_enc = 5"))
                .is_err()
        );
        assert!(parse_gf180(&GF180MCU.replace("implant_enc = 230", "implant_enc = 160")).is_err());
        assert!(
            parse_gf180(&GF180MCU.replace("layer.poly2 = 30/0", "layer.poly2 = 55/0")).is_err()
        );
        assert!(
            parse_gf180(
                &GF180MCU.replace("co_poly_space = 150", "co_poly_space = 5000000000000000000")
            )
            .is_err()
        );
        assert!(parse_gf180(&GF180MCU.replace("r_sq_m5 = 0.040", "r_sq_m5 = NaN")).is_err());
        assert!(parse_gf180(&GF180MCU.replace("r_sq_m5 = 0.040", "r_sq_m5 = -0.04")).is_err());
        assert!(parse_gf180(&GF180MCU.replace("r_sq_m5 = 0.040", "r_sq_m5 = inf")).is_err());
        assert!(parse_gf180(&GF180MCU.replace("dbu = 5", "dbu = 5.00000000000000000001")).is_err());
        let huge = "#".repeat(MAX_RULES_BYTES + 1);
        assert!(parse_gf180(&huge).is_err());
        let r = Gf180Rules::gf180mcu_5lm_9k();
        assert!(r.du(f64::NAN).is_err());
    }
}
