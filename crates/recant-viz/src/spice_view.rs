//! View 8: committed SPICE verification records ([`crate::spice_records`]).
//!
//! - [`restart_svg`]: Criterion 4's break-even idle length (cycles, log
//!   scale) of the measured 2LAL domain stop and restart at each corner ×
//!   temperature of each pick, one line per pick and corner;
//! - [`gate3c_svg`]: Gate 3c Law (b) `c1536`'s η (high loop, slice and
//!   bank) on each recorded cadence against the bars of its table, and
//!   the worst band per 256-cycle window.
//!
//! Every marker and bar carries its record's value, as written there, in
//! `data-source`; each figure names its source file.

use std::fmt::Display;

use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, Px};
use crate::scale::{Linear, Log10, Tick, nice_step};
use crate::spice_records::{Gate3c, README_PATH, RESTART_PATH, RestartPick};

const RF: Frame = Frame {
    w: 880.0,
    h: 440.0,
    left: 72.0,
    right: 24.0,
    top: 104.0,
    bottom: 72.0,
};

/// A marker in slot `slot` at `(cx, cy)` carrying `v`.
fn dot(doc: &mut Doc, slot: usize, at: (f64, f64), series: &str, i: usize, v: f64, tip: &str) {
    let class = format!("m{slot}");
    let geom: [(&str, &dyn Display); 4] = [
        ("class", &class),
        ("cx", &Px(at.0)),
        ("cy", &Px(at.1)),
        ("r", &"4"),
    ];
    chart::datum(doc, "circle", &geom, series, i, v, tip);
}

/// Refuse picks the figure cannot draw: none, more than the series
/// slots, empty or mismatched condition counts, or a break-even that is
/// not finite and positive.
fn check_restart(picks: &[RestartPick]) -> Result<(), String> {
    if picks.is_empty() || picks.len() > 8 {
        return Err(format!("{} restart picks", picks.len()));
    }
    let expected = picks[0].conditions.len();
    if expected == 0 || picks.iter().any(|p| p.conditions.len() != expected) {
        return Err("restart picks must share a non-empty condition count".into());
    }
    let mut all = picks.iter().flat_map(|p| p.conditions.iter().map(|c| c.2));
    match all.all(|v| v.is_finite() && v > 0.0) {
        true => Ok(()),
        false => Err("a break-even that is not finite and positive".into()),
    }
}

/// Criterion 4's restart records as a standalone SVG.
pub fn restart_svg(picks: &[RestartPick]) -> Result<String, String> {
    check_restart(picks)?;
    let conds = &picks[0].conditions;
    let mut doc = Doc::new();
    let title = "Criterion 4: 2LAL domain stop and restart break-even per corner";
    chart::begin(
        &mut doc,
        &RF,
        "restart",
        &[("data-path", &RESTART_PATH)],
        title,
        "Break-even idle length (restart_j + switches_j) / (clocked_j − stopped_j) of the measured ngspice stop and restart runs of #301 at each corner and temperature of each pick, as recorded.",
    );
    chart::heading(
        &mut doc,
        &RF,
        title,
        &format!(
            "{RESTART_PATH} (ngspice runs of #301; switches_j an estimate [I]): breakeven_cycles as recorded"
        ),
    );
    let all = picks.iter().flat_map(|p| p.conditions.iter().map(|c| c.2));
    let (lo, hi) = all.fold((f64::MAX, 0.0f64), |(a, b), v| (a.min(v), b.max(v)));
    let y = Log10::around(lo, hi, RF.y0(), RF.y1());
    chart::y_axis(&mut doc, &RF, &y.ticks(), "break-even idle (cycles)");
    let n = conds.len() as f64;
    let xat = |k: usize| RF.x0() + (k as f64 + 0.5) / n * (RF.x1() - RF.x0());
    let xt: Vec<Tick> = conds
        .iter()
        .enumerate()
        .map(|(k, (_, t, _))| (xat(k), format!("{t} °C")))
        .collect();
    chart::x_axis(&mut doc, &RF, &xt, "");
    let mut k = 0;
    while k < conds.len() {
        let corner = &conds[k].0;
        let run = conds[k..].iter().take_while(|c| &c.0 == corner).count();
        let mid = (xat(k) + xat(k + run - 1)) / 2.0;
        doc.text_el(
            "text",
            &[
                ("class", &"ink"),
                ("x", &Px(mid)),
                ("y", &Px(RF.y0() + 40.0)),
                ("text-anchor", &"middle"),
            ],
            &format!("corner {corner}"),
        );
        k += run;
    }
    let names: Vec<String> = picks.iter().map(RestartPick::label).collect();
    let items: Vec<(usize, &str, Mark)> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (i, n.as_str(), Mark::Dot))
        .collect();
    chart::legend(&mut doc, RF.x0(), 66.0, &items);
    for (i, p) in picks.iter().enumerate() {
        let series = names[i].as_str();
        doc.open("g", &[("data-series", &series)]);
        let at: Vec<(f64, f64)> = p
            .conditions
            .iter()
            .enumerate()
            .map(|(k, c)| (xat(k), y.at(c.2)))
            .collect();
        let mut k = 0;
        while k < conds.len() {
            let run = conds[k..].iter().take_while(|c| c.0 == conds[k].0).count();
            chart::polyline(&mut doc, i, &at[k..k + run]);
            k += run;
        }
        for (k, (c, t, v)) in p.conditions.iter().enumerate() {
            let tip = format!("{series}, {c} {t} °C: break-even {v} cycles");
            dot(&mut doc, i, (xat(k), y.at(*v)), series, k, *v, &tip);
        }
        doc.close();
        doc.nl();
    }
    Ok(doc.finish())
}

const GF: Frame = Frame {
    w: 880.0,
    h: 440.0,
    left: 72.0,
    right: 360.0,
    top: 120.0,
    bottom: 72.0,
};

const BF: Frame = Frame {
    left: 600.0,
    right: 24.0,
    ..GF
};

/// A linear scale over `lo..hi` widened to 1-2-5 steps.
fn nice(lo: f64, hi: f64, r0: f64, r1: f64) -> Linear {
    let s = nice_step(hi - lo, 5);
    Linear {
        d0: (lo / s).floor() * s,
        d1: (hi / s).ceil() * s,
        r0,
        r1,
    }
}

/// Refuse a record the figure cannot draw: empty rows or bands, a figure
/// not finite, or more bars than dash slots.
fn check_gate3c(g: &Gate3c) -> Result<(), String> {
    if g.rows.is_empty() || g.band.is_empty() {
        return Err("Gate 3c: empty η rows or bands".into());
    }
    let rows = g.rows.iter().chain(&g.bars);
    let mut figs = rows.flat_map(|r| [r.1, r.2]).chain(g.band.iter().copied());
    match figs.all(f64::is_finite) && g.bars.len() <= 2 {
        true => Ok(()),
        false => Err("Gate 3c: a figure not finite, or more than 2 bars".into()),
    }
}

/// The η panel: each row's slice and bank η, and the bars as lines.
fn eta_panel(doc: &mut Doc, g: &Gate3c) {
    let figs = g.rows.iter().chain(&g.bars).flat_map(|r| [r.1, r.2]);
    let (lo, hi) = figs.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let y = nice(lo, hi, GF.y0(), GF.y1());
    chart::y_axis(doc, &GF, &y.ticks(5), "η (high loop)");
    let n = g.rows.len() as f64;
    let xat = |k: usize| GF.x0() + (k as f64 + 0.5) / n * (GF.x1() - GF.x0());
    let short = |s: &str| s.split(" (").next().unwrap_or(s).to_string();
    let xt: Vec<Tick> = (0..g.rows.len())
        .map(|k| (xat(k), short(&g.rows[k].0)))
        .collect();
    chart::x_axis(doc, &GF, &xt, "recorded cadence");
    for (b, (name, s, k)) in g.bars.iter().enumerate() {
        for (slot, part, v) in [(0, "slice", *s), (1, "bank", *k)] {
            let series = format!("bar {name} {part}");
            let class = match b {
                0 => format!("l{slot} dash"),
                _ => format!("l{slot}"),
            };
            let yy = Px(y.at(v));
            let geom: [(&str, &dyn Display); 6] = [
                ("class", &class),
                ("x1", &Px(GF.x0())),
                ("y1", &yy),
                ("x2", &Px(GF.x1())),
                ("y2", &yy),
                ("stroke-opacity", &"0.55"),
            ];
            let tip = format!("{name} ({part}): {v}");
            chart::datum(doc, "line", &geom, &series, 0, v, &tip);
        }
    }
    for (slot, part) in [(0, "slice"), (1, "bank")] {
        let series = format!("eta {part}");
        doc.open("g", &[("data-series", &series)]);
        for (k, (label, s, b)) in g.rows.iter().enumerate() {
            let v = if slot == 0 { *s } else { *b };
            let over: Vec<String> = g
                .bars
                .iter()
                .map(|bar| {
                    let floor = if slot == 0 { bar.1 } else { bar.2 };
                    format!("{} {}", bar.0, if v >= floor { "met" } else { "missed" })
                })
                .collect();
            let tip = format!("{label}, {part}: η {v} ({})", over.join(", "));
            dot(doc, slot, (xat(k), y.at(v)), &series, k, v, &tip);
        }
        doc.close();
    }
    doc.nl();
}

/// The band panel: the worst band of each 256-cycle window, %.
fn band_panel(doc: &mut Doc, g: &Gate3c) {
    let top = g.band.iter().copied().fold(0.0, f64::max);
    let y = Linear::zero_to(top, BF.y0(), BF.y1());
    for (yy, label) in y.ticks(4) {
        let (yg, yl) = (Px(yy), Px(yy + 4.0));
        doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("x1", &Px(BF.x0())),
                ("y1", &yg),
                ("x2", &Px(BF.x1())),
                ("y2", &yg),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("x", &Px(BF.x0() - 8.0)),
                ("y", &yl),
                ("text-anchor", &"end"),
            ],
            &label,
        );
    }
    let n = g.band.len() as f64;
    let w = (BF.x1() - BF.x0()) / n;
    let xt: Vec<Tick> = (0..g.band.len())
        .map(|k| (BF.x0() + (k as f64 + 0.5) * w, (k + 1).to_string()))
        .collect();
    chart::x_axis(doc, &BF, &xt, "256-cycle window");
    doc.text_el(
        "text",
        &[("x", &Px(BF.x0())), ("y", &Px(BF.y1() - 12.0))],
        "worst band per window (%)",
    );
    doc.open("g", &[("data-series", &"worst_band")]);
    for (k, v) in g.band.iter().enumerate() {
        let (x0, y1) = (BF.x0() + k as f64 * w + w * 0.2, y.at(*v));
        let geom: [(&str, &dyn Display); 5] = [
            ("class", &"m6"),
            ("x", &Px(x0)),
            ("y", &Px(y1)),
            ("width", &Px(w * 0.6)),
            ("height", &Px(BF.y0() - y1)),
        ];
        let tip = format!("window {}: worst band {v} %", k + 1);
        chart::datum(doc, "rect", &geom, "worst_band", k, *v, &tip);
    }
    doc.close();
    doc.nl();
}

/// Gate 3c Law (b) `c1536`'s record as a standalone SVG.
pub fn gate3c_svg(g: &Gate3c) -> Result<String, String> {
    check_gate3c(g)?;
    let mut doc = Doc::new();
    let title = format!("Gate 3c Law (b) c1536: {}", g.verdict);
    chart::begin(
        &mut doc,
        &GF,
        "gate3c",
        &[("data-path", &README_PATH), ("data-verdict", &g.verdict)],
        &title,
        "The recorded outcome of the 1,536-cycle closed-loop Gate 3c Law (b) ngspice run (#774): η (high loop, slice and bank) on each cadence against its table's bars, and the worst band per 256-cycle window.",
    );
    chart::heading(
        &mut doc,
        &GF,
        &title,
        &format!(
            "{README_PATH}, Gate 3c Outcome: η table (bars from its header) and worst band per window"
        ),
    );
    let items = [(0, "η slice", Mark::Dot), (1, "η bank", Mark::Dot)];
    chart::legend(&mut doc, GF.x0(), 70.0, &items);
    let style = ["dashed", "solid"];
    let bars: Vec<String> = g
        .bars
        .iter()
        .zip(style)
        .map(|(b, s)| format!("{s}: {} ({} / {})", b.0, b.1, b.2))
        .collect();
    doc.text_el(
        "text",
        &[("x", &Px(GF.x0() + 200.0)), ("y", &"74")],
        &format!(
            "bars, slice / bank, in each η's colour: {}",
            bars.join("; ")
        ),
    );
    eta_panel(&mut doc, g);
    band_panel(&mut doc, g);
    Ok(doc.finish())
}

#[cfg(test)]
mod tests {
    use crate::spice_records::{Gate3c, RestartPick};

    use super::{gate3c_svg, restart_svg};

    fn pick(conds: &[(&str, &str, f64)]) -> RestartPick {
        RestartPick {
            hz: "1000000".to_string(),
            flavor: "SRAM".to_string(),
            vdd: "0.60".to_string(),
            conditions: conds
                .iter()
                .map(|&(c, t, v)| (c.to_string(), t.to_string(), v))
                .collect(),
        }
    }

    #[test]
    fn restart_svg_refuses_empty_and_mismatched_conditions() {
        assert!(restart_svg(&[pick(&[])]).is_err());
        let p1 = pick(&[("tt", "25", 10.0), ("tt", "85", 12.0)]);
        let p2 = pick(&[("tt", "25", 11.0)]);
        assert!(restart_svg(&[p1, p2]).is_err());
    }

    #[test]
    fn gate3c_svg_refuses_empty_rows_and_empty_band() {
        let no_rows = Gate3c {
            verdict: "PASS".to_string(),
            bars: vec![("bar".to_string(), 0.9, 0.9)],
            rows: Vec::new(),
            band: vec![1.0],
        };
        assert!(gate3c_svg(&no_rows).is_err());

        let no_band = Gate3c {
            verdict: "PASS".to_string(),
            bars: vec![("bar".to_string(), 0.9, 0.9)],
            rows: vec![("r0".to_string(), 0.95, 0.95)],
            band: Vec::new(),
        };
        assert!(gate3c_svg(&no_band).is_err());
    }
}
