//! Markdown report of the slice-2 sweep (issue #269, [`crate::lal2_sweep`]),
//! in the style of the slice-1 report ([`crate::s2lal_report`]).

use std::fmt::Write;

use crate::clocks::{Shape, Timing};
use crate::harmonic::{self, Bank};
use crate::lal2::{self, Family};
use crate::lal2_sweep::{self as sw, Results, Run};
use crate::s2lal::Cell;

pub(crate) fn ns(x: f64) -> String {
    format!("{}", (x * 1e12).round() / 1e3)
}

pub(crate) fn aj(x: f64) -> String {
    format!("{:.2}", x * 1e18)
}

/// `*` outside the swing tolerance at the sample times; `†` within it but
/// outside the tracking tolerance (with the Lanczos bank: its edges are
/// slower than a tick, so its clock is not yet at rest where the expected
/// waveform ends, at the start of the input's fall).
fn mark(r: &Run) -> &'static str {
    if !r.outcome.functional() {
        "*"
    } else if !r.outcome.tracks() {
        "†"
    } else {
        ""
    }
}

pub(crate) fn header(out: &mut String, cols: &[String]) {
    let _ = writeln!(out, "| {} |", cols.join(" | "));
    let _ = writeln!(out, "|{}", "---|".repeat(cols.len()));
}

/// Whether every 2LAL functional run passed.
pub fn functional_pass(r: &Results) -> bool {
    !r.functional.is_empty()
        && r.functional
            .iter()
            .all(|x| x.outcome.functional() && x.outcome.tracks())
}

fn shape_section(out: &mut String) {
    let t = Timing::new(1.0, 1e-9);
    let rc = t.ramp / t.cycle();
    let _ = writeln!(
        out,
        "## Harmonic clock shapes\n\nEach phase is the 8-phase trapezoid (ramp = 0.8 tick, ramp/cycle = {rc:.2}) synthesized from its odd harmonics up to Nω, one resonator per harmonic; the fundamental is the cycle (8 ticks). **Plain**: the truncated Fourier series, `x = ½ + Σ a_k cos(kθ)`, `a_k = (2/kπ)(−1)^((k−1)/2) sinc(kπ r/c)`. **Lanczos**: the same resonators with each amplitude scaled by `σ_k = sinc(πk/(N+2))`. Levels are not scaled. Mid-plateau ripple: rms deviation from the rail over the middle two ticks of a plateau; plateau mean: mean deviation over the whole flat top (negative = sags below the rail); rms error: against the trapezoid over a cycle. All in % of the swing.\n"
    );
    header(
        out,
        &[
            "bank",
            "resonators",
            "overshoot",
            "mid-plateau ripple",
            "plateau mean",
            "rms error",
        ]
        .map(String::from),
    );
    for b in sw::banks() {
        let (hi, _) = harmonic::extremes(&b, rc);
        let m = 4096;
        let rms = (0..m)
            .map(|j| {
                let th = 2.0 * std::f64::consts::PI * j as f64 / m as f64;
                let tau = th / (2.0 * std::f64::consts::PI) * t.cycle() + t.peak(0);
                (b.value(rc, th) - t.hat_at(0, tau)).powi(2)
            })
            .sum::<f64>()
            / m as f64;
        let _ = writeln!(
            out,
            "| {} | {} | {:.2}% | {:.2}% | {:+.2}% | {:.2}% |",
            Shape::Harmonic(b).label(),
            b.harmonics().count(),
            100.0 * (hi - 1.0),
            100.0 * harmonic::plateau_ripple(&b, rc),
            100.0 * harmonic::plateau_mean(&b, rc),
            100.0 * rms.sqrt()
        );
    }
    let _ = writeln!(out);
}

fn functional_section(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## 2LAL functional check at 1 ns ramps (buffer load)\n\n2-wire 2LAL (Q2LAL form, see `lal2.rs`): every input combination, one per cycle, twice (no null cycles: a 2LAL signal always carries a value). Each entry: worst deviation at the sample times / worst deviation from the expected waveform sampled 8 times per tick over the whole run, % of Vdd; tolerances 3% and 10%; then the transistor count and the energy per operation.\n"
    );
    let mut cols = vec!["cell".to_string(), "transistors".into()];
    cols.extend(
        sw::FUNCTIONAL
            .iter()
            .map(|(f, v)| format!("{} {v} V", f.lib())),
    );
    header(out, &cols);
    for cell in Cell::ALL {
        let runs: Vec<&Run> = r.functional.iter().filter(|x| x.cell == cell).collect();
        let n = runs.first().map_or(0, |x| x.outcome.transistors);
        let cells: Vec<String> = runs
            .iter()
            .map(|x| {
                let o = &x.outcome;
                format!(
                    "{:.2} / {:.2} ({} aJ)",
                    100.0 * o.swing_error,
                    100.0 * o.track.as_ref().map_or(f64::NAN, |t| t.0),
                    aj(o.per_op())
                )
            })
            .collect();
        let _ = writeln!(out, "| {} | {n} | {} |", cell.name(), cells.join(" | "));
    }
    let pass = if functional_pass(r) { "pass" } else { "FAIL" };
    let _ = writeln!(out, "\n2LAL functional at 1 ns: **{pass}**.\n");
}

fn energy_section(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Energy per operation (aJ) vs ramp time ({} {}, {} V, buffer load)\n\nOne operation = one cycle, averaged over every input combination; net of every source (8 clocks, 2LAL helper clamps, input drivers, supply). Harmonic runs: PWL at 40 points per tick, 400 steps per tick (checked against the closed form of an RC driven by the bank within 5e-4 of the circulated energy). * = outside the swing tolerance; † = within it, but outside the tracking tolerance (the Lanczos bank's slower edges: its clock is still up to 11% of Vdd from rest at the start of the input's fall).\n",
        sw::FLAVOR.lib(),
        sw::CELL.name(),
        sw::VDD
    );
    let shapes = sw::shapes();
    for fam in Family::ALL {
        let mut cols = vec![format!("{} ramp (ns)", fam.name()), "f (MHz)".into()];
        cols.extend(shapes.iter().map(Shape::label));
        header(out, &cols);
        for ramp in sw::RAMPS {
            let t = Timing::new(sw::VDD, ramp);
            let mut row = vec![ns(ramp), format!("{:.1}", 1e-6 / t.cycle())];
            for s in &shapes {
                row.push(r.energy_at(fam, s, ramp).map_or("–".into(), |x| {
                    format!("{}{}", aj(x.outcome.per_op()), mark(x))
                }));
            }
            let _ = writeln!(out, "| {} |", row.join(" | "));
        }
        let _ = writeln!(out);
    }
}

fn leakage_section(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Leakage ({} {}, {} V)\n\nP_leak measured at DC over the quasi-static states of every tick (as slice 1); per operation P_leak × cycle, and its share of the trapezoid energy. In the 1–10 MHz regime leakage dominates both families.\n",
        sw::FLAVOR.lib(),
        sw::CELL.name(),
        sw::VDD
    );
    let mut cols = vec!["family".to_string(), "P_leak (pW)".into()];
    cols.extend(
        sw::RAMPS
            .iter()
            .map(|x| format!("{} ns: leak aJ (share)", ns(*x))),
    );
    header(out, &cols);
    for fam in Family::ALL {
        let Some(l) = r.leak_of(fam) else { continue };
        let mut row = vec![fam.name().to_string(), format!("{:.1}", l.power * 1e12)];
        for ramp in sw::RAMPS {
            let e = l.per_cycle(Timing::new(sw::VDD, ramp).cycle());
            let share = r
                .energy_at(fam, &Shape::Trapezoid, ramp)
                .map_or(f64::NAN, |x| e / x.outcome.per_op());
            row.push(format!("{} ({:.2})", aj(e), share));
        }
        let _ = writeln!(out, "| {} |", row.join(" | "));
    }
    let _ = writeln!(out);
}

fn loss_section(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Waveform loss [SIM] (#142 placeholder row)\n\nΔE = E(bank) − E(trapezoid) per operation at the same timing; D = energy the power clock (8 phases, plus the 2LAL helper clamps `{}`…) delivers per cycle with the trapezoid; each entry ΔE/D, signed (negative: the bank costs less than the trapezoid). D includes the cells' leakage fed by the clocks (it grows with the cycle) and is for a 3-gate buffer load with no wire capacitance. The data drivers and the 2LAL helper clamps are ideal sources (their own generators are not modelled). Harness uncertainty ±0.05% of D. The parts of the loss are in the next section; a single fraction does not describe it.\n",
        lal2::clamp(1)
    );
    let banks = sw::banks();
    let mut cols = vec!["family".to_string(), "ramp (ns)".into(), "D (aJ)".into()];
    cols.extend(banks.iter().map(|b| Shape::Harmonic(*b).label()));
    header(out, &cols);
    for fam in Family::ALL {
        for ramp in sw::RAMPS {
            let Some(base) = r.energy_at(fam, &Shape::Trapezoid, ramp) else {
                continue;
            };
            let d = base.outcome.power_clock().delivered / base.outcome.ops as f64;
            let mut row = vec![fam.name().to_string(), ns(ramp), aj(d)];
            for b in &banks {
                row.push(
                    r.energy_at(fam, &Shape::Harmonic(*b), ramp)
                        .and_then(|x| {
                            r.loss(x)
                                .map(|(_, f)| format!("{:+.3}%{}", 100.0 * f, mark(x)))
                        })
                        .unwrap_or("–".into()),
                );
            }
            let _ = writeln!(out, "| {} |", row.join(" | "));
        }
    }
    let (n, k, ramp) = sw::SENS;
    let _ = writeln!(
        out,
        "\n### Sensitivity to one resonator's error (N = {n}, harmonic {k}, ramp {} ns)\n\nΔE/D against the trapezoid; the error-free bank first.\n",
        ns(ramp)
    );
    header(
        out,
        &["error".to_string(), "S2LAL ΔE/D".into(), "2LAL ΔE/D".into()],
    );
    let ideal = Shape::Harmonic(Bank::ideal(n));
    let cell = |fam: Family, s: &Shape| {
        r.energy_at(fam, s, ramp)
            .or_else(|| {
                r.errors
                    .iter()
                    .find(|x| x.family == fam && x.timing.shape == *s)
            })
            .and_then(|x| {
                r.loss(x)
                    .map(|(_, f)| format!("{:.3}%{}", 100.0 * f, mark(x)))
            })
            .unwrap_or("–".into())
    };
    let mut rows = vec![("none".to_string(), ideal)];
    rows.extend(sw::PHASE_ERRORS.map(|e| {
        (
            format!("phase {e}°"),
            Shape::Harmonic(Bank::ideal(n).with_phase(k, e)),
        )
    }));
    rows.extend(sw::AMP_ERRORS.map(|e| {
        (
            format!("amplitude +{e}%"),
            Shape::Harmonic(Bank::ideal(n).with_amplitude(k, e)),
        )
    }));
    for (label, s) in rows {
        let _ = writeln!(
            out,
            "| {label} | {} | {} |",
            cell(Family::S2lal, &s),
            cell(Family::Lal2, &s)
        );
    }
    let _ = writeln!(out);
}

/// The report.
pub fn render(r: &Results) -> String {
    let mut out = String::from(
        "# S2LAL/2LAL slice 2: 2LAL cells, harmonic-synthesized clocks, measured crowbar loss (issue #269)\n\nReal ngspice runs on the calibrated ASAP7 cards (#14 shifts), TT, 25 °C, 1-fin devices, the slice-1 bench and harness with a family parameter.\n\n",
    );
    shape_section(&mut out);
    functional_section(&mut out, r);
    energy_section(&mut out, r);
    leakage_section(&mut out, r);
    loss_section(&mut out, r);
    crate::lal2_report_split::render(&mut out, r);
    out
}
