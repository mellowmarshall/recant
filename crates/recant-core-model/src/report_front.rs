//! The measured front end's figures (#419 on #36) against Baseline A, as
//! markdown: each M beside #410's restated M (`#410 restated → #419
//! measured`), as run, idle stopped and with a full barrel, every figure
//! with its stage-2 set's label (CALIBRATED at 10 MHz, UNCALIBRATED at
//! 1 MHz: #23's gate state at each pick).
//!
//! **Wire ends.** `dec5_31` and `eq5` low end median, high end p90; the
//! median-only units (`rf_hold_*`, `ts_row_*`, `bl_*`) median at both ends,
//! each with r's own end.
//!
//! **Meter.** A front-table row's delivered energy is its units' sum, while
//! r rests on the sources' total: the measured side reads about 1–3 %
//! conservative (high).

use recant_energy::calibrate::Pair;

use crate::energy::{Baseline, Gating, Hold, Prices};
use crate::front_measured::{FrontPrices, MeasuredLedger, full_barrel_measured_front};
use crate::report::Workload;

/// What the measured front end assumes, each [I] item tagged.
pub const MEASURED_FRONT_ASSUMPTIONS: [(&str, &str); 11] = [
    (
        "row-price",
        "a measured row at η is own + copies + (1 - η)·r·delivered, its delivered energy already its copies' clocks included [SIM]",
    ),
    (
        "wire-ends",
        "dec5_31 and eq5: low end median wire with r's low end, high end p90 wire with r's high end; rf_hold_*, ts_row_* and bl_* are median-only rows, priced median at both ends (low with r's low end, high with r's high end); a p90 row of a median-only unit is refused, not left unread",
    ),
    (
        "meter",
        "a front-table row's delivered energy is its units' sum, while r rests on the sources' total, so the measured side reads about 1-3 % conservative (high)",
    ),
    (
        "ring-hold",
        "[I] each held context's 31 x 34 read bits priced at rf_hold_p{P}_ring (P = 5 single issue, 10 dual) as a delta on the held bit's price; PC, BR, DIR, the latches and the control bits stay at the held bit's price; the delta may be negative at high η (the held bit's price includes one arm and one sense stage)",
    ),
    (
        "stopped-ring",
        "[I] idle stopped reuses #410's stopped intervals unchanged (the break-even on the held bit's price), so the stopped intervals are the same on both sides of the comparison",
    ),
    (
        "sense-idle",
        "[I] deck 1a's sense stage (rf_hold_p{P}_sense over its stages) stands for the 31-row segment's idle sense stage: one per column per read port per context, every read port-cycle",
    ),
    (
        "write-wordline",
        "[I] the measured thread-select word line drives 34 read arms and stands for the write ports' word line; a row an operand read, an uncompute or a write selects is ts_row_sel_a31, every other row-cycle of the 7 ports ts_row_unsel_a31",
    ),
    (
        "columns",
        "[I] bl_column_idle_a31 per column per read port-cycle per context and bl_read_a31 per bit read (in place of #410's 34 SE per read); the write ports have no bit-line term",
    ),
    (
        "logic-kept",
        "[I] dec5_31 per port per lane-cycle and eq5 per alias pair per lane-cycle and per bundle compare replace their SE; the opcode decode, the rest of the trap checks (a + tree(a), compares with a constant), the re-decodes, the bundle flags and their tree, the PC add and the control's held bits stay at #410's prices",
    ),
    (
        "shape",
        "measured for 31-row segments of 34 read bits, 5 contexts and 5 (10) read ports per stored bit; another core shape is refused, not priced at the SE",
    ),
    (
        "no-sensitivities",
        "#410's sensitivities (read gates, no thread select, context share stopped) are not restated on the measured side",
    ),
];

/// The head of the A/B table: η, then [`measured_cells`]' columns.
pub const MEASURED_HEAD: &str =
    "| η | as run (clocked, all N) | idle stopped (#301) | full barrel |\n|---|---|---|---|\n";

fn over(c: f64, x: Pair) -> Pair {
    (c / x.1, c / x.0)
}

/// Register writes per instruction retired.
pub fn writes_per_instr(w: &Workload) -> f64 {
    w.events.rf_writes as f64 / w.events.retired as f64
}

/// M per run of `w` against `b` with the measured front end at `prices`
/// and `eta`: as run (clocked, all N), idle stopped and with a full barrel.
pub fn measured_m(
    w: &Workload,
    b: &Baseline,
    prices: (&Prices, &FrontPrices),
    eta: f64,
) -> Result<[Pair; 3], String> {
    let m = |h| {
        let l = MeasuredLedger::of(w.events, &w.bits, prices, eta, Gating::Clocked, h)?;
        let c = l.core();
        Ok::<Pair, String>(over(b.energy, (c.0 / w.runs, c.1 / w.runs)))
    };
    let k = w.events.per_slot();
    let (r, wr) = (w.reads_per_instr(), writes_per_instr(w));
    let x = full_barrel_measured_front(&w.bits, prices, eta, k, r, wr)?;
    let n = w.instrs_per_run();
    Ok([
        m(Hold::All)?,
        m(Hold::Stopped)?,
        over(b.energy, (x.0 * n, x.1 * n)),
    ])
}

fn r(x: Pair) -> String {
    format!("{:.3}–{:.3}", x.0, x.1)
}

/// The A/B table's cells of `w` at `prices` and `eta` after the η: M #410
/// restated → #419 measured, each low to high to 3 places.
pub fn measured_cells(
    w: &Workload,
    b: &Baseline,
    prices: (&Prices, &FrontPrices),
    eta: f64,
) -> Result<String, String> {
    let (x, y) = (w.restated(b, prices.0, eta), measured_m(w, b, prices, eta)?);
    let c = |i: usize| format!("{} → {}", r(x[i]), r(y[i]));
    Ok(format!("{} | {} | {} |", c(0), c(1), c(2)))
}

/// The measured front end's report of `w` against `b` at every pick of
/// `prices`, each with its label.
pub fn measured_markdown(
    w: &Workload,
    b: &Baseline,
    prices: &[(Prices, FrontPrices)],
) -> Result<String, String> {
    let mut s = format!(
        "\n**Measured front end (#419): {}.** M per run, #410 restated → #419 measured: the register \
         file's ports (decoders, thread select, columns, sense stages, the read bits' ring) and the ID \
         compares priced from the committed front-end SPICE rows, the rest of the front end as #410. \
         dec5_31 and eq5 low end median, high end p90; rf_hold_*, ts_row_* and bl_* median-only rows, \
         median at both ends. Front-table delivered energies are the units' sum, r rests on the \
         sources' total: the measured side reads about 1–3 % conservative (high). Unmeasured items are \
         [I] (`report_front::MEASURED_FRONT_ASSUMPTIONS`).\n",
        w.name
    );
    for (p, fp) in prices {
        s += &format!("\n**{}** ({}):\n\n{MEASURED_HEAD}", p.name, p.label());
        for &eta in p.etas() {
            s += &format!("| {eta} | {}\n", measured_cells(w, b, (p, fp), eta)?);
        }
    }
    Ok(s)
}

/// The measured front end's assumptions, as markdown.
pub fn measured_assumptions() -> String {
    let mut s = String::from("\n**Assumptions of the measured front end (#419):**\n");
    for (name, text) in MEASURED_FRONT_ASSUMPTIONS {
        s += &format!("- `{name}`: {text}\n");
    }
    s
}
