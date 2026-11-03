//! The clock sections of the S2LAL report (issue #88): the energy each clock
//! phase delivers and gets back per cycle, and the clock-supply efficiency
//! the cells' advantage needs.

use std::fmt::Write as _;

use crate::clocks::TICKS;
use crate::s2lal::Cell;
use crate::s2lal_load::Fanout;
use crate::s2lal_reference::RANDOM_ALPHA;
use crate::s2lal_report::{aj, outputs, ps};
use crate::s2lal_sweep::{FLAVORS, PHASE_RAMPS, Results};

/// The supply efficiency below which a cell of `e` per operation, whose
/// clocks deliver `d`, plus its supply's loss `(1 − η) d` uses more than
/// `cmos`: `1 − (cmos − e) / d`.
pub fn eta_break_even(e: f64, d: f64, cmos: f64) -> f64 {
    1.0 - (cmos - e) / d
}

/// The supply efficiency at which its loss adds `rise · e`: `1 − rise e / d`.
pub fn eta_rise(e: f64, d: f64, rise: f64) -> f64 {
    1.0 - rise * e / d
}

/// The clock-supply efficiency section.
pub fn supply(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Clock-supply efficiency needed (0.7 V, buffer load)\n\n\
The clocks circulate D per operation (the sum of the phases' delivered energy below), far more than the cell \
dissipates (E). A resonant supply that loses a fraction (1 − η) of D adds (1 − η)·D to E. η(2×E) = 1 − E/D \
is the efficiency at which the supply's loss equals the cell's (E doubles); η(break-even) = 1 − (CMOS − E)/D \
is the efficiency below which the cell plus its supply uses more than the conventional inverter (FO1, α = ¼, \
same cycle time; per operation, and per output for the CSWAP and the latch pair). η(+10%) = 1 − 0.1·E/D keeps \
the supply's addition to 10% of E. The advantage ratios above (e.g. 4–6× for the LVT buffer) hold only for a \
supply near η(+10%), about 99.7%; a supply losing 3% of the circulated energy already about doubles E.\n\n\
| cell | flavor | ramp (ps) | D (aJ/op) | E (aJ/op) | η(+10%) | η(2×E) | CMOS FO1 α=¼ (aJ) | η(break-even), per op | η(break-even), per output |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    let be = |c: f64, e: f64, d: f64| {
        if c <= e {
            "never (E > CMOS)".to_string()
        } else {
            format!("{:.4}", eta_break_even(e, d, c))
        }
    };
    for cell in Cell::ALL {
        for f in FLAVORS {
            for ramp in PHASE_RAMPS {
                let Some(p) = r.point(cell, f, Fanout::Buffer, 0.7, ramp) else {
                    continue;
                };
                let o = &p.outcome;
                let n = o.ops as f64;
                let (d, e) = (o.clocks().delivered / n, o.per_op());
                let pl = r.cmos_leak_of(f, 0.7).unwrap_or(f64::NAN);
                let cm = r.cmos_at(f, 0.7, ramp, 2).expect("cmos").at_activity(
                    RANDOM_ALPHA,
                    p.timing.cycle(),
                    pl,
                );
                let k = outputs(cell);
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {:.4} | {:.4} | {} | {} | {} |",
                    cell.name(),
                    f.lib(),
                    ps(ramp),
                    aj(d),
                    aj(e),
                    eta_rise(e, d, 0.1),
                    eta_rise(e, d, 1.0),
                    aj(cm),
                    be(cm, e, d),
                    be(cm, e / k, d / k)
                );
            }
        }
    }
}

/// The per-phase energy section.
pub fn phases(out: &mut String, r: &Results) {
    let ph: Vec<String> = (0..TICKS).map(|i| format!("φ{i} d / r")).collect();
    let _ = writeln!(
        out,
        "\n## Energy per clock phase per cycle (0.7 V, buffer load)\n\n\
Delivered / returned by each clock source per cycle (aJ), averaged over the window, with the clocks' net per \
cycle and recovered fraction (returned / delivered). The delivered energy is what a resonant supply must \
circulate each cycle; for the cell's own loss to dominate, the supply's loss per cycle must stay well below the \
clocks' net.\n\n\
| cell | flavor | ramp (ps) | {} | clocks net (aJ) | returned / delivered |\n|---|---|---|{}---|---|",
        ph.join(" | "),
        "---|".repeat(TICKS)
    );
    for cell in Cell::ALL {
        for f in FLAVORS {
            for ramp in PHASE_RAMPS {
                let Some(p) = r.point(cell, f, Fanout::Buffer, 0.7, ramp) else {
                    continue;
                };
                let o = &p.outcome;
                let n = o.ops as f64;
                let mut row = format!("| {} | {} | {} |", cell.name(), f.lib(), ps(ramp));
                for p in &o.phases {
                    let _ = write!(row, " {} / {} |", aj(p.delivered / n), aj(p.returned / n));
                }
                let c = o.clocks();
                let _ = writeln!(
                    out,
                    "{row} {} | {:.4} |",
                    aj(c.net() / n),
                    c.returned / c.delivered
                );
            }
        }
    }
}
