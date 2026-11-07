//! The calibrated parameter sets (issue #23): the model inputs of
//! [`crate`] (E_cell/E_CMOS, D/E_CMOS, η) computed from the measured tables
//! ([`crate::measured`]) at one clock pick, with the [I] class costs of
//! `params/assumed.params` copied in. `recant-calibrate` writes one set
//! per pick ([`PICKS`]); scripts/generate/all.sh runs it (`--check` fails
//! on a stale set), so no calibrated value is written by hand.
//!
//! **The operation.** One data operation is one PISA-T step: one cycle of a
//! Recant-Core datapath, against one retired RV32 instruction of Baseline A
//! (N_CMOS is measured in RV32 instructions, `--cmos-rv32`). Its parts, at
//! the pick's supply and flavor, TT 25 °C:
//!
//! ```text
//! E_cell = W·(E_slice + E_copies)·[1 .. L_word/L_slice] + B·E_hold
//! E_dlv  = W·D_slice·(S + S_copy)/S·[1 .. L_word/L_slice] + B·D_hold
//! E_CMOS = Baseline A's energy per instruction, lowest .. highest workload
//! D      = r·E_dlv,  r = C_T·V² per energy delivered (the bank, #18)
//! ```
//!
//! - W = 32 bits (PISA-T's word, spec/isa/README.md). E_slice, E_copies,
//!   D_slice: the #20 prefix bit-slice per operation and bit (own energy,
//!   its copy stages, its clocks' delivered energy); low end with the median
//!   stage wire, high end with the 90th-percentile wire where the pick has
//!   one. [SIM]
//! - L_word/L_slice = 7/4 [I]: the slice has 4 levels (g/p, two prefix
//!   rounds, sum); a 32-bit tree has 7 (five rounds). The high end scales
//!   the slice by the level count; the low end does not. Every data
//!   operation is priced as one adder pass [I] (XOR is cheaper; shifts and
//!   MAC are not measured).
//! - B held bits, each clocked every cycle (2LAL has no idle state):
//!   low end the 31 writable registers × W (992), high end Baseline A's
//!   flop count (the CMOS core's whole state, as a proxy for Recant-Core's
//!   pipeline and control state) [I]. E_hold, D_hold: the #20 register-file
//!   row's hold energy and clocks' delivered energy per bit per cycle,
//!   median wire. [SIM]
//! - Left out, so the figures lean toward Recant: instruction fetch and
//!   decode, the data memory (its steps are the [I] class `memory`), the
//!   ideal drivers of the decks, and every corner but TT 25 °C (the source
//!   text of E_cell states the SS 125 °C factor).
//! - η points: the lowest η of any locked bank run at the pick (the Q models
//!   and the alternating trace, its Q sensitivity), then the lowest and
//!   highest of the main (gcd) runs. [SIM on I]

use crate::measured::Table;

/// The picks with a calibrated set: clock (Hz), the set's name and file.
pub const PICKS: [(f64, &str, &str); 2] = [
    (10e6, "stage2-10MHz", "params/stage2_10mhz.params"),
    (1e6, "stage2-1MHz", "params/stage2_1mhz.params"),
];

/// W, bits.
pub const WORD_BITS: f64 = 32.0;
/// Registers held (r1–r31; r0 reads 0).
pub const REGISTERS: f64 = 31.0;
/// Levels of the measured slice.
pub const SLICE_LEVELS: f64 = 4.0;
/// Levels of a 32-bit prefix tree.
pub const WORD_LEVELS: f64 = 7.0;

/// The inputs, by file name for the sources.
pub struct Inputs<'a> {
    /// `data/lal2_datapath.tsv`.
    pub datapath: &'a Table,
    /// `data/baseline_a.tsv`.
    pub baseline: &'a Table,
    /// `data/bank_eta.tsv`.
    pub bank: &'a Table,
    /// The text of `params/assumed.params`.
    pub assumed: &'a str,
}

/// A low–high pair.
type Pair = (f64, f64);

fn n(x: f64) -> String {
    format!("{x:.4e}")
}

fn aj(x: f64) -> String {
    format!("{:.1} aJ", x * 1e18)
}

fn fj(x: Pair) -> String {
    format!("{:.1}..{:.1} fJ", x.0 * 1e15, x.1 * 1e15)
}

/// The datapath row of `unit` at `hz`, `wire`, `corner` and `temp`.
fn dp<'t>(
    t: &'t Table,
    unit: &str,
    hz: &str,
    wire: &str,
    corner: (&str, &str),
) -> Result<crate::measured::Row<'t>, String> {
    t.one(&[
        ("unit", unit),
        ("clock_hz", hz),
        ("wire", wire),
        ("corner", corner.0),
        ("temp_c", corner.1),
    ])
}

/// E_cell and E_dlv (joules, low and high) at `hz` and `corner`, the parts
/// for the source text.
fn parts(i: &Inputs, hz: &str, corner: (&str, &str)) -> Result<(Pair, Pair, String), String> {
    let t = i.datapath;
    let lo = dp(t, "prefix", hz, "median", corner)?;
    let wires = t.select(&[("unit", "prefix"), ("clock_hz", hz), ("wire", "p90")])?;
    let hi = match wires.is_empty() {
        true => lo,
        false => dp(t, "prefix", hz, "p90", corner)?,
    };
    let rf = dp(t, "rf", hz, "median", corner)?;
    let scale = WORD_LEVELS / SLICE_LEVELS;
    let slice = |r: &crate::measured::Row| -> Result<f64, String> {
        Ok(r.num("own_j")? + r.num("copies_j")?)
    };
    let dlv = |r: &crate::measured::Row| -> Result<f64, String> {
        let s = r.num("stages")?;
        Ok(r.num("clocks_delivered_j")? * (s + r.num("copy_stages")?) / s)
    };
    let bits = (REGISTERS * WORD_BITS, i.baseline.named_num("flops")?);
    let dp_e = (WORD_BITS * slice(&lo)?, WORD_BITS * slice(&hi)? * scale);
    let dp_d = (WORD_BITS * dlv(&lo)?, WORD_BITS * dlv(&hi)? * scale);
    let hold = (rf.num("own_j")?, rf.num("clocks_delivered_j")?);
    let e = (dp_e.0 + bits.0 * hold.0, dp_e.1 + bits.1 * hold.0);
    let d = (dp_d.0 + bits.0 * hold.1, dp_d.1 + bits.1 * hold.1);
    let text = format!(
        "slice {} (median wire) .. {} (p90 wire; = median where the pick has none) per bit with copies, \
         × W {WORD_BITS} [× L {WORD_LEVELS}/{SLICE_LEVELS} at the high end] = {}; held bits {}..{} × hold {} \
         per bit per cycle = {}",
        aj(slice(&lo)?),
        aj(slice(&hi)?),
        fj(dp_e),
        bits.0,
        bits.1,
        aj(hold.0),
        fj((bits.0 * hold.0, bits.1 * hold.0)),
    );
    Ok((e, d, text))
}

/// The lowest and highest of column `col` of `t`'s rows.
fn span(t: &Table, col: &str, want: &[(&str, &str)]) -> Result<Pair, String> {
    let xs = t
        .select(want)?
        .iter()
        .map(|r| r.num(col))
        .collect::<Result<Vec<_>, _>>()?;
    match xs.is_empty() {
        true => Err(format!("no rows for {want:?}")),
        false => Ok((
            xs.iter().copied().fold(f64::INFINITY, f64::min),
            xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )),
    }
}

/// The text of the set `name` at `hz`.
pub fn stage2(i: &Inputs, hz: f64, name: &str) -> Result<String, String> {
    let h = format!("{hz}");
    let (e, dlv, text) = parts(i, &h, ("TT", "25"))?;
    let (hot, _, _) = parts(i, &h, ("SS", "125"))?;
    let pj = span(i.baseline, "pj_per_instr", &[])?;
    let cmos = (pj.0 * 1e-12, pj.1 * 1e-12);
    let workloads = i.baseline.rows.len();
    let r = span(i.bank, "ct_per_delivered", &[("pick_hz", &h)])?;
    let d = (r.0 * dlv.0, r.1 * dlv.1);
    let low = span(i.bank, "eta_drive_lo", &[("pick_hz", &h)])?.0;
    let main = (
        span(i.bank, "eta_drive_lo", &[("pick_hz", &h), ("kind", "main")])?.0,
        span(i.bank, "eta_drive_hi", &[("pick_hz", &h), ("kind", "main")])?.1,
    );
    let mut etas: Vec<String> = Vec::new();
    for x in [low, main.0, main.1] {
        let s = format!("{x:.4}");
        if !etas.contains(&s) {
            etas.push(s);
        }
    }
    let mhz = hz / 1e6;
    Ok(format!(
        "# GENERATED by recant-calibrate (crates/recant-energy/src/calibrate.rs states the composition)\n\
         # from data/lal2_datapath.tsv, data/baseline_a.tsv, data/bank_eta.tsv and params/assumed.params;\n\
         # do not edit: scripts/generate/all.sh regenerates it. The format: crates/recant-energy/src/params.rs.\n\n\
         calibration  CALIBRATED  {name}  the simulation gate (#23) at the {mhz} MHz pick: E_cell, D and eta from our simulations, the class costs [I]\n\n\
         E_cell/E_CMOS  {}..{}  [SIM on I]  one PISA-T step at {mhz} MHz, TT 25 °C: E_cell {} = {text} (#20 PR #294); \
         over E_CMOS {:.2}..{:.2} pJ per RV32 instruction, the lowest and highest of Baseline A's {workloads} workloads \
         (gated PicoRV32, #22 PRs #272/#276); the low end divides the low E_cell by the high E_CMOS; at SS 125 °C E_cell is {:.1}..{:.1}× this\n\n\
         D/E_CMOS  {}..{}  [SIM on I]  the C_T·V² per step: clocks' delivered energy {} (#20 decks) × C_T·V² per delivered {:.3}..{:.3} \
         (the #18 bank, PR #296); over the same E_CMOS\n\n\
         eta  {}  [SIM on I]  the #18 bank at {mhz} MHz (PR #296, #142's basis): lowest locked run {low:.4} (Q models, alternating trace), \
         main gcd runs {:.4}..{:.4} (class-cost ends, driver efficiency 0.5..0.8 [I])\n\n{}",
        n(e.0 / cmos.1),
        n(e.1 / cmos.0),
        fj(e),
        pj.0,
        pj.1,
        hot.0 / e.0,
        hot.1 / e.1,
        n(d.0 / cmos.1),
        n(d.1 / cmos.0),
        fj(dlv),
        r.0,
        r.1,
        etas.join(","),
        main.0,
        main.1,
        i.assumed
            .lines()
            .filter(|l| l.starts_with("class "))
            .map(|l| format!("{l}\n\n"))
            .collect::<String>()
            .trim_end()
            .to_string()
            + "\n",
    ))
}
