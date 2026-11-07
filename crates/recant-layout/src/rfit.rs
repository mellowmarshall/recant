//! The per-layer resistance values of the rule file, from the official
//! cells' PEX resistors (PLAYBOOK §4: generated, not copied by hand).
//!
//! Two steps. [`records`] reads each resistor of the calibration cells
//! ([`calibrate::FIT_CELLS`] and [`calibrate::CHECK_CELLS`]) from the PEX
//! netlist (`pex_SRAM.sp`, the tools directory) into the committed TSV
//! `tests/data/pex_r_sram.tsv` (`recant-pex-r extract`, run by hand when
//! the PEX changes), with the PEX's licence; it leaves out the resistors
//! with no `$layer` (shorts) and the wire resistors with no length
//! ([`Skipped`], counted in the TSV header). [`section`] turns that TSV into
//! `rules/asap7_r.rules` (`recant-pex-r`, from `scripts/generate/all.sh`):
//! each value is the median over the fit cells' resistors of its PEX
//! layer, R/l for wires (Ω per µm of wire, all widths pooled), R for vias; a
//! comment gives the held-out cells' median beside it.

use std::collections::BTreeMap;

use crate::calibrate::{self, farads, owners, subckt};

/// The committed TSV, relative to the repository root.
pub const SOURCE: &str = "crates/recant-layout/tests/data/pex_r_sram.tsv";

/// One PEX resistor: its cell (base name), PEX layer, ohms, and length in
/// nm (`None` for a via).
#[derive(Debug, Clone, PartialEq)]
pub struct Resistor {
    /// Cell base name (`INVx1`).
    pub cell: String,
    /// The PEX `$layer`.
    pub layer: String,
    /// Ohms.
    pub ohm: f64,
    /// Wire length, nm.
    pub l_nm: Option<f64>,
}

/// The PEX resistors [`records`] leaves out of R/l (the Elmore check still
/// sees them in the PEX networks).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Skipped {
    /// Resistors with no `$layer` (the 1e-5 Ω shorts).
    pub no_layer: usize,
    /// Wire resistors with a `$w` but no `$l` (some LIG and Gate_1).
    pub no_length: usize,
}

/// The resistors of `cells` (base names) in the SRAM PEX `text`, and the
/// ones left out: no `$layer`, or a width with no length.
pub fn records(text: &str, cells: &[&str]) -> Result<(Vec<Resistor>, Skipped), String> {
    let mut out = Vec::new();
    let mut skipped = Skipped::default();
    for base in cells {
        let cell = format!("{base}_ASAP7_75t_SRAM");
        let body = subckt(text, &cell).ok_or(format!("no {cell} in the PEX netlist"))?;
        for (sub, _) in owners(&body).1 {
            let net = subckt(text, &sub).ok_or(format!("no {sub}"))?;
            for line in net.lines().filter(|l| l.starts_with('r')) {
                let w: Vec<&str> = line.split_whitespace().collect();
                let kv = |k: &str| w.iter().find_map(|x| x.strip_prefix(k));
                let ohm = w.get(3).and_then(|v| farads(v));
                let Some(ohm) = ohm else { continue };
                let Some(layer) = kv("$layer=") else {
                    skipped.no_layer += 1;
                    continue;
                };
                let wire = kv("$w=").is_some();
                let l_nm = kv("$l=")
                    .filter(|_| wire)
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|l| l * 1e9);
                if wire && l_nm.is_none() {
                    skipped.no_length += 1;
                    continue;
                }
                out.push(Resistor {
                    cell: base.to_string(),
                    layer: layer.to_string(),
                    ohm,
                    l_nm,
                });
            }
        }
    }
    Ok((out, skipped))
}

/// The leading `*` comment block of the PEX `text` (its licence), as `#`
/// lines.
pub fn licence(text: &str) -> String {
    text.lines()
        .map_while(|l| l.strip_prefix('*'))
        .map(|l| format!("#{l}\n"))
        .collect()
}

/// The TSV of `rs`, with a header naming `source`, the resistors left out,
/// and the source's `licence` (from [`licence`]).
pub fn tsv(rs: &[Resistor], skipped: Skipped, source: &str, licence: &str) -> String {
    let Skipped {
        no_layer,
        no_length,
    } = skipped;
    let mut s = format!(
        "# PEX resistors of the calibration cells, written by recant-pex-r extract from\n\
         # {source} (asap7sc7p5t_28): {} resistors. Left out: {no_length} wire resistors\n\
         # with a width but no length (LIG, Gate_1) and {no_layer} with no $layer (shorts);\n\
         # the Elmore check still sees them in the PEX networks. l_nm '-' = a via.\n\
         # The source's licence:\n\
         {licence}\
         cell\tlayer\tohm\tl_nm\n",
        rs.len()
    );
    for r in rs {
        let l = r.l_nm.map_or("-".to_string(), |l| format!("{l}"));
        s += &format!("{}\t{}\t{}\t{l}\n", r.cell, r.layer, r.ohm);
    }
    s
}

/// Parse [`tsv`]'s output.
pub fn parse(text: &str) -> Result<Vec<Resistor>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')).skip(1) {
        let w: Vec<&str> = line.split('\t').collect();
        let num = |i: usize| w.get(i).and_then(|v| v.parse::<f64>().ok());
        let bad = || format!("bad line {line:?}");
        out.push(Resistor {
            cell: w.first().ok_or_else(bad)?.to_string(),
            layer: w.get(1).ok_or_else(bad)?.to_string(),
            ohm: num(2).ok_or_else(bad)?,
            l_nm: if w.get(3) == Some(&"-") {
                None
            } else {
                Some(num(3).ok_or_else(bad)?)
            },
        });
    }
    Ok(out)
}

/// The median of `v` (the mean of the middle two for an even count).
fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    (n > 0).then(|| (v[(n - 1) / 2] + v[n / 2]) / 2.0)
}

/// Over `cells`' resistors of `layers` (wires or vias): the median value
/// (Ω/µm for wires, Ω for vias) and the count.
fn pooled(rs: &[Resistor], cells: &[&str], layers: &[&str], wire: bool) -> Option<(f64, usize)> {
    let v: Vec<f64> = rs
        .iter()
        .filter(|r| cells.contains(&r.cell.as_str()) && layers.contains(&r.layer.as_str()))
        .filter(|r| r.l_nm.is_some() == wire)
        .map(|r| r.l_nm.map_or(r.ohm, |l| r.ohm / l * 1000.0))
        .collect();
    let n = v.len();
    median(v).map(|m| (m, n))
}

/// The rule file keys, the PEX layers each is the median of, and whether
/// they are wires (else vias).
const KEYS: [(&str, &[&str], bool); 6] = [
    ("r_gate_per_um", &["Gate_1"], true),
    ("r_lig_per_um", &["LIG"], true),
    ("r_m1_per_um", &["M1"], true),
    ("r_m2_per_um", &["M2"], true),
    ("r_v0", &["V0LIG", "V0LISD"], false),
    ("r_v1", &["V1"], false),
];

/// `rules/asap7_r.rules` from the resistors `rs` read from `source`.
pub fn section(rs: &[Resistor], source: &str) -> Result<String, String> {
    let (fit, held) = (&calibrate::FIT_CELLS[..], &calibrate::CHECK_CELLS[..]);
    let fmt = |v: f64, wire: bool| {
        if wire {
            format!("{v:.1}")
        } else {
            format!("{v:.2}")
        }
    };
    let mut s = format!(
        "# GENERATED from {source} by crates/recant-layout (recant-pex-r); do not edit\n\
         #\n\
         # Resistance (not lengths): ohm per um of wire, ohm per via. Each value is the\n\
         # median R/l (vias: R) of the Calibre PEX resistors of the fit cells ({})\n\
         # by PEX $layer, all widths pooled (no width scaling); the held-out cells' ({})\n\
         # median follows it. ORFS setRC.tcl gives other values (recant-spice wire.rs,\n\
         # SETRC_SOURCE); the generator uses the PEX's.\n",
        fit.join(", "),
        held.join(", ")
    );
    let mut value = BTreeMap::new();
    for (key, layers, wire) in KEYS {
        let (v, n) = pooled(rs, fit, layers, wire).ok_or(format!("no {layers:?} resistors"))?;
        let h = pooled(rs, held, layers, wire).map_or("none".to_string(), |(h, k)| {
            format!("{} over {k}", fmt(h, wire))
        });
        let val = fmt(v, wire);
        s += &format!(
            "{key} = {val:<10}# PEX {}: median of {n}; held out {h}\n",
            layers.join(" and ")
        );
        value.insert(key, val);
    }
    s += &format!(
        "r_m3_per_um = {:<10}# CHOICE: r_m2_per_um (M3 has M2's width; no official cell uses M3)\n\
         r_v2 = {:<10}# CHOICE: r_v1 (no official cell uses V2)\n",
        value["r_m2_per_um"], value["r_v1"]
    );
    let lisd = |cells: &[&str]| {
        pooled(rs, cells, &["LISD"], true).map_or("none".to_string(), |(v, n)| {
            format!("median {v:.1} ohm/um of {n}")
        })
    };
    s += &format!(
        "# LISD wire resistors: fit {}; held out {}.\n\
         # CHOICE: no LISD wire R (crate::resist): a generated cell's LISD is a contact\n\
         # on its active, its R in the V0.\n",
        lisd(fit),
        lisd(held)
    );
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEX: &str = ".subckt INVx1_ASAP7_75t_SRAM VSS VDD A Y\n\
x_PM_INVx1_ASAP7_75t_SRAM%A vss A N_A_3 PM_INVx1_ASAP7_75t_SRAM%A\n\
.ends\n\
.subckt PM_INVx1_ASAP7_75t_SRAM%A vss 1 2\n\
r1 1 2 10.0 $w=1.3e-08 $l=5e-08 $layer=M1 $thickness=3.6e-08\n\
+ $X=0.1 $Y=0.2\n\
r2 2 3 19.38 $a=3.24e-16 $layer=V0LIG $X=0.1\n\
c1 1 vss 0.01f\n\
.ends\n";

    /// Records round-trip through the TSV, and the medians are R/l.
    #[test]
    fn records_and_medians() {
        let (rs, skipped) = records(PEX, &["INVx1"]).expect("records");
        let want = [
            Resistor {
                cell: "INVx1".into(),
                layer: "M1".into(),
                ohm: 10.0,
                l_nm: Some(50.0),
            },
            Resistor {
                cell: "INVx1".into(),
                layer: "V0LIG".into(),
                ohm: 19.38,
                l_nm: None,
            },
        ];
        assert_eq!(rs.len(), 2);
        assert_eq!(rs[0].layer, want[0].layer);
        assert!((rs[0].l_nm.unwrap_or(0.0) - 50.0).abs() < 1e-9 && rs[1] == want[1]);
        assert!(records(PEX, &["NAND2xp5"]).is_err());
        assert_eq!(skipped, Skipped::default());
        let back = parse(&tsv(&rs, skipped, "x", &licence("* L\n*\n* M\nr1"))).expect("tsv");
        assert_eq!(back, rs);
        assert_eq!(pooled(&rs, &["INVx1"], &["M1"], true), Some((200.0, 1)));
        assert_eq!(pooled(&rs, &["INVx1"], &["V0LIG"], false), Some((19.38, 1)));
        assert_eq!(median(vec![1.0, 3.0, 2.0, 10.0]), Some(2.5));
    }
}
