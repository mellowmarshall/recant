//! The design rules of one PDK, read from its rule file (`rules/*.rules`).
//!
//! The file is the generator's only source of dimensions and layer
//! numbers: `key = value  # source` lines, lengths in nm, layers as
//! `layer/datatype`. Every length is stored in database units ([`Rules::dbu`]
//! nm each), so the geometry is integer. A key missing from the file, a key
//! the generator does not know, or a length off the database grid is an
//! error: a new PDK cannot silently inherit an ASAP7 value.

use std::collections::BTreeMap;

/// The ASAP7 rule file, with its generated resistance section
/// ([`crate::rfit`]).
pub const ASAP7: &str = concat!(
    include_str!("../rules/asap7.rules"),
    include_str!("../rules/asap7_r.rules")
);

/// A GDS layer and datatype.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Layer(pub u16, pub u16);

/// The drawing layers the generator writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layers {
    /// N-well (PMOS body).
    pub nwell: Layer,
    /// Fins.
    pub fin: Layer,
    /// Gate (poly) stripes.
    pub gate: Layer,
    /// Gate cut.
    pub gcut: Layer,
    /// Active (diffusion).
    pub active: Layer,
    /// N implant select.
    pub nselect: Layer,
    /// P implant select.
    pub pselect: Layer,
    /// Local interconnect on gate.
    pub lig: Layer,
    /// Local interconnect on source/drain.
    pub lisd: Layer,
    /// Via from LIG/LISD to M1.
    pub v0: Layer,
    /// Metal 1.
    pub m1: Layer,
    /// Metal 2.
    pub m2: Layer,
    /// Via from M1 to M2.
    pub v1: Layer,
    /// Metal 3 (the bridges between a net's M2 segments).
    pub m3: Layer,
    /// Via from M2 to M3.
    pub v2: Layer,
    /// Via from M3 to M4.
    pub v3: Layer,
    /// Metal 4 (the slice's power-clock grid and stage wires).
    pub m4: Layer,
    /// Via from M4 to M5.
    pub v4: Layer,
    /// Metal 5 (the grid's spines).
    pub m5: Layer,
    /// Source/drain trench (LISD over active).
    pub sdt: Layer,
    /// Cell boundary.
    pub boundary: Layer,
    /// M1 pin labels.
    pub m1_pin: Layer,
    /// M2 pin labels.
    pub m2_pin: Layer,
    /// M4 pin labels.
    pub m4_pin: Layer,
    /// M5 pin labels.
    pub m5_pin: Layer,
    /// Low-VT implant.
    pub lvt: Layer,
    /// Super-low-VT implant.
    pub slvt: Layer,
    /// SRAM-VT implant.
    pub sram: Layer,
}

impl Layers {
    /// Each layer with its rule file key (`layer.<key>`), in file order.
    pub fn named(&self) -> [(&'static str, Layer); 28] {
        [
            ("nwell", self.nwell),
            ("fin", self.fin),
            ("gate", self.gate),
            ("gcut", self.gcut),
            ("active", self.active),
            ("nselect", self.nselect),
            ("pselect", self.pselect),
            ("lig", self.lig),
            ("lisd", self.lisd),
            ("v0", self.v0),
            ("m1", self.m1),
            ("m2", self.m2),
            ("v1", self.v1),
            ("m3", self.m3),
            ("v2", self.v2),
            ("v3", self.v3),
            ("m4", self.m4),
            ("v4", self.v4),
            ("m5", self.m5),
            ("sdt", self.sdt),
            ("boundary", self.boundary),
            ("m1_pin", self.m1_pin),
            ("m2_pin", self.m2_pin),
            ("m4_pin", self.m4_pin),
            ("m5_pin", self.m5_pin),
            ("lvt", self.lvt),
            ("slvt", self.slvt),
            ("sram", self.sram),
        ]
    }
}

/// The rules, lengths in database units.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)] // each field is the rule file key of the same name
pub struct Rules {
    /// nm per database unit.
    pub dbu: Dbu,
    pub row_height: i64,
    pub cpp: i64,
    pub gate_w: i64,
    pub fin_pitch: i64,
    pub fin_w: i64,
    pub fin_y0: i64,
    /// Fin index (not a length).
    pub n_fin: i64,
    /// Fin index (not a length).
    pub p_fin: i64,
    pub active_fin_ext: i64,
    pub active_gate_ext: i64,
    pub active_break_space: i64,
    pub gate_active_space: i64,
    /// Fin index (not a length).
    pub tap_fin: i64,
    /// Fin count (not a length).
    pub tap_fins: i64,
    pub select_split: i64,
    pub fin_w_per_fin: i64,
    pub gate_l: i64,
    pub lisd_w: i64,
    pub v0_w: i64,
    pub v0_m1_end: i64,
    pub v0_lisd_enc: i64,
    pub v0_space: i64,
    pub v0_corner: i64,
    pub lig_w: i64,
    pub lig_tip_space: i64,
    pub lig_v0_inset: i64,
    pub lig_gate_ext: i64,
    pub lig_gate_space: i64,
    pub lig_lisd_space: i64,
    pub lig_lisd_corner: i64,
    pub lig_gcut_space: i64,
    pub gcut_w: i64,
    pub gcut_gate_ext: i64,
    pub gcut_rail: i64,
    pub m1_w: i64,
    pub m1_space: i64,
    pub m1_long: i64,
    pub m1_tip_space: i64,
    pub m1_tip_side: i64,
    pub m1_corner: i64,
    pub rail_w: i64,
    pub m2_followpin_w: i64,
    pub m2_followpin_offset: i64,
    pub v1_w: i64,
    pub v1_space: i64,
    pub v1_corner: i64,
    pub v1_m1_end: i64,
    pub v1_m1_end_short: i64,
    pub v1_m2_end: i64,
    pub m2_w: i64,
    pub m2_space: i64,
    pub m2_long: i64,
    pub m2_tip_side: i64,
    pub m2_corner: i64,
    pub m2_tip_space: i64,
    pub m2_track_offset: i64,
    pub m2_track_pitch: i64,
    pub v2_w: i64,
    pub v2_space: i64,
    pub v2_corner: i64,
    pub v2_m2_end: i64,
    pub v2_m3_end: i64,
    pub m3_w: i64,
    pub m3_space: i64,
    pub m3_long: i64,
    pub m3_tip_side: i64,
    pub m3_tip_space: i64,
    pub m3_corner: i64,
    pub m3_track_offset: i64,
    pub m3_track_pitch: i64,
    pub v3_w: i64,
    pub v3_space: i64,
    pub v3_corner: i64,
    pub v3_m3_end: i64,
    pub v3_m4_end: i64,
    pub m4_w: i64,
    pub m4_space: i64,
    pub m4_pitch: i64,
    pub m4_tip_space: i64,
    pub m4_run: i64,
    pub v4_w: i64,
    pub v4_space: i64,
    pub v4_m4_end: i64,
    pub m5_w: i64,
    pub m5_space: i64,
    pub m5_pitch: i64,
    /// aF per um (not a length).
    pub m2_c_per_um_af: f64,
    /// aF per um (not a length).
    pub m3_c_per_um_af: f64,
    /// aF per um (not a length).
    pub m4_c_per_um_af: f64,
    /// aF per um (not a length).
    pub m5_c_per_um_af: f64,
    /// Ohm per um of M4 (not a length).
    pub r_m4_per_um: f64,
    /// Ohm per um of M5 (not a length).
    pub r_m5_per_um: f64,
    /// Ohm per V3 (not a length).
    pub r_v3: f64,
    /// Ohm per V4 (not a length).
    pub r_v4: f64,
    /// Ohm per um of minimum-width gate (not a length).
    pub r_gate_per_um: f64,
    /// Ohm per um of LIG (not a length).
    pub r_lig_per_um: f64,
    /// Ohm per um of M1 (not a length).
    pub r_m1_per_um: f64,
    /// Ohm per um of M2 (not a length).
    pub r_m2_per_um: f64,
    /// Ohm per um of M3 (not a length).
    pub r_m3_per_um: f64,
    /// Ohm per V0 (not a length).
    pub r_v0: f64,
    /// Ohm per V1 (not a length).
    pub r_v1: f64,
    /// Ohm per V2 (not a length).
    pub r_v2: f64,
    /// Layer numbers.
    pub layers: Layers,
}

/// The database unit: nm per unit, as a ratio `num / den` so that it stays
/// exact (ASAP7: 1/4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dbu {
    /// Numerator.
    pub num: i64,
    /// Denominator.
    pub den: i64,
}

impl Dbu {
    /// Database units to nm.
    pub fn nm(self, v: i64) -> f64 {
        (v * self.num) as f64 / self.den as f64
    }

    /// The database unit in micrometres (the GDS `UNITS` record).
    pub fn um(self) -> f64 {
        self.num as f64 / self.den as f64 * 1e-3
    }
}

/// A decimal number as `(mantissa, 10^decimals)`.
fn decimal(s: &str) -> Result<(i64, i64), String> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let scale = 10i64.pow(frac.len() as u32);
    let digits = format!("{int}{frac}");
    let m = digits
        .parse::<i64>()
        .map_err(|e| format!("bad number {s:?}: {e}"))?;
    Ok((m, scale))
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

/// Parse a rule file.
pub fn parse(text: &str) -> Result<Rules, String> {
    let mut map = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or(format!("line {}: no '=' in {line:?}", n + 1))?;
        if map
            .insert(k.trim().to_string(), v.trim().to_string())
            .is_some()
        {
            return Err(format!("line {}: {} given twice", n + 1, k.trim()));
        }
    }
    let mut take = |k: &str| map.remove(k).ok_or(format!("rule file: no {k}"));
    let (dn, dd) = decimal(&take("dbu")?)?;
    let g = gcd(dn, dd);
    let dbu = Dbu {
        num: dn / g,
        den: dd / g,
    };
    // nm -> database units, exact
    let len = |k: &str, v: String| -> Result<i64, String> {
        let (m, s) = decimal(&v)?;
        let (top, bottom) = (m * dbu.den, s * dbu.num);
        if top % bottom != 0 {
            return Err(format!("{k} = {v} nm is off the {dn}/{dd} nm grid"));
        }
        Ok(top / bottom)
    };
    let int = |k: &str, v: String| v.parse::<i64>().map_err(|e| format!("{k}: {e}"));
    let real = |k: &str, v: String| v.parse::<f64>().map_err(|e| format!("{k}: {e}"));
    let layer = |k: &str, v: String| -> Result<Layer, String> {
        let (a, b) = v
            .split_once('/')
            .ok_or(format!("{k}: not layer/datatype"))?;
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
    let layers = Layers {
        nwell: y!("nwell"),
        fin: y!("fin"),
        gate: y!("gate"),
        gcut: y!("gcut"),
        active: y!("active"),
        nselect: y!("nselect"),
        pselect: y!("pselect"),
        lig: y!("lig"),
        lisd: y!("lisd"),
        v0: y!("v0"),
        m1: y!("m1"),
        m2: y!("m2"),
        v1: y!("v1"),
        m3: y!("m3"),
        v2: y!("v2"),
        v3: y!("v3"),
        m4: y!("m4"),
        v4: y!("v4"),
        m5: y!("m5"),
        sdt: y!("sdt"),
        boundary: y!("boundary"),
        m1_pin: y!("m1_pin"),
        m2_pin: y!("m2_pin"),
        m4_pin: y!("m4_pin"),
        m5_pin: y!("m5_pin"),
        lvt: y!("lvt"),
        slvt: y!("slvt"),
        sram: y!("sram"),
    };
    let r = Rules {
        dbu,
        row_height: l!("row_height"),
        cpp: l!("cpp"),
        gate_w: l!("gate_w"),
        fin_pitch: l!("fin_pitch"),
        fin_w: l!("fin_w"),
        fin_y0: l!("fin_y0"),
        n_fin: int("n_fin", take("n_fin")?)?,
        p_fin: int("p_fin", take("p_fin")?)?,
        active_fin_ext: l!("active_fin_ext"),
        active_gate_ext: l!("active_gate_ext"),
        active_break_space: l!("active_break_space"),
        gate_active_space: l!("gate_active_space"),
        tap_fin: int("tap_fin", take("tap_fin")?)?,
        tap_fins: int("tap_fins", take("tap_fins")?)?,
        select_split: l!("select_split"),
        fin_w_per_fin: l!("fin_w_per_fin"),
        gate_l: l!("gate_l"),
        lisd_w: l!("lisd_w"),
        v0_w: l!("v0_w"),
        v0_m1_end: l!("v0_m1_end"),
        v0_lisd_enc: l!("v0_lisd_enc"),
        v0_space: l!("v0_space"),
        v0_corner: l!("v0_corner"),
        lig_w: l!("lig_w"),
        lig_tip_space: l!("lig_tip_space"),
        lig_v0_inset: l!("lig_v0_inset"),
        lig_gate_ext: l!("lig_gate_ext"),
        lig_gate_space: l!("lig_gate_space"),
        lig_lisd_space: l!("lig_lisd_space"),
        lig_lisd_corner: l!("lig_lisd_corner"),
        lig_gcut_space: l!("lig_gcut_space"),
        gcut_w: l!("gcut_w"),
        gcut_gate_ext: l!("gcut_gate_ext"),
        gcut_rail: l!("gcut_rail"),
        m1_w: l!("m1_w"),
        m1_space: l!("m1_space"),
        m1_long: l!("m1_long"),
        m1_tip_space: l!("m1_tip_space"),
        m1_tip_side: l!("m1_tip_side"),
        m1_corner: l!("m1_corner"),
        rail_w: l!("rail_w"),
        m2_followpin_w: l!("m2_followpin_w"),
        m2_followpin_offset: l!("m2_followpin_offset"),
        v1_w: l!("v1_w"),
        v1_space: l!("v1_space"),
        v1_corner: l!("v1_corner"),
        v1_m1_end: l!("v1_m1_end"),
        v1_m1_end_short: l!("v1_m1_end_short"),
        v1_m2_end: l!("v1_m2_end"),
        m2_w: l!("m2_w"),
        m2_space: l!("m2_space"),
        m2_long: l!("m2_long"),
        m2_tip_side: l!("m2_tip_side"),
        m2_corner: l!("m2_corner"),
        m2_tip_space: l!("m2_tip_space"),
        m2_track_offset: l!("m2_track_offset"),
        m2_track_pitch: l!("m2_track_pitch"),
        v2_w: l!("v2_w"),
        v2_space: l!("v2_space"),
        v2_corner: l!("v2_corner"),
        v2_m2_end: l!("v2_m2_end"),
        v2_m3_end: l!("v2_m3_end"),
        m3_w: l!("m3_w"),
        m3_space: l!("m3_space"),
        m3_long: l!("m3_long"),
        m3_tip_side: l!("m3_tip_side"),
        m3_tip_space: l!("m3_tip_space"),
        m3_corner: l!("m3_corner"),
        m3_track_offset: l!("m3_track_offset"),
        m3_track_pitch: l!("m3_track_pitch"),
        v3_w: l!("v3_w"),
        v3_space: l!("v3_space"),
        v3_corner: l!("v3_corner"),
        v3_m3_end: l!("v3_m3_end"),
        v3_m4_end: l!("v3_m4_end"),
        m4_w: l!("m4_w"),
        m4_space: l!("m4_space"),
        m4_pitch: l!("m4_pitch"),
        m4_tip_space: l!("m4_tip_space"),
        m4_run: l!("m4_run"),
        v4_w: l!("v4_w"),
        v4_space: l!("v4_space"),
        v4_m4_end: l!("v4_m4_end"),
        m5_w: l!("m5_w"),
        m5_space: l!("m5_space"),
        m5_pitch: l!("m5_pitch"),
        m2_c_per_um_af: r!("m2_c_per_um_af"),
        m3_c_per_um_af: r!("m3_c_per_um_af"),
        m4_c_per_um_af: r!("m4_c_per_um_af"),
        m5_c_per_um_af: r!("m5_c_per_um_af"),
        r_gate_per_um: real("r_gate_per_um", take("r_gate_per_um")?)?,
        r_lig_per_um: real("r_lig_per_um", take("r_lig_per_um")?)?,
        r_m1_per_um: real("r_m1_per_um", take("r_m1_per_um")?)?,
        r_m2_per_um: real("r_m2_per_um", take("r_m2_per_um")?)?,
        r_m3_per_um: real("r_m3_per_um", take("r_m3_per_um")?)?,
        r_v0: real("r_v0", take("r_v0")?)?,
        r_v1: real("r_v1", take("r_v1")?)?,
        r_v2: real("r_v2", take("r_v2")?)?,
        r_m4_per_um: r!("r_m4_per_um"),
        r_m5_per_um: r!("r_m5_per_um"),
        r_v3: r!("r_v3"),
        r_v4: r!("r_v4"),
        layers,
    };
    if let Some(k) = map.keys().next() {
        return Err(format!("rule file: unknown key {k}"));
    }
    Ok(r)
}

impl Rules {
    /// The ASAP7 rules.
    pub fn asap7() -> Rules {
        parse(ASAP7).expect("rules/asap7.rules parses")
    }

    /// nm to database units (for values computed in nm, e.g. in tests).
    pub fn du(&self, nm: f64) -> i64 {
        (nm * self.dbu.den as f64 / self.dbu.num as f64).round() as i64
    }

    /// The empty gate columns of a diffusion break: the fewest that keep
    /// the two actives `active_break_space` apart.
    pub fn break_cols(&self) -> usize {
        let gap = |n: i64| (n + 1) * self.cpp - self.gate_w - 2 * self.active_gate_ext;
        (1..)
            .find(|&n| gap(n) >= self.active_break_space)
            .unwrap_or(1) as usize
    }

    /// The vertical span `[lo, hi)` of the active of a 1-fin device on fin
    /// index `k`.
    pub fn active_span(&self, k: i64) -> (i64, i64) {
        let lo = self.fin_y0 + k * self.fin_pitch - self.active_fin_ext;
        (lo, lo + self.fin_w + 2 * self.active_fin_ext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asap7_values() {
        let r = Rules::asap7();
        assert_eq!((r.dbu.num, r.dbu.den), (1, 4));
        assert_eq!(r.cpp, 216);
        assert_eq!(r.row_height, 1080);
        assert_eq!(r.layers.gate, Layer(7, 0));
        assert_eq!(r.break_cols(), 2);
        // a 1-fin active is 27 nm tall (ACTIVE.W.1)
        let (lo, hi) = r.active_span(r.n_fin);
        assert_eq!((r.dbu.nm(lo), r.dbu.nm(hi)), (54.0, 81.0));
    }

    /// `named` lists every `layer.*` key of the file, each with its value.
    #[test]
    fn named_layers_are_the_files() {
        let named = Rules::asap7().layers.named();
        let mut keys = 0;
        for line in ASAP7.lines() {
            let line = line.split('#').next().unwrap_or("");
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let Some(k) = k.trim().strip_prefix("layer.") else {
                continue;
            };
            let (a, b) = v.trim().split_once('/').expect("layer/datatype");
            let want = Layer(a.parse().unwrap(), b.parse().unwrap());
            assert_eq!(named.iter().find(|(n, _)| *n == k), Some(&(k, want)), "{k}");
            keys += 1;
        }
        assert_eq!(keys, named.len());
    }

    #[test]
    fn rejects_bad_files() {
        let missing = ASAP7.replace("cpp = 54", "");
        assert!(parse(&missing).unwrap_err().contains("no cpp"));
        let extra = format!("{ASAP7}\nbogus = 1\n");
        assert!(parse(&extra).unwrap_err().contains("unknown key bogus"));
        let off = ASAP7.replace("cpp = 54 ", "cpp = 54.1 ");
        assert!(parse(&off).unwrap_err().contains("off the"));
        let twice = format!("{ASAP7}\ncpp = 54\n");
        assert!(parse(&twice).unwrap_err().contains("twice"));
    }
}
