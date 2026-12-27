use super::Scenario;
use super::style::begin_panel;
use crate::chart::{self, Mark};
use crate::markup::Px;
use crate::panel::{Axis, column_text, frame, short, text};
use recant_energy::spatial_thermal_yield::{YieldReport, space::FACTORS};

pub(super) fn excursions(runs: &[Scenario]) -> String {
    let bottom = 95.0 + runs.len() as f64 * 74.0;
    let mut doc = begin_panel(
        "excursions",
        bottom + 56.0,
        "Transient and steady junction peaks",
        "Steady values use constant unit load on the same topology. A missing equilibrium has no temperature.",
    );
    chart::legend(
        &mut doc,
        296.0,
        70.0,
        &[
            (0, "Transient peak", Mark::Dot),
            (6, "Steady peak", Mark::Dot),
        ],
    );
    let values = runs
        .iter()
        .flat_map(|r| [Some(r.peak()), r.steady_peak_c])
        .flatten();
    let x = Axis::new(values.chain([0.0]), 296.0, 892.0);
    let f = chart::Frame {
        left: 296.0,
        right: 132.0,
        ..frame(92.0, bottom)
    };
    chart::x_axis(&mut doc, &f, &x.nice_ticks(6), "Hottest junction (°C)");
    for (i, r) in runs.iter().enumerate() {
        let y = 118.0 + i as f64 * 74.0;
        column_text(&mut doc, 28.0, y, "ink", &r.name, 33);
        text(&mut doc, 28.0, y + 20.0, "", r.verdict());
        for (slot, series, top, value) in [
            (0, "peak_c", y - 12.0, Some(r.peak())),
            (6, "steady_peak_c", y + 8.0, r.steady_peak_c),
        ] {
            if let Some(v) = value {
                doc.leaf(
                    "rect",
                    &[
                        ("class", &format!("m{slot}")),
                        ("x", &Px(x.at(0.0).min(x.at(v)))),
                        ("width", &Px((x.at(v) - x.at(0.0)).abs())),
                        ("height", &14),
                        ("y", &Px(top)),
                        ("data-series", &series),
                        ("data-index", &i),
                        ("data-source", &v),
                        ("data-scenario", &r.name),
                    ],
                );
                text(
                    &mut doc,
                    x.at(v) + 8.0,
                    top + 12.0,
                    "ink",
                    &format!("{} °C", short(v)),
                );
            } else {
                text(&mut doc, 296.0, top + 12.0, "ink", "No equilibrium");
            }
        }
    }
    doc.finish()
}

pub(super) fn signoff(reports: &[YieldReport]) -> String {
    let mut doc = begin_panel(
        "signoff",
        345.0,
        "Steady-state signoff by reference fabric",
        &format!(
            "{} Sobol A draws per fabric  ·  Rates partition all draws  ·  The 95th percentile uses converged peaks only",
            reports[0].config.samples
        ),
    );
    let legend = [
        (5, "Pass", Mark::Dot),
        (7, "Runaway", Mark::Dot),
        (1, "Junction limit", Mark::Dot),
        (6, "Link or clock", Mark::Dot),
    ];
    chart::legend(&mut doc, 296.0, 70.0, &legend);
    text(&mut doc, 892.0, 74.0, "ink", "Peak p95");
    for (i, r) in reports.iter().enumerate() {
        let y = 102.0 + 61.0 * i as f64;
        column_text(&mut doc, 28.0, y + 14.0, "ink", &r.name, 34);
        let mut x = 296.0;
        let rates = r.rates;
        let values = [
            rates.yield_pct,
            rates.runaway_pct,
            rates.thermal_cap_pct,
            rates.link_margin_pct,
        ];
        for ((slot, name, _), pct) in legend.into_iter().zip(values) {
            let width = 5.68 * pct;
            doc.open(
                "g",
                &[
                    ("data-series", &name),
                    ("data-index", &i),
                    ("data-source", &pct),
                ],
            );
            doc.text_el("title", &[], &format!("{name} {pct}%"));
            doc.leaf(
                "rect",
                &[
                    ("x", &Px(x)),
                    ("y", &Px(y)),
                    ("height", &16),
                    ("width", &Px(width)),
                    ("class", &format!("m{slot}")),
                ],
            );
            doc.close();
            x += width;
        }
        text(
            &mut doc,
            296.0,
            y + 35.0,
            "",
            &format!(
                "Pass {:.2}%   ·   Runaway {:.2}%   ·   Junction {:.2}%   ·   Link or clock {:.2}%",
                values[0], values[1], values[2], values[3]
            ),
        );
        let p95 = r
            .distribution
            .map_or_else(|| "—".into(), |d| format!("{} °C", short(d.p95_c)));
        text(&mut doc, 892.0, y + 14.0, "ink", &p95);
    }
    doc.finish()
}

pub(super) fn sobol(reports: &[YieldReport]) -> String {
    let mut doc = begin_panel(
        "sobol",
        540.0,
        "Sobol sensitivity by response and fabric",
        "Each cell shows first / total effect, without clipping. The bar shows total effect on a shared scale.",
    );
    let names = [
        "Ambient",
        "Leakage",
        "Clock loss",
        "Optical loss",
        "Hybrid vias",
    ];
    let indices = |r: &YieldReport| {
        [
            ("Peak", r.peak_indices),
            ("Headroom", r.headroom_indices),
            ("Pass", r.pass_indices),
        ]
    };
    let max = reports
        .iter()
        .flat_map(indices)
        .flat_map(|(_, row)| row)
        .map(|cell| cell.s_ti)
        .fold(1.0, f64::max);
    for (i, name) in names.iter().enumerate() {
        text(&mut doc, 260.0 + 150.0 * i as f64, 74.0, "title", name);
    }
    for (i, r) in reports.iter().enumerate() {
        let y = 96.0 + 110.0 * i as f64;
        column_text(&mut doc, 28.0, y, "ink", &r.name, 34);
        for (j, (response, values)) in indices(r).into_iter().enumerate() {
            let top = y + 22.0 + j as f64 * 27.0;
            text(&mut doc, 48.0, top, "", response);
            for (k, v) in values.iter().enumerate() {
                let x = 260.0 + 150.0 * k as f64;
                doc.open(
                    "g",
                    &[
                        ("data-series", &response),
                        ("data-index", &i),
                        ("data-factor", &FACTORS[k]),
                        ("data-first", &v.s_i),
                        ("data-source", &v.s_ti),
                    ],
                );
                text(
                    &mut doc,
                    x,
                    top,
                    "ink",
                    &format!("{:.3} / {:.3}", v.s_i, v.s_ti),
                );
                doc.leaf(
                    "rect",
                    &[
                        ("x", &Px(x)),
                        ("y", &Px(top + 3.0)),
                        ("height", &4),
                        ("width", &Px(123.0 * (v.s_ti / max))),
                        ("class", &"m0"),
                    ],
                );
                doc.close();
            }
        }
    }
    doc.finish()
}
