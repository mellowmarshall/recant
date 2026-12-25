//! The stage-2 parameter sets (issue #23): the model inputs of [`crate`]
//! (E_cell/E_CMOS, D/E_CMOS, η) computed from the measured tables
//! ([`crate::measured`]) at one clock pick, with the [I] class costs of
//! `params/assumed.params` copied in, but for the `memory` class at a pick
//! with a measured EXCH-RAM bank slice ([`crate::exch`], #996). `recant-calibrate` writes one set
//! per pick ([`PICKS`]); scripts/generate/all.sh runs it (`--check` fails
//! on a stale set), so no value is written by hand. Each pick has its own
//! gate state ([`gate_closed`]): the 10 MHz set is CALIBRATED with
//! `gate-closed`, as the four criteria of #2 §2 pass at TT 25 °C / 10 MHz
//! ([`CRITERIA`]); the 1 MHz set is UNCALIBRATED with `gate-open`, as
//! criterion 3's power-clock lock ran at 10 MHz only (#24's rule). A
//! CALIBRATED set keeps every [I] input of the composition: its `assume`
//! lines and its [I] class costs stay [I], and every label names them.
//!
//! **Corners** (#2061, #2063, #2098). A set at a corner other than TT 25 °C
//! ([`CORNER_SETS`], named by [`set_name`]) takes E_cell, D and the held
//! bits from that corner's datapath runs; η, r, the memory class and E_CMOS
//! have no run at the corner, so they stay the TT 25 °C values, each [I]
//! ([`CORNER_ASSUMPTIONS`]). SS uses its own fitted SRAM Vt shift; corners
//! without a converged corner fit (FF, [`sram_vt_from_tt`]) keep the TT
//! 25 °C SRAM Vt shift as an explicit [I] input ([`CORNER_SRAM_VT_TT`]). The
//! gate is per pick and corner ([`gate_closed`]): closed at 10 MHz TT 25 °C
//! only, so a corner set is UNCALIBRATED with `gate-open`.
//!
//! **The operation.** One data operation is one PISA-T step: one cycle of a
//! Recant-Core datapath, against one retired RV32 instruction of Baseline A
//! (N_CMOS is measured in RV32 instructions, `--cmos-rv32`). Its parts, at
//! the pick's supply and flavor, TT 25 °C:
//!
//! ```text
//! E_cell = W·(E_slice + E_copies)·L + B·E_hold
//! E_dlv  = W·D_slice·(S + S_copy)/S·L + B·D_hold
//! E_CMOS = Baseline A's energy per instruction, lowest .. highest workload
//! D      = r·E_dlv,  r = C_T·V² per energy delivered (the bank, #18)
//! ```
//!
//! - W = 32 bits (PISA-T's word, spec/isa/README.md). E_slice, E_copies,
//!   D_slice: the #20 prefix bit-slice per operation and bit (own energy,
//!   its copy stages, its clocks' delivered energy); low end with the median
//!   stage wire, high end with the 90th-percentile wire where the pick has
//!   one. [SIM]
//! - L = 7/4 at both ends [I], not a bound: the slice has 4 levels (g/p, two
//!   prefix rounds, sum), a 32-bit tree 7 (five rounds); the slice is scaled
//!   by the level count.
//! - B held bits, each clocked every cycle (2LAL has no idle state): low end
//!   the 31 writable registers × W (992), high end Baseline A's flop count
//!   [I]. E_hold, D_hold: the #20 register-file row's hold energy and
//!   clocks' delivered energy per bit per cycle, median wire. [SIM]
//! - r and η come from the #18 bank, which is sized for a 20 pF rail load
//!   (`recant_spice::bank::C_REF`), not for the decks' load per step [I].
//! - [`ASSUMPTIONS`] lists every [I] input of this composition; each set
//!   states them as `assume` lines, so every figure lists them. [`omitted`]
//!   states what no figure includes; each set states it as its `omitted`
//!   line.
//! - η points: the lowest η of any locked bank run at the pick (the Q models
//!   and the alternating trace, its Q sensitivity), then the lowest and
//!   highest of the main (gcd) runs. [SIM on I]

use crate::WORD_BITS;
use crate::exch::{self, Word};
use crate::measured::{Row, Table};

pub use crate::calibrate_render::{omitted, stage2};

/// The picks with a set: clock (Hz), the set's name and file.
pub const PICKS: [(f64, &str, &str); 2] = [
    (10e6, "stage2-10MHz", "params/stage2_10mhz.params"),
    (1e6, "stage2-1MHz", "params/stage2_1mhz.params"),
];

/// A process corner and its temperature in °C, as the measured tables
/// write them.
pub type Corner<'a> = (&'a str, &'a str);

/// TT 25 °C, the corner of every set of [`PICKS`].
pub const TYPICAL: Corner<'static> = ("TT", "25");

/// The sets written at a corner other than TT 25 °C: clock (Hz), corner and
/// file; [`set_name`] names each.
pub const CORNER_SETS: [(f64, Corner<'static>, &str); 2] = [
    (10e6, ("SS", "125"), "params/stage2_10mhz_ss125.params"),
    (10e6, ("FF", "-40"), "params/stage2_10mhz_ff_m40.params"),
];

/// The [I] inputs every set at a corner other than TT 25 °C adds: name and
/// source.
pub const CORNER_ASSUMPTIONS: [(&str, &str); 2] = [
    (
        "corner-r-tt",
        "r (C_T·V² per delivered energy) of the #18 bank at TT 25 °C (model/bank_eta.tsv): TT value, no run at this corner",
    ),
    (
        "corner-cmos-tt",
        "E_CMOS of Baseline A at TT 25 °C (#22, the #960 run): TT value, no run at this corner",
    ),
];

/// The [I] input added when a corner's SRAM datapath runs keep the TT-fitted
/// Vt shift (every corner except TT and SS; #2098).
pub const CORNER_SRAM_VT_TT: (&str, &str) = (
    "corner-sram-vt-tt",
    "the datapath runs at this corner use the corner device card with the SRAM Vt shift fitted at TT 25 °C: at SRAM FF (0.77 V, 0 °C) BSIM-CMG 111's non-subthreshold NMOS-off floor sits above Liberty's 18.3236 pW target so a corner fit cannot converge (SS uses its own fitted shift), so E_cell and D are not a full corner characterisation (#2098)",
);

/// Whether `corner`'s SRAM datapath runs keep the TT-fitted Vt shift
/// (fail-closed for every corner except TT and SS; #2098).
pub fn sram_vt_from_tt(corner: Corner) -> bool {
    !matches!(corner.0, "TT" | "SS")
}

/// The picks and corners at which the simulation gate (#2 §2, #23) is
/// closed (#994).
pub const GATE_CLOSED: [(f64, Corner<'static>); 1] = [(10e6, TYPICAL)];

/// The four criteria of #2 §2 and their passes at TT 25 °C / 10 MHz, the
/// evidence of a `gate-closed` set's calibration line.
pub const CRITERIA: &str = "criterion 1, cells and wires (#15/#16/#17, PR #298); \
    criterion 2, the datapath slice (#20, PR #298); \
    criterion 3, the power clock: c1536 CRITERION 3 PRIMARY PASS on LOOP eta 0.98267/0.98791..0.98598/0.99122 \
    and 4x-real eta 0.98192/0.98717..0.98561/0.99085, 8/8 rails locked within 0.15 mV mean dV0 on all 7 windows, 36/36 units logic true \
    (#18/#774, PR #952); criterion 4, the 2LAL stop and restart at all 15 corners (#301, PR #303)";

/// Whether the simulation gate is closed at pick `hz` and `corner`
/// ([`GATE_CLOSED`]).
pub fn gate_closed(hz: f64, corner: Corner) -> bool {
    GATE_CLOSED.iter().any(|(h, c)| *h == hz && *c == corner)
}

/// The name of the set at the pick named `pick` and `corner`: the pick's
/// name at TT 25 °C, else the pick's name, `-`, the corner and its
/// temperature with a minus sign written `m` (`stage2-10MHz-SS125`).
pub fn set_name(pick: &str, corner: Corner) -> String {
    match corner == TYPICAL {
        true => pick.to_string(),
        false => format!("{pick}-{}{}", corner.0, corner.1.replace('-', "m")),
    }
}

/// The pick (clock in Hz and the pick's name) and the corner of the set
/// named `name` ([`set_name`]); `None` when it names no pick of [`PICKS`].
pub fn set_pick(name: &str) -> Option<(f64, &'static str, (String, String))> {
    PICKS.iter().find_map(|&(hz, pick, _)| {
        let rest = name.strip_prefix(pick)?;
        let corner = match rest.strip_prefix('-') {
            None if rest.is_empty() => (TYPICAL.0.to_string(), TYPICAL.1.to_string()),
            None => return None,
            Some(c) => {
                let k = c
                    .find(|x: char| !x.is_ascii_uppercase())
                    .filter(|k| *k > 0)?;
                (c[..k].to_string(), c[k..].replacen('m', "-", 1))
            }
        };
        (set_name(pick, (&corner.0, &corner.1)) == name).then_some((hz, pick, corner))
    })
}

/// The corners of the datapath runs (`data/lal2_datapath.tsv`) at clock
/// `hz`, in the table's order.
pub fn corners(datapath: &Table, hz: f64) -> Result<Vec<(String, String)>, String> {
    let corner_col = datapath.col("corner")?;
    let temp_col = datapath.col("temp_c")?;
    let h = format!("{hz}");
    let key = [("unit", "prefix"), ("clock_hz", &h)];
    let mut out: Vec<(String, String)> = Vec::new();
    datapath.visit_matching(&key, |_, cells| {
        let corner = cells[corner_col].as_str();
        let temp = cells[temp_col].as_str();
        if !out.iter().any(|(c, t)| c == corner && t == temp) {
            out.push((corner.to_string(), temp.to_string()));
        }
        Ok(())
    })?;
    Ok(out)
}

/// The 2LAL rail load per phase of one data step, and the bank's total
/// static capacitance: #142's C_L = C₀ = 20 pF (comment 6618463133, the
/// rail-resistance row's C_T = 40 pF). Re-exported as
/// `recant_spice::bank::C_REF` and `crate::scenario::STACK_TIER_LOAD_F`.
pub const BANK_C_REF_F: f64 = 20e-12;

/// Registers held (r1–r31; r0 reads 0).
pub const REGISTERS: f64 = 31.0;
/// Levels of the measured slice.
pub const SLICE_LEVELS: f64 = 4.0;
/// Levels of a 32-bit prefix tree.
pub const WORD_LEVELS: f64 = 7.0;

/// The [I] inputs of the composition: name and source.
pub const ASSUMPTIONS: [(&str, &str); 9] = [
    (
        "levels-7/4",
        "the 4-level #20 slice scaled by 7/4 to a 32-bit prefix tree's 7 levels, at both ends: a level count, not a bound",
    ),
    (
        "held-bits",
        "992 held bits (r1-r31 x 32) to Baseline A's 1953 flops, a proxy for Recant-Core's pipeline and control state",
    ),
    (
        "adder-per-step",
        "every data step priced as one 32-bit adder pass (XOR is cheaper; shifts and MAC are not measured)",
    ),
    (
        "step-per-cycle",
        "one PISA-T step per Recant-Core cycle, every held bit clocked each cycle",
    ),
    (
        "bank-20pF",
        "r and eta from the #18 bank sized for a 20 pF rail load (crates/recant-spice/src/bank.rs C_REF), transferred to the decks' load per step",
    ),
    ("bank-driver", "the bank's driver efficiency 0.5-0.8"),
    (
        "bank-controller",
        "the bank's controller, 302 pJ per update every 4096 cycles",
    ),
    (
        "bank-class-loads",
        "the bank's class to rail-load mapping (the factors of params/assumed.params)",
    ),
    (
        "ideal-drivers",
        "the #20 decks' ideal drivers and stage loads, not counted",
    ),
];

/// The inputs, by file name for the sources.
pub struct Inputs<'a> {
    /// `data/lal2_datapath.tsv`.
    pub datapath: &'a Table,
    /// `data/baseline_a.tsv`.
    pub baseline: &'a Table,
    /// `model/bank_eta.tsv` (generated).
    pub bank: &'a Table,
    /// The text of `params/assumed.params`.
    pub assumed: &'a str,
    /// `data/lal2_exch_hier.tsv`.
    pub exch: &'a Table,
}

/// A low–high pair.
pub type Pair = (f64, f64);

/// The composition's values at one pick (joules unless named otherwise).
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// Clock, Hz.
    pub hz: f64,
    /// E_cell per step.
    pub e_cell: Pair,
    /// Its datapath part, W·(E_slice + E_copies)·L.
    pub e_dp: Pair,
    /// E_hold per bit per cycle.
    pub hold_bit: f64,
    /// B, held bits.
    pub bits: Pair,
    /// E_dlv per step.
    pub dlv: Pair,
    /// Its datapath part.
    pub dlv_dp: Pair,
    /// r, C_T·V² per delivered energy.
    pub r: Pair,
    /// D per step, r·E_dlv.
    pub d: Pair,
    /// E_CMOS, per instruction, lowest and highest workload.
    pub cmos: Pair,
    /// E_cell at SS 125 °C over E_cell at TT 25 °C, low and high end.
    pub hot: Pair,
    /// E_cell at this corner over E_cell at TT 25 °C, low and high end.
    pub ratio: Pair,
    /// The η points (rounded to 4 places): lowest locked run, main low,
    /// main high.
    pub eta: [f64; 3],
    /// The slice per bit with copies, median and p90 wire.
    pub slice: Pair,
    /// The measured memory step, where the pick has a bank slice.
    pub memory: Option<Word>,
}

fn rising(a: f64, b: f64) -> Pair {
    (a.min(b), a.max(b))
}

fn dp<'t>(
    t: &'t Table,
    unit: &str,
    hz: &str,
    wire: &str,
    corner: (&str, &str),
) -> Result<Row<'t>, String> {
    t.one(&[
        ("unit", unit),
        ("clock_hz", hz),
        ("wire", wire),
        ("corner", corner.0),
        ("temp_c", corner.1),
    ])
}

#[derive(Clone, Copy)]
struct Parts {
    e: Pair,
    dlv: Pair,
    e_dp: Pair,
    dlv_dp: Pair,
    slice: Pair,
    hold: Pair,
}

fn parts(
    i: &Inputs,
    hz: &str,
    corner: (&str, &str),
    flops: f64,
    has_p90: bool,
) -> Result<Parts, String> {
    let t = i.datapath;
    let lo = dp(t, "prefix", hz, "median", corner)?;
    let hi = match has_p90 {
        false => lo,
        true => dp(t, "prefix", hz, "p90", corner)?,
    };
    let rf = dp(t, "rf", hz, "median", corner)?;
    let l = WORD_LEVELS / SLICE_LEVELS;
    let slice = |r: &Row| -> Result<f64, String> { Ok(r.num("own_j")? + r.num("copies_j")?) };
    let dlv = |r: &Row| -> Result<f64, String> {
        let s = r.num("stages")?;
        Ok(r.num("clocks_delivered_j")? * (s + r.num("copy_stages")?) / s)
    };
    let w = WORD_BITS as f64;
    let bits = (REGISTERS * w, flops);
    let s_lo = slice(&lo)?;
    let s_hi = if has_p90 { slice(&hi)? } else { s_lo };
    let slice_pair = (s_lo, s_hi);
    let d_lo = dlv(&lo)?;
    let d_hi = if has_p90 { dlv(&hi)? } else { d_lo };
    let e_dp = (w * slice_pair.0 * l, w * slice_pair.1 * l);
    let d_dp = (w * d_lo * l, w * d_hi * l);
    let hold = (rf.num("own_j")?, rf.num("clocks_delivered_j")?);
    let e = (e_dp.0 + bits.0 * hold.0, e_dp.1 + bits.1 * hold.0);
    let d = (d_dp.0 + bits.0 * hold.1, d_dp.1 + bits.1 * hold.1);
    Ok(Parts {
        e,
        dlv: d,
        e_dp,
        dlv_dp: d_dp,
        slice: slice_pair,
        hold,
    })
}

fn bank_summary(bank: &Table, h: &str) -> Result<(Pair, f64, Pair), String> {
    let pick_hz_col = bank.col("pick_hz")?;
    let kind_col = bank.col("kind")?;
    let ct_col = bank.col("ct_per_delivered")?;
    let eta_lo_col = bank.col("eta_drive_lo")?;
    let eta_hi_col = bank.col("eta_drive_hi")?;
    let mut any = false;
    let mut any_main = false;
    let mut r_lo = f64::INFINITY;
    let mut r_hi = f64::NEG_INFINITY;
    let mut low = f64::INFINITY;
    let mut main_lo = f64::INFINITY;
    let mut main_hi = f64::NEG_INFINITY;
    for (idx, row) in bank.rows.iter().enumerate() {
        if row[pick_hz_col] != h {
            continue;
        }
        any = true;
        let ct = Table::parse_cell(idx, "ct_per_delivered", &row[ct_col])?;
        r_lo = r_lo.min(ct);
        r_hi = r_hi.max(ct);
        let elo = Table::parse_cell(idx, "eta_drive_lo", &row[eta_lo_col])?;
        low = low.min(elo);
        if row[kind_col] == "main" {
            any_main = true;
            main_lo = main_lo.min(elo);
            let ehi = Table::parse_cell(idx, "eta_drive_hi", &row[eta_hi_col])?;
            main_hi = main_hi.max(ehi);
        }
    }
    if !any {
        return Err(format!("no rows for [(\"pick_hz\", {h:?})]"));
    }
    if !any_main {
        let msg = format!("no rows for [(\"pick_hz\", {h:?}), (\"kind\", \"main\")]");
        return Err(msg);
    }
    Ok(((r_lo, r_hi), low, (main_lo, main_hi)))
}

/// The lowest and highest of column `col` of `t`'s rows matching `want`.
pub fn span(t: &Table, col: &str, want: &[(&str, &str)]) -> Result<Pair, String> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut any = false;
    let mut col_idx = None;
    t.visit_matching(want, |idx, cells| {
        let c = match col_idx {
            Some(c) => c,
            None => {
                let c = t.col(col)?;
                col_idx = Some(c);
                c
            }
        };
        let x = Table::parse_cell(idx, col, &cells[c])?;
        any = true;
        lo = lo.min(x);
        hi = hi.max(x);
        Ok(())
    })?;
    if any {
        Ok((lo, hi))
    } else {
        Err(format!("no rows for {want:?}"))
    }
}

pub(crate) struct PickDetail {
    pub pick: Pick,
    pub rf_dlv_bit: f64,
    pub e_ss125: Pair,
    pub d_ss125: Pair,
}

pub(crate) fn pick_detail(i: &Inputs, hz: f64, corner: Corner) -> Result<PickDetail, String> {
    let h = format!("{hz}");
    let flops = i.baseline.named_num("flops")?;
    let p90_key = [("unit", "prefix"), ("clock_hz", &h), ("wire", "p90")];
    let has_p90 = i.datapath.any_match(&p90_key)?;
    let cur = parts(i, &h, corner, flops, has_p90)?;
    let tt = if corner == TYPICAL {
        cur
    } else {
        parts(i, &h, TYPICAL, flops, has_p90)?
    };
    let hot = if corner == ("SS", "125") {
        cur
    } else {
        parts(i, &h, ("SS", "125"), flops, has_p90)?
    };
    let pj = span(i.baseline, "pj_per_instr", &[])?;
    let (r, low, main) = bank_summary(i.bank, &h)?;
    let round = |x: f64| (x * 1e4).round() / 1e4;
    let eta = [round(low), round(main.0), round(main.1)];
    let ends = (
        eta.iter().copied().fold(f64::INFINITY, f64::min),
        eta.iter().copied().fold(0.0, f64::max),
    );
    let pick = Pick {
        hz,
        e_cell: cur.e,
        e_dp: cur.e_dp,
        hold_bit: cur.hold.0,
        bits: (REGISTERS * WORD_BITS as f64, flops),
        dlv: cur.dlv,
        dlv_dp: cur.dlv_dp,
        r,
        d: (r.0 * cur.dlv.0, r.1 * cur.dlv.1),
        cmos: (pj.0 * 1e-12, pj.1 * 1e-12),
        hot: rising(hot.e.0 / tt.e.0, hot.e.1 / tt.e.1),
        ratio: rising(cur.e.0 / tt.e.0, cur.e.1 / tt.e.1),
        eta,
        slice: cur.slice,
        memory: exch::word(i.exch, hz, ends, r)?,
    };
    Ok(PickDetail {
        pick,
        rf_dlv_bit: cur.hold.1,
        e_ss125: hot.e,
        d_ss125: (r.0 * hot.dlv.0, r.1 * hot.dlv.1),
    })
}

/// The composition at `hz` and `corner`: E_cell, D and the held bits from
/// that corner's runs; r, η, E_CMOS and the memory class at TT 25 °C.
pub fn pick(i: &Inputs, hz: f64, corner: Corner) -> Result<Pick, String> {
    Ok(pick_detail(i, hz, corner)?.pick)
}
