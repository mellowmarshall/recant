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
    let mut out: Vec<(String, String)> = Vec::new();
    for r in datapath.select(&[("unit", "prefix"), ("clock_hz", &format!("{hz}"))])? {
        let c = (r.cell("corner")?.to_string(), r.cell("temp_c")?.to_string());
        if !out.contains(&c) {
            out.push(c);
        }
    }
    Ok(out)
}

/// The calibration line of the set `name` at pick `hz` and `corner`: its
/// word, its gate state and why; `memory` when its memory class is measured.
fn calibration(hz: f64, corner: Corner, name: &str, memory: bool) -> String {
    let mhz = hz / 1e6;
    let stays = match memory {
        true => {
            "every assume line and every class cost below but memory ([SIM on I], #996) stays [I]"
        }
        false => "every assume line and class cost below stays [I]",
    };
    let (c, t) = corner;
    let head = match corner == TYPICAL {
        true => format!(
            "stage 2 of the simulation gate (#23) at the {mhz} MHz pick: E_cell, D and eta from our simulations"
        ),
        false => format!(
            "stage 2 of the simulation gate (#23) at the {mhz} MHz pick, {c} {t} °C: E_cell and D from our simulations \
             at this corner; eta, r, the memory class and E_CMOS the TT 25 °C values [I], no run at this corner"
        ),
    };
    match (gate_closed(hz, corner), gate_closed(hz, TYPICAL)) {
        (true, _) => format!(
            "calibration  CALIBRATED  {name}  gate-closed  {head}; CALIBRATED as all four #2 §2 criteria pass \
             at TT 25 °C / {mhz} MHz: {CRITERIA}; {stays}"
        ),
        (false, true) => format!(
            "calibration  UNCALIBRATED  {name}  gate-open  {head}; UNCALIBRATED as criterion 3 is open at this corner: \
             the c1536 power-clock lock (#774, PR #952) ran at TT 25 °C only (the bank's corners: #586); criterion 4 \
             passes at {c} {t} °C too (#301, PR #303)"
        ),
        (false, false) => format!(
            "calibration  UNCALIBRATED  {name}  gate-open  {head}; UNCALIBRATED as criterion 3 is open at this pick: \
             the c1536 power-clock lock (#774, PR #952) ran at 10 MHz only; criterion 4 passes at {mhz} MHz too (#301, PR #303)"
        ),
    }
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

fn n(x: f64) -> String {
    format!("{x:.4e}")
}

fn fj(x: Pair) -> String {
    format!("{:.1}..{:.1} fJ", x.0 * 1e15, x.1 * 1e15)
}

fn pj(x: Pair) -> String {
    format!("{:.2}..{:.2} pJ", x.0 * 1e12, x.1 * 1e12)
}

/// A pair in rising order.
fn rising(a: f64, b: f64) -> Pair {
    (a.min(b), a.max(b))
}

/// The datapath row of `unit` at `hz`, `wire` and `corner`.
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

/// E_cell, E_dlv and their datapath parts at `hz` and `corner`, with the
/// slice and the hold energy.
fn parts(i: &Inputs, hz: &str, corner: (&str, &str)) -> Result<[Pair; 5], String> {
    let t = i.datapath;
    let lo = dp(t, "prefix", hz, "median", corner)?;
    let p90 = t.select(&[("unit", "prefix"), ("clock_hz", hz), ("wire", "p90")])?;
    let hi = match p90.is_empty() {
        true => lo,
        false => dp(t, "prefix", hz, "p90", corner)?,
    };
    let rf = dp(t, "rf", hz, "median", corner)?;
    let l = WORD_LEVELS / SLICE_LEVELS;
    let slice = |r: &Row| -> Result<f64, String> { Ok(r.num("own_j")? + r.num("copies_j")?) };
    let dlv = |r: &Row| -> Result<f64, String> {
        let s = r.num("stages")?;
        Ok(r.num("clocks_delivered_j")? * (s + r.num("copy_stages")?) / s)
    };
    let w = WORD_BITS as f64;
    let bits = (REGISTERS * w, i.baseline.named_num("flops")?);
    let e_dp = (w * slice(&lo)? * l, w * slice(&hi)? * l);
    let d_dp = (w * dlv(&lo)? * l, w * dlv(&hi)? * l);
    let hold = (rf.num("own_j")?, rf.num("clocks_delivered_j")?);
    let e = (e_dp.0 + bits.0 * hold.0, e_dp.1 + bits.1 * hold.0);
    let d = (d_dp.0 + bits.0 * hold.1, d_dp.1 + bits.1 * hold.1);
    Ok([e, d, e_dp, d_dp, (slice(&lo)?, slice(&hi)?)])
}

/// The lowest and highest of column `col` of `t`'s rows matching `want`.
pub fn span(t: &Table, col: &str, want: &[(&str, &str)]) -> Result<Pair, String> {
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

/// End-matched `(E_cell, D, (rf_own_j, rf_clocks_delivered_j))` at `hz` and
/// `corner` using the exact composition of [`pick`].
pub(crate) fn corner_energy(
    i: &Inputs,
    hz: f64,
    corner: (&str, &str),
) -> Result<(Pair, Pair, Pair), String> {
    let h = format!("{hz}");
    let [e, dlv, ..] = parts(i, &h, corner)?;
    let r = span(i.bank, "ct_per_delivered", &[("pick_hz", &h)])?;
    let rf = dp(i.datapath, "rf", &h, "median", corner)?;
    Ok((
        e,
        (r.0 * dlv.0, r.1 * dlv.1),
        (rf.num("own_j")?, rf.num("clocks_delivered_j")?),
    ))
}

/// The composition at `hz` and `corner`: E_cell, D and the held bits from
/// that corner's runs; r, η, E_CMOS and the memory class at TT 25 °C.
pub fn pick(i: &Inputs, hz: f64, corner: Corner) -> Result<Pick, String> {
    let h = format!("{hz}");
    let [e, dlv, e_dp, dlv_dp, slice] = parts(i, &h, corner)?;
    let [tt, ..] = parts(i, &h, TYPICAL)?;
    let [hot, ..] = parts(i, &h, ("SS", "125"))?;
    let pj = span(i.baseline, "pj_per_instr", &[])?;
    let r = span(i.bank, "ct_per_delivered", &[("pick_hz", &h)])?;
    let low = span(i.bank, "eta_drive_lo", &[("pick_hz", &h)])?.0;
    let main = (
        span(i.bank, "eta_drive_lo", &[("pick_hz", &h), ("kind", "main")])?.0,
        span(i.bank, "eta_drive_hi", &[("pick_hz", &h), ("kind", "main")])?.1,
    );
    let round = |x: f64| (x * 1e4).round() / 1e4;
    let eta = [round(low), round(main.0), round(main.1)];
    let ends = (
        eta.iter().copied().fold(f64::INFINITY, f64::min),
        eta.iter().copied().fold(0.0, f64::max),
    );
    Ok(Pick {
        hz,
        e_cell: e,
        e_dp,
        hold_bit: dp(i.datapath, "rf", &h, "median", corner)?.num("own_j")?,
        bits: (REGISTERS * WORD_BITS as f64, i.baseline.named_num("flops")?),
        dlv,
        dlv_dp,
        r,
        d: (r.0 * dlv.0, r.1 * dlv.1),
        cmos: (pj.0 * 1e-12, pj.1 * 1e-12),
        hot: rising(hot.0 / tt.0, hot.1 / tt.1),
        ratio: rising(e.0 / tt.0, e.1 / tt.1),
        eta,
        slice,
        memory: exch::word(i.exch, hz, ends, r)?,
    })
}

/// The names of the sets written at pick `hz`'s corners other than TT
/// 25 °C ([`CORNER_SETS`]).
fn corner_sets(hz: f64) -> Vec<String> {
    let pick = PICKS.iter().find(|p| p.0 == hz).map_or("", |p| p.1);
    CORNER_SETS
        .iter()
        .filter(|s| s.0 == hz)
        .map(|s| set_name(pick, s.1))
        .collect()
}

/// `xs` as a list: `a`, `a and b`, `a, b and c`.
fn listed(xs: &[String]) -> String {
    match xs.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// What no figure of the set at `p` (pick `hz`, `corner`) includes; `held`
/// the corners of the pick's datapath runs ([`corners`]).
pub fn omitted(p: &Pick, hz: f64, corner: Corner, held: &[(String, String)]) -> String {
    let tt = match corner == TYPICAL {
        true => "",
        false => "TT value, no run at this corner: ",
    };
    let memory = match &p.memory {
        Some(w) => format!(
            "the data memory beyond one bank slice's word EXCH: the bank's standing hold ({tt}{:.1}..{:.1} aJ per held bit and cycle \
             with its bank share at the memory class's ends, PR #745; a stopped sub-column pays only #301's stop and restart), \
             its bank select and the routing between slices",
            w.hold.0 * 1e18,
            w.hold.1 * 1e18
        ),
        None => "the data memory beyond its [I] class cost".to_string(),
    };
    let runs: Vec<String> = held.iter().map(|(c, t)| format!("{c} {t} °C")).collect();
    let runs = match runs.is_empty() {
        true => "no corner".to_string(),
        false => listed(&runs),
    };
    let (lo, hi) = p.hot;
    let (c, t) = corner;
    let corners = match (corner == TYPICAL, corner_sets(hz).as_slice()) {
        (true, []) => format!(
            "every corner but TT 25 °C (at SS 125 °C E_cell is {lo:.2}..{hi:.2}x; no set at this pick)"
        ),
        (true, [set]) => format!(
            "every corner but TT 25 °C (at SS 125 °C E_cell is {lo:.2}..{hi:.2}x: the set {set})"
        ),
        (true, sets) => format!(
            "every corner but TT 25 °C (at SS 125 °C E_cell is {lo:.2}..{hi:.2}x; the corner sets {})",
            listed(sets)
        ),
        (false, _) => {
            let sram_vt = match sram_vt_from_tt(corner) {
                true => {
                    " and on the SRAM Vt shift (the TT 25 °C fit in this corner's runs, [I], assume corner-sram-vt-tt)"
                }
                false => "",
            };
            format!(
                "every corner but {c} {t} °C, and this corner's effect on eta, r, the memory class and E_CMOS (TT 25 °C values here, [I]; \
                 at {c} {t} °C E_cell is {:.2}..{:.2}x TT 25 °C's){sram_vt}",
                p.ratio.0, p.ratio.1
            )
        }
    };
    format!(
        "instruction fetch and decode and the control logic; {memory}; {corners}; the datapath runs hold {runs} only; \
         the 100 MHz pick (no bank run, no p90 pick)"
    )
}

/// The text of the set `name` at pick `hz` and `corner`.
pub fn stage2(i: &Inputs, hz: f64, corner: Corner, name: &str) -> Result<String, String> {
    let p = pick(i, hz, corner)?;
    let mhz = hz / 1e6;
    let typical = corner == TYPICAL;
    let sram_tt = sram_vt_from_tt(corner);
    let (sram, sram_d) = match sram_tt {
        true => (
            " with the SRAM Vt shift fitted at TT 25 °C (assume corner-sram-vt-tt)",
            "; SRAM Vt shift fitted at TT 25 °C: assume corner-sram-vt-tt",
        ),
        false => ("", ""),
    };
    let (tt, cmos_tt, eta_tag, eta_tt) = match typical {
        true => ("", "", "SIM on I", ""),
        false => (
            "; r: TT value, no run at this corner (assume corner-r-tt)",
            "; TT value, no run at this corner (assume corner-cmos-tt)",
            "I",
            "TT value, no run at this corner: ",
        ),
    };
    let mut etas: Vec<String> = Vec::new();
    for x in p.eta {
        let s = format!("{x}");
        if !etas.contains(&s) {
            etas.push(s);
        }
    }
    let measured = match &p.memory {
        Some(_) => &exch::ASSUMPTIONS[..],
        None => &[],
    };
    let at_corner = match typical {
        true => &[][..],
        false => &CORNER_ASSUMPTIONS[..],
    };
    let sram_assume = match sram_tt {
        true => std::slice::from_ref(&CORNER_SRAM_VT_TT),
        false => &[][..],
    };
    let assumes: String = ASSUMPTIONS
        .iter()
        .chain(measured)
        .chain(at_corner)
        .chain(sram_assume)
        .map(|(a, s)| format!("assume  {a}  {s}\n"))
        .collect();
    let eta = (
        p.eta.iter().copied().fold(f64::INFINITY, f64::min),
        p.eta.iter().copied().fold(0.0, f64::max),
    );
    let memory = p
        .memory
        .as_ref()
        .map(|w| exch::class_line(w, p.cmos, eta, p.r, mhz, typical));
    let classes: Vec<&str> = i
        .assumed
        .lines()
        .filter(|l| l.starts_with("class "))
        .map(|l| match (&memory, l.starts_with("class memory ")) {
            (Some(m), true) => m.as_str(),
            _ => l,
        })
        .collect();
    let held = corners(i.datapath, hz)?;
    let (c, t) = corner;
    Ok(format!(
        "# GENERATED from crates/recant-energy/data/lal2_datapath.tsv and crates/recant-energy/data/baseline_a.tsv and crates/recant-energy/model/bank_eta.tsv and crates/recant-energy/params/assumed.params and crates/recant-energy/data/lal2_exch_hier.tsv by crates/recant-energy (recant-calibrate); do not edit\n\
         # crates/recant-energy/src/calibrate.rs states the composition; scripts/generate/all.sh regenerates this file.\n\
         # The format: crates/recant-energy/src/params.rs.\n\n\
         {}\n\n\
         E_cell/E_CMOS  {}..{}  [SIM on I]  one PISA-T step at {mhz} MHz, {c} {t} °C{sram}: E_cell {} = slice {:.1} aJ (median wire) .. {:.1} aJ \
         (p90 wire; = median where the pick has none) per bit with copies x W {WORD_BITS} x L {WORD_LEVELS}/{SLICE_LEVELS} = {}; held bits {}..{} \
         x hold {:.1} aJ per bit per cycle = {} (#20 PR #294); over E_CMOS {:.2}..{:.2} pJ per RV32 instruction, the lowest and highest of \
         Baseline A's {} workloads (gated PicoRV32 at 500 MHz, #22, the #960 run{cmos_tt}); the low end divides the low E_cell by the high E_CMOS\n\n\
         D/E_CMOS  {}..{}  [SIM on I]  the C_T·V² per step: clocks' delivered energy {} (#20 decks{sram_d}) x C_T·V² per delivered {:.3}..{:.3} \
         (the #18 bank, PR #296, sized for 20 pF: assume bank-20pF{tt}) = {}; over the same E_CMOS\n\n\
         eta  {}  [{eta_tag}]  {eta_tt}the #18 bank at {mhz} MHz (PR #296, #142's basis): lowest locked run {} (Q models, alternating trace), \
         main gcd runs {}..{} (class-cost ends, driver efficiency 0.5..0.8 [I])\n\n\
         omitted  {}\n\n{assumes}\n{}\n",
        calibration(hz, corner, name, p.memory.is_some()),
        n(p.e_cell.0 / p.cmos.1),
        n(p.e_cell.1 / p.cmos.0),
        fj(p.e_cell),
        p.slice.0 * 1e18,
        p.slice.1 * 1e18,
        fj(p.e_dp),
        p.bits.0,
        p.bits.1,
        p.hold_bit * 1e18,
        fj((p.bits.0 * p.hold_bit, p.bits.1 * p.hold_bit)),
        p.cmos.0 * 1e12,
        p.cmos.1 * 1e12,
        i.baseline.rows.len(),
        n(p.d.0 / p.cmos.1),
        n(p.d.1 / p.cmos.0),
        fj(p.dlv),
        p.r.0,
        p.r.1,
        pj(p.d),
        etas.join(","),
        p.eta[0],
        p.eta[1],
        p.eta[2],
        omitted(&p, hz, corner, &held),
        classes.join("\n\n"),
    ))
}
