//! The stage time constant τ_stage = R_on · C_load from the T-gate sweep
//! (issue #94), and `recant-sim`'s preset values generated from it.
//!
//! `recant-tgate --tau FILE` writes one row per flavor, corner and TG
//! ([`Row`]) at the corner's Liberty temperature and [`VDD`]: the shifts,
//! the contact resistance, R_on over the signal swing (lowest, mid-swing,
//! highest) and the load. The file is the tool output, committed;
//! `recant-tau` (run by `scripts/generate/all.sh`) turns its LVT TT row
//! of the 1-fin cell TG into `crates/recant-sim/src/presets_tgate.rs`, so
//! no value is copied by hand (PLAYBOOK §4).
//!
//! **Load.** One S2LAL buffer, [`s2lal_load::BUFFER_GATES`] 1-fin gates
//! (a rail of the buffer drives the two T-gates' devices and one hold
//! device), each the flavor's INVx1 pin capacitance over its fins
//! ([`s2lal_load::gate_cap`]); no wire capacitance (#17). τ_stage over the
//! swing runs from the lowest to the highest R_on times that load.

use std::fmt::Write as _;

use crate::s2lal_load;
#[cfg(doc)]
use crate::{asap7::Case, pex_tg::REFERENCE_CELLS};

/// The supply of the summary, volts (the TT nominal supply).
pub const VDD: f64 = 0.70;

/// The TG name of the bare devices in [`Row::tg`].
pub const BARE: &str = "bare";

/// The shift name of the per-case fit in [`Row::shift`] (the other is
/// [`LVT_TT`]).
pub const FIT: &str = "fit";

/// The shift name of the #86 configuration.
pub const LVT_TT: &str = "lvt_tt";

/// The column names, in order.
pub const COLUMNS: [&str; 15] = [
    "flavor",
    "corner",
    "temp_c",
    "vdd_v",
    "shift",
    "tg",
    "nfin",
    "dvtshift_n_v",
    "dvtshift_p_v",
    "r_contact_a_ohm",
    "r_contact_b_ohm",
    "r_on_min_ohm",
    "r_on_mid_ohm",
    "r_on_max_ohm",
    "c_load_f",
];

/// One summary row. Numbers are kept as written, so the generated
/// constants are the file's text.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// `SLVT`, `LVT` or `RVT`.
    pub flavor: String,
    /// `TT`, `FF` or `SS`.
    pub corner: String,
    /// `fit` ([`Case::fit`]) or `lvt_tt` (#86).
    pub shift: String,
    /// The reference cell of the TG ([`REFERENCE_CELLS`]) or `bare`.
    pub tg: String,
    /// Every column as text, in [`COLUMNS`] order.
    pub fields: Vec<String>,
}

impl Row {
    /// The column `name` as a number.
    pub fn num(&self, name: &str) -> Result<f64, String> {
        let i = COLUMNS
            .iter()
            .position(|c| *c == name)
            .ok_or(format!("no column {name}"))?;
        self.fields[i]
            .parse()
            .map_err(|e| format!("{name} {:?}: {e}", self.fields[i]))
    }

    /// The column `name` as a Rust float literal (the shortest text that
    /// parses back to the same `f64`).
    pub fn lit(&self, name: &str) -> Result<String, String> {
        Ok(format!("{:?}", self.num(name)?))
    }
}

/// The values of one row, in [`COLUMNS`] order after the four names
/// (flavor, corner, shift, tg are passed separately).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values {
    /// Temperature, °C.
    pub temp: f64,
    /// Fins of each TG device.
    pub nfin: u32,
    /// `(nmos, pmos)` `dvtshift`, volts.
    pub shift: (f64, f64),
    /// Contact resistance per device at the two nodes, ohms.
    pub contact: (f64, f64),
    /// R_on lowest, mid-swing and highest over `V_in`, ohms.
    pub r_on: (f64, f64, f64),
    /// The load, farads.
    pub c_load: f64,
}

/// One row's text from its names and values.
pub fn row(flavor: &str, corner: &str, shift: &str, tg: &str, v: &Values) -> Row {
    let e = |x: f64| format!("{x:.6e}");
    let fields = vec![
        flavor.to_string(),
        corner.to_string(),
        format!("{}", v.temp),
        format!("{VDD:.2}"),
        shift.to_string(),
        tg.to_string(),
        v.nfin.to_string(),
        e(v.shift.0),
        e(v.shift.1),
        e(v.contact.0),
        e(v.contact.1),
        e(v.r_on.0),
        e(v.r_on.1),
        e(v.r_on.2),
        e(v.c_load),
    ];
    Row {
        flavor: flavor.into(),
        corner: corner.into(),
        shift: shift.into(),
        tg: tg.into(),
        fields,
    }
}

/// The summary file text: a head of `#` lines, the column names, the rows.
pub fn tsv(head: &str, rows: &[Row]) -> String {
    let mut s = String::new();
    for l in head.lines() {
        let _ = writeln!(s, "# {l}");
    }
    let _ = writeln!(s, "{}", COLUMNS.join("\t"));
    for r in rows {
        let _ = writeln!(s, "{}", r.fields.join("\t"));
    }
    s
}

/// Read a summary file (see [`tsv`]).
pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let head: Vec<&str> = lines.next().ok_or("empty summary")?.split('\t').collect();
    if head != COLUMNS {
        return Err(format!("summary columns {head:?}, expected {COLUMNS:?}"));
    }
    lines
        .enumerate()
        .map(|(i, l)| {
            let f: Vec<String> = l.split('\t').map(String::from).collect();
            if f.len() != COLUMNS.len() {
                return Err(format!("summary row {}: {} fields", i + 1, f.len()));
            }
            let r = Row {
                flavor: f[0].clone(),
                corner: f[1].clone(),
                shift: f[4].clone(),
                tg: f[5].clone(),
                fields: f,
            };
            for c in &COLUMNS[6..] {
                r.num(c)?;
            }
            Ok(r)
        })
        .collect()
}

/// The row of `flavor`, `corner`, `shift`, `tg`.
pub fn find<'a>(
    rows: &'a [Row],
    flavor: &str,
    corner: &str,
    shift: &str,
    tg: &str,
) -> Result<&'a Row, String> {
    rows.iter()
        .find(|r| r.flavor == flavor && r.corner == corner && r.shift == shift && r.tg == tg)
        .ok_or(format!(
            "no {flavor} {corner} {shift} {tg} row in the summary"
        ))
}

/// The Rust source of `recant-sim`'s generated τ_stage file from the
/// summary text `text` read from `source`: the `LVT`/`TT` row of `tg`
/// with the fitted shifts.
pub fn preset_source(text: &str, source: &str, tg: &str) -> Result<String, String> {
    let rows = parse(text)?;
    let r = find(&rows, "LVT", "TT", FIT, tg)?;
    let nfin = r.num("nfin")?;
    let temp = r.num("temp_c")?;
    let vdd = r.num("vdd_v")?;
    Ok(format!(
        "// GENERATED from {source} by crates/recant-spice (recant-tau); do not edit\n\
         //! The τ_stage of [`crate::presets::ASAP7`] from the T-gate sweep (issue #94):\n\
         //! the {nfin}-fin TG of `{tg}` with its extracted contacts, on the LVT TT cards\n\
         //! with their own fitted shifts, at {temp} °C and Vdd {vdd} V, driving one S2LAL\n\
         //! buffer ({gates} one-fin gates, no wire capacitance).\n\
         \n\
         /// Lowest on-resistance over the signal swing (Ω).\n\
         pub const TG_R_ON_MIN_OHM: f64 = {rmin};\n\
         \n\
         /// Highest on-resistance over the signal swing (Ω).\n\
         pub const TG_R_ON_MAX_OHM: f64 = {rmax};\n\
         \n\
         /// The load of one stage (F).\n\
         pub const STAGE_LOAD_F: f64 = {c};\n\
         \n\
         /// τ_stage at the lowest on-resistance (s).\n\
         pub const TAU_STAGE_LOW_S: f64 = TG_R_ON_MIN_OHM * STAGE_LOAD_F;\n\
         \n\
         /// τ_stage at the highest on-resistance (s).\n\
         pub const TAU_STAGE_HIGH_S: f64 = TG_R_ON_MAX_OHM * STAGE_LOAD_F;\n",
        gates = s2lal_load::BUFFER_GATES,
        rmin = r.lit("r_on_min_ohm")?,
        rmax = r.lit("r_on_max_ohm")?,
        c = r.lit("c_load_f")?,
    ))
}

/// The markdown table of the summary: each fitted row against the #86 row
/// (LVT TT shifts, bare 1-fin devices) of the same flavor and corner.
pub fn table(rows: &[Row]) -> Result<String, String> {
    let mut s = String::from(
        "| flavor | corner | T (°C) | TG | nfin | dvtshift n/p (mV) | R_contact a/b (Ω) | \
R_on min/mid/max (kΩ) | C_load (fF) | τ_stage min–max (ps) | #86 R_on min/max (kΩ) | \
#86 τ_stage (ps) | ΔR_on max (%) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows.iter().filter(|r| r.shift == FIT) {
        let b = find(rows, &r.flavor, &r.corner, LVT_TT, BARE)?;
        let g = |r: &Row, c: &str| r.num(c);
        let c = g(r, "c_load_f")?;
        let (lo, mid, hi) = (
            g(r, "r_on_min_ohm")?,
            g(r, "r_on_mid_ohm")?,
            g(r, "r_on_max_ohm")?,
        );
        let (blo, bhi, bc) = (
            g(b, "r_on_min_ohm")?,
            g(b, "r_on_max_ohm")?,
            g(b, "c_load_f")?,
        );
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {:+.1}/{:+.1} | {:.1}/{:.1} | {:.2}/{:.2}/{:.2} | {:.3} | \
{:.2}–{:.2} | {:.2}/{:.2} | {:.2}–{:.2} | {:+.1} |",
            r.flavor,
            r.corner,
            g(r, "temp_c")?,
            r.tg,
            g(r, "nfin")?,
            g(r, "dvtshift_n_v")? * 1e3,
            g(r, "dvtshift_p_v")? * 1e3,
            g(r, "r_contact_a_ohm")?,
            g(r, "r_contact_b_ohm")?,
            lo / 1e3,
            mid / 1e3,
            hi / 1e3,
            c * 1e15,
            lo * c * 1e12,
            hi * c * 1e12,
            blo / 1e3,
            bhi / 1e3,
            blo * bc * 1e12,
            bhi * bc * 1e12,
            100.0 * (hi / bhi - 1.0),
        );
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        let v = Values {
            temp: 25.0,
            nfin: 1,
            shift: (-0.0161, -0.0062),
            contact: (56.35, 51.55),
            r_on: (9000.0, 12000.0, 12800.0),
            c_load: 3.2e-16,
        };
        let bare = Values {
            contact: (0.0, 0.0),
            r_on: (8900.0, 11900.0, 12700.0),
            ..v
        };
        vec![
            row("LVT", "TT", FIT, "DFFHQNx1", &v),
            row("LVT", "TT", LVT_TT, BARE, &bare),
        ]
    }

    #[test]
    fn round_trip_and_generated_source() {
        let text = tsv("real tool output\nsecond line", &rows());
        assert!(text.starts_with("# real tool output\n# second line\nflavor\tcorner\t"));
        let back = parse(&text).expect("parse");
        assert_eq!(back, rows());
        let g = preset_source(&text, "x.tsv", "DFFHQNx1").expect("source");
        assert!(g.starts_with("// GENERATED from x.tsv by crates/recant-spice (recant-tau)"));
        assert!(g.contains("TG_R_ON_MIN_OHM: f64 = 9000.0;"), "{g}");
        assert!(g.contains("TG_R_ON_MAX_OHM: f64 = 12800.0;"), "{g}");
        assert!(g.contains("STAGE_LOAD_F: f64 = 3.2e-16;"), "{g}");
        assert!(g.contains("1-fin TG of `DFFHQNx1`") && g.contains("at 25 °C and Vdd 0.7 V"));
        assert!(preset_source(&text, "x", "SDFHx4").is_err());
        let t = table(&back).expect("table");
        assert!(
            t.contains("| LVT | TT | 25 | DFFHQNx1 | 1 | -16.1/-6.2 | 56.4/51.5 |"),
            "{t}"
        );
        assert!(
            t.contains("| 9.00/12.00/12.80 | 0.320 | 2.88–4.10 | 8.90/12.70 |"),
            "{t}"
        );
        assert!(t.trim_end().ends_with("| +0.8 |"), "{t}");
    }

    #[test]
    fn malformed_summaries_fail() {
        let text = tsv("h", &rows());
        assert!(parse("").is_err());
        assert!(parse(&text.replace("c_load_f", "c")).is_err());
        assert!(parse(&text.replace("3.200000e-16", "x")).is_err());
        let short = text.replace("\t3.200000e-16", "");
        assert!(parse(&short).unwrap_err().contains("fields"));
        let no_bare: Vec<Row> = rows().into_iter().take(1).collect();
        assert!(table(&no_bare).is_err());
    }
}
