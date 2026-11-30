//! View 5: the ASAP7 TID threshold-shift sweep against the #2 §4.4
//! conduction rule `V_dd ≥ 2·max|V_t|`, one figure per supply.
//!
//! The data are the committed #16 worst-case thresholds
//! (`recant_energy::scenario::ASAP7_FLAVORS`: `SLVT`, `LVT`, `RVT` at
//! `SS −40 °C` `[SIM]`; `SRAM` `[SIM/I]`) swept over
//! `recant_energy::scenario::TID_SHIFTS_V` by
//! `recant_energy::scenario::asap7_tid_sweeps`, which runs
//! `recant_sim::scenario::tid_conduction_sweep` per flavor, at the
//! supplies of the scenario report (`TID_REPORT_VDDS_V`). No SPICE run.
//!
//! Each flavor is a line of conduction margin `V_dd − 2·(max|V_t| +
//! Δ|V_t|)` against the shift `Δ|V_t|`; a filled marker meets the rule,
//! a hollow one breaks it, and a diamond on the zero line is the flavor's
//! largest shift (`max_tid_shift_v`, negative when the unirradiated
//! flavor already breaks the rule). Like the scenario report (#40), the
//! figure says **UNCALIBRATED** at every pick: the shift is swept, not
//! simulated, and no criterion of #23's gate covers it.

use recant_energy::UNCALIBRATED;
use recant_energy::scenario::{TID_REPORT_VDDS_V, asap7_tid_sweeps};
use recant_sim::scenario::{FlavorVt, TidPoint, max_tid_shift_v, tid_conduction_sweep};

use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, exact, px};
use crate::palette::SERIES_LIGHT;
use crate::scale::{Linear, nice_step};

/// One flavor's sweep: its thresholds, largest shift (V) and points.
pub type FlavorSweep = (FlavorVt, f64, Vec<TidPoint>);

/// The sweep of every flavor at one supply.
#[derive(Clone, Debug, PartialEq)]
pub struct TidSweep {
    /// The supply, V.
    pub vdd_v: f64,
    /// Each flavor, in `ASAP7_FLAVORS` order.
    pub flavors: Vec<FlavorSweep>,
}

/// The provenance tag of a flavor's thresholds, as the scenario report
/// prints it: `SRAM`'s half-value is `[SIM/I]`, the others `[SIM]`.
pub fn tag(f: &FlavorVt) -> &'static str {
    match f.name {
        "SRAM" => "[SIM/I]",
        _ => "[SIM]",
    }
}

impl TidSweep {
    /// The sweep at supply `vdd_v` (`asap7_tid_sweeps`).
    pub fn at(vdd_v: f64) -> Result<TidSweep, String> {
        Ok(TidSweep {
            vdd_v,
            flavors: asap7_tid_sweeps(vdd_v)?,
        })
    }

    /// The sweeps at the scenario report's supplies.
    pub fn committed() -> Result<Vec<TidSweep>, String> {
        TID_REPORT_VDDS_V.iter().map(|v| TidSweep::at(*v)).collect()
    }

    /// Refuse a sweep the view cannot draw or that is not the model's: a
    /// supply that is not finite and positive, no flavors, more flavors
    /// than series slots, a repeated flavor name, a flavor without points,
    /// a figure that is not finite, or points and largest shift that are
    /// not `tid_conduction_sweep` and `max_tid_shift_v` at the flavor and
    /// supply.
    pub fn check(&self) -> Result<(), String> {
        let vdd = self.vdd_v;
        if !(vdd.is_finite() && vdd > 0.0) {
            return Err(format!("supply {vdd} V is not finite and positive"));
        }
        if self.flavors.is_empty() || self.flavors.len() > SERIES_LIGHT.len() {
            return Err(format!("{} flavors at {vdd} V", self.flavors.len()));
        }
        for (k, (fl, max, pts)) in self.flavors.iter().enumerate() {
            let name = fl.name;
            if self.flavors[..k].iter().any(|(f, _, _)| f.name == name) {
                return Err(format!("flavor {name} repeated"));
            }
            let figs = pts
                .iter()
                .flat_map(|p| [p.delta_vt_v, p.two_vt_v, p.conduction_margin_v]);
            if pts.is_empty() || !max.is_finite() || figs.clone().any(|v| !v.is_finite()) {
                return Err(format!(
                    "{name} at {vdd} V: no points or a figure not finite"
                ));
            }
            let shifts: Vec<f64> = pts.iter().map(|p| p.delta_vt_v).collect();
            let want =
                tid_conduction_sweep(*fl, vdd, &shifts).map_err(|e| format!("{name}: {e}"))?;
            let top = max_tid_shift_v(*fl, vdd).map_err(|e| format!("{name}: {e}"))?;
            if want != *pts || top.to_bits() != max.to_bits() {
                return Err(format!(
                    "{name} at {vdd} V is not recant_sim's conduction sweep"
                ));
            }
        }
        Ok(())
    }
}

const F: Frame = Frame {
    w: 880.0,
    h: 480.0,
    left: 72.0,
    right: 24.0,
    top: 150.0,
    bottom: 56.0,
};

/// A linear scale over `lo..hi` widened to 1-2-5 steps.
fn nice(lo: f64, hi: f64, r0: f64, r1: f64) -> Linear {
    let (lo, hi) = match hi > lo {
        true => (lo, hi),
        false => (lo - 1.0, hi + 1.0),
    };
    let s = nice_step(hi - lo, 6);
    Linear {
        d0: (lo / s).floor() * s,
        d1: (hi / s).ceil() * s,
        r0,
        r1,
    }
}

fn banner(doc: &mut Doc) {
    doc.open(
        "g",
        &[("class", &"banner"), ("data-calibration", &UNCALIBRATED)],
    );
    doc.leaf(
        "rect",
        &[
            ("class", &"flag"),
            ("x", &"24"),
            ("y", &"66"),
            ("width", &px(F.w - 48.0)),
            ("height", &"30"),
            ("rx", &"4"),
        ],
    );
    let flag = format!("⚠ {UNCALIBRATED} (outside the gate)");
    doc.text_el(
        "text",
        &[("class", &"flag"), ("x", &"36"), ("y", &"87")],
        &flag,
    );
    doc.text_el(
        "text",
        &[("class", &"ink"), ("x", &"380"), ("y", &"86")],
        "as the #40 scenario report: no #23 gate criterion covers the TID shift",
    );
    doc.close();
    doc.nl();
}

/// The sweep at one supply as a standalone SVG; refused for a sweep
/// [`TidSweep::check`] refuses.
pub fn svg(s: &TidSweep) -> Result<String, String> {
    s.check()?;
    let vdd = s.vdd_v;
    let mut doc = Doc::new();
    let title = format!("ASAP7 TID V_t-shift sweep at V_dd = {vdd:.2} V ({UNCALIBRATED})");
    chart::begin(
        &mut doc,
        &F,
        "tid",
        &[
            ("data-vdd", &exact(vdd)),
            ("data-calibration", &UNCALIBRATED),
        ],
        &title,
        "Conduction margin of each ASAP7 flavor against its worst-polarity TID threshold shift: recant_energy::scenario::asap7_tid_sweeps on the committed #16 thresholds (recant_sim::scenario::tid_conduction_sweep); no SPICE run.",
    );
    chart::heading(
        &mut doc,
        &F,
        &title,
        "margin V_dd − 2·(max|V_t| + Δ|V_t|); filled meets V_dd ≥ 2·max|V_t|, hollow breaks it; ◆ largest shift (< 0: broken at 0 TID)",
    );
    doc.text_el(
        "text",
        &[("x", &px(F.x0())), ("y", &"56")],
        "#16 thresholds (SS −40 °C [SIM]; SRAM [SIM/I]; legend: base max|V_t|) via tid_conduction_sweep; no SPICE run",
    );
    banner(&mut doc);
    let mv = |v: f64| v * 1e3;
    let all = s
        .flavors
        .iter()
        .flat_map(|(_, m, p)| p.iter().map(|q| q.delta_vt_v).chain([*m]));
    let (xlo, xhi) = all.fold((0.0f64, 0.0f64), |(a, b), v| (a.min(mv(v)), b.max(mv(v))));
    let margins = s
        .flavors
        .iter()
        .flat_map(|(_, _, p)| p.iter().map(|q| q.conduction_margin_v));
    let (ylo, yhi) = margins.fold((0.0f64, 0.0f64), |(a, b), v| (a.min(mv(v)), b.max(mv(v))));
    let x = nice(xlo, xhi, F.x0(), F.x1());
    let y = nice(ylo, yhi, F.y0(), F.y1());
    chart::y_axis(&mut doc, &F, &y.ticks(6), "conduction margin (mV)");
    chart::x_axis(
        &mut doc,
        &F,
        &x.ticks(8),
        "worst-polarity TID shift Δ|V_t| (mV)",
    );
    let names: Vec<String> = s
        .flavors
        .iter()
        .map(|(f, _, _)| format!("{} {} {:.3} V", f.name, tag(f), f.vtn_v.max(f.vtp_abs_v)))
        .collect();
    let items: Vec<(usize, &str, Mark)> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (i, n.as_str(), Mark::Dot))
        .collect();
    chart::legend(&mut doc, F.x0(), F.y1() - 18.0, &items);
    let y0 = px(y.at(0.0));
    doc.leaf(
        "line",
        &[
            ("class", &"flag"),
            ("x1", &px(F.x0())),
            ("y1", &y0),
            ("x2", &px(F.x1())),
            ("y2", &y0),
            ("aria-hidden", &"true"),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("x", &px(F.x0() + 6.0)),
            ("y", &px(y.at(0.0) + 16.0)),
            ("text-anchor", &"start"),
        ],
        "V_dd = 2·max|V_t| (margin 0)",
    );
    doc.nl();
    for (i, (fl, max, pts)) in s.flavors.iter().enumerate() {
        doc.open("g", &[("data-series", &fl.name), ("data-tag", &tag(fl))]);
        let at: Vec<(f64, f64)> = pts
            .iter()
            .map(|p| (x.at(mv(p.delta_vt_v)), y.at(mv(p.conduction_margin_v))))
            .collect();
        chart::polyline(&mut doc, i, &at);
        for (j, (p, (cx, cy))) in pts.iter().zip(&at).enumerate() {
            let class = match p.meets_conduction_rule {
                true => format!("m{i}"),
                false => format!("o{i}"),
            };
            let tip = format!(
                "{} at +{:.0} mV: 2·max|V_t| = {:.3} V, margin {:+.1} mV",
                fl.name,
                mv(p.delta_vt_v),
                p.two_vt_v,
                mv(p.conduction_margin_v)
            );
            let shift = exact(p.delta_vt_v);
            let meets = p.meets_conduction_rule;
            chart::datum(
                &mut doc,
                "circle",
                &[
                    ("class", &class),
                    ("cx", &px(*cx)),
                    ("cy", &px(*cy)),
                    ("r", &"4"),
                    ("data-shift", &shift),
                    ("data-meets", &meets),
                ],
                fl.name,
                j,
                p.conduction_margin_v,
                &tip,
            );
        }
        let g = chart::diamond(x.at(mv(*max)), y.at(0.0));
        let m = format!("m{i}");
        let mut geom: Vec<(&str, &dyn std::fmt::Display)> = vec![("class", &m)];
        geom.extend(g.iter().map(|(k, v)| (*k, v as &dyn std::fmt::Display)));
        let tip = format!(
            "{}: largest shift {:+.1} mV at {vdd:.2} V",
            fl.name,
            mv(*max)
        );
        let series = format!("max_shift {}", fl.name);
        chart::datum(&mut doc, "rect", &geom, &series, 0, *max, &tip);
        doc.close();
        doc.nl();
    }
    Ok(doc.finish())
}
