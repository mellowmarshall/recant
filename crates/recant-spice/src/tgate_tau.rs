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
//! **Load.** `C_load = C_gates + C_device + C_net` on the TG's output node:
//!
//! - `C_gates`: one S2LAL buffer, [`s2lal_load::BUFFER_GATES`] 1-fin gates
//!   (a rail of the buffer drives the two T-gates' devices and one hold
//!   device), each the flavor's INVx1 pin capacitance over its fins
//!   ([`s2lal_load::gate_cap`]);
//! - `C_device`: the TG's own capacitance on that node (junction, overlap,
//!   channel; [`crate::tgate_cap`]), the largest over the signal swing;
//! - `C_net`: the node's extracted capacitance in the reference cell
//!   ([`crate::pex_tg::CellTg::c_net`]): the cell-internal wiring only.
//!
//! The output node is the TG side with the larger `C_device + C_net`. No
//! wiring between stages (#17): `recant-sim` keeps that part separate. The
//! 3-fin rows use the same 3-gate fan-out; they are not a speed-up, since a
//! 3-fin TG is used where the load is larger. τ_stage over the swing runs
//! from the lowest to the highest R_on times `C_load`. The #86 rows keep
//! the gate-only load of that configuration (`C_device = C_net = 0`).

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
pub const COLUMNS: [&str; 17] = [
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
    "c_gates_f",
    "c_device_f",
    "c_net_f",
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
    /// The load parts `(C_gates, C_device, C_net)`, farads.
    pub c_load: (f64, f64, f64),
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
        e(v.c_load.0),
        e(v.c_load.1),
        e(v.c_load.2),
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

/// The load of a row, `C_gates + C_device + C_net`, farads.
pub fn c_load(r: &Row) -> Result<f64, String> {
    Ok(r.num("c_gates_f")? + r.num("c_device_f")? + r.num("c_net_f")?)
}

/// The Rust source of `recant-sim`'s generated τ_stage file from the
/// summary text `text` read from `source`: the `LVT`/`TT` row of `tg`
/// with the fitted shifts; and the wire part (issue #17) from the routed-
/// net summary `nets` read from `nets_source`
/// ([`crate::lal2_wire_report::preset_parts`]).
pub fn preset_source(
    text: &str,
    source: &str,
    tg: &str,
    nets: &str,
    nets_source: &str,
) -> Result<String, String> {
    let rows = parse(text)?;
    let r = find(&rows, "LVT", "TT", FIT, tg)?;
    let nfin = r.num("nfin")?;
    let temp = r.num("temp_c")?;
    let net_rows = crate::wire_nets::parse(nets)?;
    let (wr, med, p90) =
        crate::lal2_wire_report::preset_parts(text, &net_rows, &crate::wire::Rc::asap7())?;
    if wr.fields != r.fields {
        return Err(format!("the wire term is not of the {tg} row"));
    }
    let (wlo, whi) = crate::lal2_wire_report::preset_wire_tau(&wr, &med, &p90)?;
    let scale = crate::lal2_wire::Mapping::of(crate::s2lal::Cell::Buffer)?.scale();
    Ok(format!(
        "// GENERATED from {source} and {nets_source} by crates/recant-spice (recant-tau); do not edit\n\
         //! The stage time constant of [`crate::presets::ASAP7`]: the device part\n\
         //! from the T-gate sweep (issue #94), the {nfin}-fin TG of `{tg}` with its\n\
         //! extracted contacts, on the LVT TT cards with their own fitted shifts, at\n\
         //! {temp} °C, driving one S2LAL buffer ({gates} one-fin gates) plus its own\n\
         //! output capacitance and the node's cell-internal extracted capacitance;\n\
         //! and the wire part (issue #17): the 2LAL buffer's output wire from\n\
         //! {nets_source} (Baseline A's routed fan-out-1 nets,\n\
         //! OpenRCX SPEF, median and 90th percentile) times the 2LAL length scale\n\
         //! {scale:.4} (`recant_spice::lal2_wire`), with the stage's gates at its far end.\n\
         \n\
         /// The supply the values were taken at (V).\n\
         pub const VDD_V: f64 = {vdd};\n\
         \n\
         /// Lowest on-resistance over the signal swing (Ω).\n\
         pub const TG_R_ON_MIN_OHM: f64 = {rmin};\n\
         \n\
         /// Highest on-resistance over the signal swing (Ω).\n\
         pub const TG_R_ON_MAX_OHM: f64 = {rmax};\n\
         \n\
         /// The fan-out gates of one stage (F).\n\
         pub const STAGE_GATES_F: f64 = {cg};\n\
         \n\
         /// The TG's own capacitance on its output node, largest over the swing (F).\n\
         pub const TG_DEVICE_F: f64 = {cd};\n\
         \n\
         /// The output node's extracted capacitance inside the cell (F).\n\
         pub const CELL_NET_F: f64 = {cn};\n\
         \n\
         /// The load of one stage, without wiring between stages (F).\n\
         pub const STAGE_LOAD_F: f64 = STAGE_GATES_F + TG_DEVICE_F + CELL_NET_F;\n\
         \n\
         /// Device τ_stage at the lowest on-resistance (s).\n\
         pub const TAU_STAGE_LOW_S: f64 = TG_R_ON_MIN_OHM * STAGE_LOAD_F;\n\
         \n\
         /// Device τ_stage at the highest on-resistance (s).\n\
         pub const TAU_STAGE_HIGH_S: f64 = TG_R_ON_MAX_OHM * STAGE_LOAD_F;\n\
         \n\
         /// The 2LAL stage's output wire on the median routed net: capacitance (F).\n\
         pub const WIRE_MEDIAN_F: f64 = {wmc:?};\n\
         \n\
         /// The same wire's resistance (Ω).\n\
         pub const WIRE_MEDIAN_OHM: f64 = {wmr:?};\n\
         \n\
         /// The 2LAL stage's output wire on the 90th-percentile routed net: capacitance (F).\n\
         pub const WIRE_P90_F: f64 = {wpc:?};\n\
         \n\
         /// The same wire's resistance (Ω).\n\
         pub const WIRE_P90_OHM: f64 = {wpr:?};\n\
         \n\
         /// The wire part of τ_stage at the lowest on-resistance with the median wire (s):\n\
         /// the Elmore term the wire adds, `R_on C_w + R_w (C_w / 2 + C_gates)`.\n\
         pub const TAU_STAGE_WIRE_LOW_S: f64 = {wlo:?};\n\
         \n\
         /// The wire part of τ_stage at the highest on-resistance with the 90th-percentile wire (s).\n\
         pub const TAU_STAGE_WIRE_HIGH_S: f64 = {whi:?};\n",
        wmc = med.c,
        wmr = med.r,
        wpc = p90.c,
        wpr = p90.r,
        gates = s2lal_load::BUFFER_GATES,
        vdd = r.lit("vdd_v")?,
        rmin = r.lit("r_on_min_ohm")?,
        rmax = r.lit("r_on_max_ohm")?,
        cg = r.lit("c_gates_f")?,
        cd = r.lit("c_device_f")?,
        cn = r.lit("c_net_f")?,
    ))
}

/// The markdown table of the summary: each fitted row against the #86 row
/// (LVT TT shifts, bare 1-fin devices, gate-only load) of the same flavor
/// and corner. Split bound: each device's resistance on a net is within
/// `±R_np / 2` of the value used ([`crate::pex_tg`]), so one dominant
/// device moves by up to the sum over the two nets.
pub fn table(rows: &[Row]) -> Result<String, String> {
    let mut s = String::from(
        "| flavor | corner | T (°C) | TG | nfin | dvtshift n/p (mV) | R_contact a/b (Ω) | \
split bound (Ω; % of R_on min) | R_on min/mid/max (kΩ) | C gates/device/net (fF) | C_load (fF) | \
τ_stage min–max (ps) | #86 R_on min/max (kΩ) | #86 τ_stage, gate-only (ps) | ΔR_on max (%) |\n\
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows.iter().filter(|r| r.shift == FIT) {
        let b = find(rows, &r.flavor, &r.corner, LVT_TT, BARE)?;
        let g = |r: &Row, c: &str| r.num(c);
        let (c, bc) = (c_load(r)?, c_load(b)?);
        let (lo, mid, hi) = (
            g(r, "r_on_min_ohm")?,
            g(r, "r_on_mid_ohm")?,
            g(r, "r_on_max_ohm")?,
        );
        let (blo, bhi) = (g(b, "r_on_min_ohm")?, g(b, "r_on_max_ohm")?);
        let (ra, rb) = (g(r, "r_contact_a_ohm")?, g(r, "r_contact_b_ohm")?);
        let ff = |x: f64| x * 1e15;
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {:+.1}/{:+.1} | {:.1}/{:.1} | ±{:.0}; ±{:.1} | \
{:.2}/{:.2}/{:.2} | {:.3}/{:.3}/{:.3} | {:.3} | {:.2}–{:.2} | {:.2}/{:.2} | {:.2}–{:.2} | {:+.1} |",
            r.flavor,
            r.corner,
            g(r, "temp_c")?,
            r.tg,
            g(r, "nfin")?,
            g(r, "dvtshift_n_v")? * 1e3,
            g(r, "dvtshift_p_v")? * 1e3,
            ra,
            rb,
            ra + rb,
            100.0 * (ra + rb) / lo,
            lo / 1e3,
            mid / 1e3,
            hi / 1e3,
            ff(g(r, "c_gates_f")?),
            ff(g(r, "c_device_f")?),
            ff(g(r, "c_net_f")?),
            ff(c),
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
            c_load: (3.2e-16, 1.5e-16, 1.3e-16),
        };
        let bare = Values {
            contact: (0.0, 0.0),
            r_on: (8900.0, 11900.0, 12700.0),
            c_load: (3.2e-16, 0.0, 0.0),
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
        let nets = crate::lal2_wire_report::NETS;
        let g = preset_source(&text, "x.tsv", "DFFHQNx1", nets, "n.tsv").expect("source");
        assert!(
            g.starts_with("// GENERATED from x.tsv and n.tsv by crates/recant-spice (recant-tau)")
        );
        for want in [
            "VDD_V: f64 = 0.7;",
            "TG_R_ON_MIN_OHM: f64 = 9000.0;",
            "TG_R_ON_MAX_OHM: f64 = 12800.0;",
            "STAGE_GATES_F: f64 = 3.2e-16;",
            "TG_DEVICE_F: f64 = 1.5e-16;",
            "CELL_NET_F: f64 = 1.3e-16;",
            "STAGE_LOAD_F: f64 = STAGE_GATES_F + TG_DEVICE_F + CELL_NET_F;",
            "from\n//! n.tsv (Baseline A",
            "pub const TAU_STAGE_WIRE_LOW_S: f64 = ",
        ] {
            assert!(g.contains(want), "{want}: {g}");
        }
        assert!(
            g.contains("1-fin TG of `DFFHQNx1`") && g.contains("at\n//! 25 °C"),
            "{g}"
        );
        assert!(preset_source(&text, "x", "SDFHx4", nets, "n").is_err());
        assert!(preset_source(&text, "x", "DFFHQNx1", "", "n").is_err());
        let t = table(&back).expect("table");
        assert!(
            t.contains("| LVT | TT | 25 | DFFHQNx1 | 1 | -16.1/-6.2 | 56.4/51.5 | ±108; ±1.2 |"),
            "{t}"
        );
        assert!(
            t.contains("| 9.00/12.00/12.80 | 0.320/0.150/0.130 | 0.600 | 5.40–7.68 | 8.90/12.70 | 2.85–4.06 |"),
            "{t}"
        );
        assert!(t.trim_end().ends_with("| +0.8 |"), "{t}");
    }

    #[test]
    fn malformed_summaries_fail() {
        let text = tsv("h", &rows());
        assert!(parse("").is_err());
        assert!(parse(&text.replace("c_net_f", "c")).is_err());
        assert!(parse(&text.replace("1.300000e-16", "x")).is_err());
        let short = text.replace("\t1.300000e-16", "");
        assert!(parse(&short).unwrap_err().contains("fields"));
        let no_bare: Vec<Row> = rows().into_iter().take(1).collect();
        assert!(table(&no_bare).is_err());
    }
}
