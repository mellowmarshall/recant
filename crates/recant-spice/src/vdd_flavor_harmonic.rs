//! The #16 datapath picks re-checked with the harmonic clocks (issue
//! #274): the rule of [`crate::vdd_flavor_pick`] (every datapath cell
//! within [`MARGIN`] of the bench tolerances over the measurement window at
//! every corner and temperature, and within the plain tolerances one swept
//! supply step lower) applied with each bank of [`harmonic_banks`] in place
//! of the trapezoid. [`crate::vdd_flavor_candidates`] runs it through the
//! trapezoid grid's candidates in rank order with each bank, as it does
//! with the trapezoid, so a pick that fails with a bank is replaced by the
//! next point that passes with it. [`report`] writes, per pick and
//! bank, the margin used per corner, temperature and cell, the droop step,
//! the energy the bank adds per operation at TT 25 °C, and the point the
//! rule picks with the bank.

use std::fmt::Write;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_report::{aj, header};
use crate::s2lal::{ACT, Cell};
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_candidates::{HARMONIC_ORDER, harmonic_banks};
use crate::vdd_flavor_pick::{self as pick, DATAPATH_CELLS, MARGIN, PICK_RAMPS, Pick};
use crate::vdd_flavor_report::{mhz, pct, step_mv};
use crate::vdd_flavor_results::Results;

/// The pick of the rule at `ramp` with clock `shape` (`None`: no point
/// passes, or its runs are not complete).
pub fn pick_with(r: &Results, shape: &Shape, ramp: f64) -> Option<Pick> {
    pick::best(r, shape, &DATAPATH_CELLS, ramp)
}

/// Whether the point `p` passes the rule at `ramp` with clock `shape`.
pub fn passes(r: &Results, shape: &Shape, p: &Pick, ramp: f64) -> bool {
    pick::eligible(
        r,
        shape,
        &DATAPATH_CELLS,
        &Cond::all(),
        p.flavor,
        p.vdd,
        ramp,
    )
}

/// The rule's verdict on `p` with clock `shape`: `yes`, `no` (a finished
/// run uses more than its limit, or could not finish), or `incomplete`
/// (runs missing, none beyond its limit yet).
pub fn verdict(r: &Results, shape: &Shape, p: &Pick, ramp: f64) -> &'static str {
    if passes(r, shape, p, ramp) {
        return "yes";
    }
    let steps = [Some((p.vdd, MARGIN)), pick::below(p.vdd).map(|v| (v, 1.0))];
    let mut missing = false;
    for (v, limit) in steps.into_iter().flatten() {
        let t = pick::clocks(v, ramp, shape);
        for &cell in &DATAPATH_CELLS {
            for c in Cond::all() {
                match r.run_with(cell, p.flavor, c, &t) {
                    Some(x) if pick::used(Some(x)) > limit => return "no",
                    Some(_) => {}
                    None => missing = true,
                }
            }
        }
    }
    if missing { "incomplete" } else { "no" }
}

/// The margin used by `cells` over `conds` at (`f`, `vdd`, `ramp`) with
/// clock `shape`, accounting for runs not made (see [`report`]).
fn entry(
    r: &Results,
    shape: &Shape,
    cells: &[Cell],
    conds: &[Cond],
    f: Flavor,
    vdd: f64,
    ramp: f64,
) -> String {
    let t = pick::clocks(vdd, ramp, shape);
    let runs: Vec<_> = cells
        .iter()
        .flat_map(|&c| conds.iter().map(move |&k| (c, k)))
        .map(|(c, k)| r.run_with(c, f, k, &t))
        .collect();
    let missing = runs.iter().filter(|x| x.is_none()).count();
    if missing == runs.len() {
        return "not run".into();
    }
    let worst = runs
        .iter()
        .flatten()
        .map(|x| pick::used(Some(x)))
        .fold(0.0, f64::max);
    match (pct(worst), missing) {
        (w, 0) => w,
        (w, _) if w == "fail" => w,
        (w, m) => format!("{w} ({m} not run)"),
    }
}

/// The worst adiabatic rule over the runs of the datapath cells with
/// clocks `t` at flavor `f` (% of Vdd), `—` if none measured it.
fn rule_worst(r: &Results, t: &Timing, f: Flavor) -> String {
    let v: Vec<f64> = DATAPATH_CELLS
        .iter()
        .flat_map(|&c| Cond::all().into_iter().map(move |k| (c, k)))
        .filter_map(|(c, k)| r.run_with(c, f, k, t)?.rule)
        .collect();
    if v.is_empty() {
        "—".into()
    } else {
        format!("{:.1}", 100.0 * v.iter().fold(0.0f64, |a, b| a.max(*b)))
    }
}

/// How far the swing check's reference moved at the sample times when it
/// came to follow the bank (issue #274 review): the largest difference,
/// over the sample times of `cell` in an always-active cycle, between the
/// ideal level (`Vdd` or 0) and the expected waveform, fraction of `Vdd`.
/// It bounds the change of a run's swing value between the two references.
pub fn sample_shift(cell: Cell, t: &Timing) -> f64 {
    let (valid, inactive) = cell.samples(t);
    let on = [true; 3];
    let at = |s: f64| crate::s2lal_checks::expected_hat(cell, t, &on, t.cycle() + s);
    let v = valid.iter().map(|&s| (at(s) - t.vdd).abs());
    let i = inactive.iter().map(|&s| at(s).abs());
    v.chain(i).fold(0.0, f64::max) / t.vdd
}

/// The clock's level at the start of its rising tick, fraction of `Vdd`.
pub fn edge_level(t: &Timing) -> f64 {
    t.hat_at(ACT, ACT as f64 * t.tick()) / t.vdd
}

/// The shapes of the check: the trapezoid, then each bank.
fn shapes() -> Vec<Shape> {
    let mut v = vec![Shape::Trapezoid];
    v.extend(harmonic_banks().map(Shape::Harmonic));
    v
}

fn energy(r: &Results, shape: &Shape, cell: Cell, p: &Pick, ramp: f64) -> Option<f64> {
    pick::typical_energy(r, shape, cell, p.flavor, p.vdd, ramp)
}

fn point(p: &Pick) -> String {
    format!("{} {:.2} V", p.flavor.lib(), p.vdd)
}

/// The harmonic-clock margins section (see the module notes).
pub fn report(out: &mut String, r: &Results) {
    let banks: Vec<Shape> = shapes().into_iter().skip(1).collect();
    let labels: Vec<String> = banks.iter().map(Shape::label).collect();
    let _ = writeln!(
        out,
        "## Harmonic-clock margins at the picks (#274)\n\nThe datapath picks re-checked under the same rule with the harmonic clocks of #269 (order {HARMONIC_ORDER}: {}) in place of the trapezoid: every datapath cell within {:.0}% of the bench tolerances over the measurement window at all {} corner × temperature pairs, and within the plain tolerances {} mV lower. If a pick fails with a bank, the rule goes on through the grid's candidates with that bank. The tracking check follows each bank's own edges (the clock over its whole pulse). Margins: the worst over the 15 pairs over the measurement window, % of the tolerances; `fail` beyond the plain tolerance; `not run` where no run was made (the rule's search stops a candidate's runs at the first one beyond its limit; the trapezoid pick's whole set is run); `(k not run)` where some were not. **Edge level:** the bank's clock at the start of its rising tick, % of Vdd (0 for the trapezoid): a clock-spec item for #269. **Adiabatic rule:** the worst distance of a driven input or helper from a rail while the clock it gates ramps (% of Vdd, over the point's runs; reported, not part of the rule). `incomplete`: runs missing and none beyond its limit yet.\n",
        labels.join(" and "),
        MARGIN * 100.0,
        Cond::all().len(),
        step_mv()
    );
    let mut cols: Vec<String> = ["clock", "trapezoid pick", "bank", "edge level %", "passes"]
        .map(String::from)
        .to_vec();
    cols.extend(DATAPATH_CELLS.map(|c| c.name().to_string()));
    cols.extend([
        format!("−{} mV", step_mv()),
        "adiabatic rule".into(),
        "pick with the bank".into(),
    ]);
    header(out, &cols);
    let mut picks = Vec::new();
    for ramp in PICK_RAMPS {
        let Some(p) = pick::datapath(r, ramp) else {
            continue;
        };
        picks.push((ramp, p));
        for shape in &banks {
            let t = pick::clocks(p.vdd, ramp, shape);
            let all = Cond::all();
            let cells: Vec<String> = DATAPATH_CELLS
                .iter()
                .map(|&c| entry(r, shape, &[c], &all, p.flavor, p.vdd, ramp))
                .collect();
            let droop = pick::below(p.vdd).map_or("—".into(), |v| {
                entry(r, shape, &DATAPATH_CELLS, &all, p.flavor, v, ramp)
            });
            let rule = rule_worst(r, &t, p.flavor);
            let edge = edge_level(&t);
            let v = verdict(r, shape, &p, ramp);
            let with = match pick_with(r, shape, ramp) {
                Some(q) => format!("{} ({} aJ)", point(&q), aj(q.energy)),
                None if v == "incomplete" => "—".into(),
                None => "none".into(),
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {:.1} | {} | {} | {droop} | {rule} | {with} |",
                mhz(ramp),
                point(&p),
                shape.label(),
                edge * 100.0,
                v,
                cells.join(" | ")
            );
        }
    }
    out.push('\n');
    let shift = |c: Cell, b: &Shape| {
        let t = pick::clocks(1.0, PICK_RAMPS[0], b);
        format!("{:.1}%", 100.0 * sample_shift(c, &t))
    };
    let lines: Vec<String> = banks
        .iter()
        .map(|b| {
            format!(
                "{}: buffer {}, latch {}",
                b.label(),
                shift(Cell::Buffer, b),
                shift(Cell::Latch, b)
            )
        })
        .collect();
    let _ = writeln!(
        out,
        "The swing check's samples sit at the trapezoid's plateau centres; its reference there is the expected waveform, which with a bank differs from the ideal level by ({}) of Vdd: a clock-spec item for #269 with the edge level.\n",
        lines.join("; ")
    );
    energy_table(out, r, &picks);
    for (ramp, p) in &picks {
        pairs_table(out, r, &banks, *ramp, p);
    }
}

/// Energy per operation at TT 25 °C per clock shape, and what each bank
/// adds over the trapezoid.
fn energy_table(out: &mut String, r: &Results, picks: &[(f64, Pick)]) {
    let _ = writeln!(
        out,
        "### Energy the bank adds at the picks\n\nEnergy per operation at TT 25 °C (aJ), and in parentheses what the bank adds over the trapezoid (the clock sources and the helper clamps together: the waveform loss of #269 at these points).\n"
    );
    let mut cols: Vec<String> = ["clock", "pick", "cell"].map(String::from).to_vec();
    cols.extend(shapes().iter().map(Shape::label));
    header(out, &cols);
    for (ramp, p) in picks {
        for &cell in &DATAPATH_CELLS {
            let trap = energy(r, &Shape::Trapezoid, cell, p, *ramp);
            let row: Vec<String> = shapes()
                .iter()
                .map(|s| match (energy(r, s, cell, p, *ramp), trap) {
                    (Some(e), Some(t)) if *s != Shape::Trapezoid => {
                        format!("{} ({:+.2})", aj(e), (e - t) * 1e18)
                    }
                    (Some(e), _) => aj(e),
                    (None, _) => "—".into(),
                })
                .collect();
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                mhz(*ramp),
                point(p),
                cell.name(),
                row.join(" | ")
            );
        }
    }
    out.push('\n');
}

/// Margin used per corner and temperature at one pick, per bank and cell
/// (window), and the droop step's worst cell (plain tolerance).
fn pairs_table(out: &mut String, r: &Results, banks: &[Shape], ramp: f64, p: &Pick) {
    let _ = writeln!(
        out,
        "### {} pick {} per corner and temperature\n\nMargin used over the window (%), per bank and cell; `−{} mV`: the worst cell one supply step lower (plain tolerance).\n",
        mhz(ramp),
        point(p),
        step_mv()
    );
    let mut cols = vec!["condition".to_string()];
    for s in banks {
        cols.extend(
            DATAPATH_CELLS
                .iter()
                .map(|c| format!("{} {}", s.label(), c.name())),
        );
        cols.push(format!("{} −{} mV", s.label(), step_mv()));
    }
    header(out, &cols);
    for c in Cond::all() {
        let mut row = Vec::new();
        for s in banks {
            for &cell in &DATAPATH_CELLS {
                row.push(entry(r, s, &[cell], &[c], p.flavor, p.vdd, ramp));
            }
            row.push(pick::below(p.vdd).map_or("—".into(), |v| {
                entry(r, s, &DATAPATH_CELLS, &[c], p.flavor, v, ramp)
            }));
        }
        let _ = writeln!(out, "| {} | {} |", c.label(), row.join(" | "));
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_runs_are_incomplete_not_failed() {
        let r = Results::default();
        let p = Pick {
            flavor: Flavor::Sram,
            vdd: 0.55,
            energy: 1e-18,
        };
        let bank = Shape::Harmonic(harmonic_banks()[0]);
        assert_eq!(verdict(&r, &bank, &p, 1e-7), "incomplete");
        assert!(!passes(&r, &bank, &p, 1e-7) && pick_with(&r, &bank, 1e-7).is_none());
        assert_eq!(
            entry(
                &r,
                &bank,
                &[Cell::And],
                &Cond::all(),
                Flavor::Sram,
                0.55,
                1e-7
            ),
            "not run"
        );
    }

    fn run(cell: Cell, c: Cond, t: Timing, window: f64) -> crate::vdd_flavor_results::Run {
        crate::vdd_flavor_results::Run {
            cell,
            flavor: Flavor::Sram,
            cond: c,
            timing: t,
            outcome: Some(crate::s2lal_bench::Outcome {
                ops: 2,
                phases: vec![crate::energy::Flow::default(); 8],
                data: Default::default(),
                supply: Default::default(),
                clamps: Default::default(),
                swing_error: 0.0,
                worst: String::new(),
                track: Some((window, String::new())),
                devices: None,
                loads: 0.0,
                transistors: 0,
                points: 0,
            }),
            window: Some(window),
            rule: None,
            error: None,
        }
    }

    #[test]
    fn a_bank_can_fail_at_its_droop_step_only() {
        let bank = Shape::Harmonic(harmonic_banks()[1]);
        let (ramp, vdd) = (1e-7, 0.55);
        let p = Pick {
            flavor: Flavor::Sram,
            vdd,
            energy: 1e-18,
        };
        let lo = pick::below(vdd).unwrap();
        let mut r = Results::default();
        for &cell in &DATAPATH_CELLS {
            for c in Cond::all() {
                r.runs
                    .push(run(cell, c, pick::clocks(vdd, ramp, &bank), 0.02));
                r.runs
                    .push(run(cell, c, pick::clocks(lo, ramp, &bank), 0.05));
            }
        }
        assert_eq!(verdict(&r, &bank, &p, ramp), "yes");
        // one droop-step run beyond the plain tolerance: the point fails
        let i = r
            .runs
            .iter()
            .position(|x| x.timing.vdd == lo && x.cell == Cell::Cswap)
            .unwrap();
        r.runs[i] = run(Cell::Cswap, r.runs[i].cond, r.runs[i].timing, 0.11);
        assert_eq!(verdict(&r, &bank, &p, ramp), "no");
        assert!(pick_with(&r, &bank, ramp).is_none());
        // the trapezoid knows nothing of these runs
        assert_eq!(verdict(&r, &Shape::Trapezoid, &p, ramp), "incomplete");
        assert!((edge_level(&Timing::new(0.5, 1e-7))).abs() < 1e-12);
    }
}
