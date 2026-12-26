//! Paired Monte Carlo yield curves and the engine's priced DP placements.
//! Insertion loss is a separate link-budget result. The yield thresholds
//! apply to the lossless mesh fidelity, never to the power budget.

use std::fmt::Write;

use recant_engine::hybrid_partition::{Domain, HybridPartitionReport, MAX_STAGES, Partition};
use recant_sim::optical_yield::{FidelitySummary, YieldPoint};

use crate::VizError;
use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, Px};
use crate::panel::{Axis, begin_panel, clean, frame, invalid, limit, short, text};

fn corner(p: &YieldPoint, loss_axis: bool) -> (f64, f64) {
    if loss_axis {
        (p.config.sigma_phase_rad, p.loss_db)
    } else {
        (p.loss_db, p.config.sigma_phase_rad)
    }
}

fn half_frame(top: f64, bottom: f64) -> Frame {
    Frame {
        w: 510.0,
        left: 96.0,
        right: 44.0,
        ..frame(top, bottom)
    }
}

fn curves(doc: &mut Doc, points: &[YieldPoint], loss_axis: bool) {
    let f = half_frame(103.0, 267.0);
    let x = Axis::new(
        points.iter().map(|p| corner(p, loss_axis).1),
        f.x0(),
        f.x1(),
    );
    let y = Axis::new([0.0, 1.0], f.y0(), f.y1());
    let (axis, title, offset) = if loss_axis {
        ("loss", "Insertion loss (dB)", 510)
    } else {
        ("phase", "Phase error σ (rad)", 0)
    };
    doc.open(
        "g",
        &[
            ("data-axis", &axis),
            ("transform", &format!("translate({offset} 0)")),
        ],
    );
    chart::x_axis(doc, &f, &x.ticks(4, 1.0), title);
    chart::y_axis(doc, &f, &y.ticks(4, 100.0), "Passing dies (%)");
    let mut order: Vec<_> = (0..points.len()).collect();
    let key = |i: usize| {
        let p = &points[i];
        let (fixed, value) = corner(p, loss_axis);
        (p.config.tech.key(), fixed.to_bits(), value.to_bits())
    };
    order.sort_by_key(|&i| key(i));
    for group in order.chunk_by(|&a, &b| {
        let (tech, fixed, _) = key(a);
        let (other, value, _) = key(b);
        tech == other && fixed == value
    }) {
        for (policy, slot) in [("untrimmed", 0), ("trimmed", 5)] {
            let mut line = Vec::new();
            let mut band = String::new();
            let mut upper = Vec::new();
            for &i in group {
                let p = &points[i];
                let metrics = if policy == "trimmed" {
                    p.trimmed
                } else {
                    p.untrimmed
                };
                let FidelitySummary {
                    yield_99,
                    yield_95,
                    yield_90,
                    ..
                } = metrics.fidelity;
                let cx = x.at(corner(p, loss_axis).1);
                let cy = y.at(yield_95);
                line.push((cx, cy));
                let _ = write!(band, "{},{} ", Px(cx), Px(y.at(yield_99)));
                upper.push((cx, y.at(yield_90)));
                chart::datum(
                    doc,
                    "circle",
                    &[
                        ("cx", &Px(cx)),
                        ("cy", &Px(cy)),
                        ("r", &if slot == 0 { 5 } else { 3 }),
                        ("class", &format!("m{slot}")),
                        ("data-loss-db", &p.loss_db),
                        ("data-sigma-phase-rad", &p.config.sigma_phase_rad),
                        ("data-yield-99", &yield_99),
                        ("data-yield-90", &yield_90),
                        ("data-samples", &p.config.samples),
                        ("data-energy-per-op-j", &metrics.energy_per_op_j),
                    ],
                    &format!("{axis}-{policy}"),
                    i,
                    yield_95,
                    &format!(
                        "{} · {policy} · σ {} rad · {} dB · {}% of {} dies at F ≥ 0.95",
                        p.config.tech.label(),
                        short(p.config.sigma_phase_rad),
                        short(p.loss_db),
                        short(100.0 * yield_95),
                        p.config.samples
                    ),
                );
            }
            for (cx, cy) in upper.into_iter().rev() {
                let _ = write!(band, "{},{} ", Px(cx), Px(cy));
            }
            doc.leaf(
                "polygon",
                &[
                    ("data-band", &policy),
                    ("points", &band),
                    ("fill", &format!("var(--s{slot})")),
                    ("fill-opacity", &"0.13"),
                    ("pointer-events", &"none"),
                ],
            );
            if line.len() > 1 {
                chart::polyline(doc, slot, &line);
            }
        }
    }
    doc.close();
}

fn stages(doc: &mut Doc, report: &HybridPartitionReport) -> Result<(), VizError> {
    use Domain::*;
    let spec = &report.spec;
    let best = &report.optimal_hybrid;
    let n = spec.stages.len();
    limit(n, MAX_STAGES)?;
    if n == 0 || n != best.assignment.len() || n != report.prices.len() {
        return Err(invalid("hybrid stages", "inconsistent pipeline lengths"));
    }
    let step = 940.0 / n as f64;
    text(
        doc,
        28.0,
        342.0,
        "title",
        &format!(
            "Stage assignment   /   {:?}   ·   {} EOE conversions   ·   {} optical chip crossings",
            spec.objective, best.eoe_crossings, best.chip_crossings
        ),
    );
    chart::legend(
        doc,
        28.0,
        371.0,
        &[
            (0, "2LAL", Mark::Dot),
            (5, "Photonic Si", Mark::Dot),
            (6, "Photonic LiNbO₃", Mark::Dot),
            (7, "EOE boundary", Mark::Diamond),
        ],
    );
    let x = |i| 42.0 + step * i as f64;
    for (i, (&domain, stage)) in best.assignment.iter().zip(&spec.stages).enumerate() {
        let slot = match domain {
            Adiabatic2Lal => 0,
            PhotonicSi => 5,
            PhotonicLn => 6,
        };
        let name = clean(&stage.name);
        let cost = report.prices[i]
            .cost(domain)
            .filter(|c| c.energy_j.is_finite() && c.latency_s.is_finite())
            .ok_or_else(|| invalid("stage", "missing or non-finite stage price"))?;
        doc.open(
            "rect",
            &[
                ("x", &Px(x(i))),
                ("y", &397),
                ("width", &Px(step)),
                ("height", &26),
                ("class", &format!("m{slot}")),
                ("data-series", &"stage"),
                ("data-index", &i),
                ("data-domain", &format!("{domain:?}")),
                ("data-source", &cost.energy_j),
                ("data-latency-s", &cost.latency_s),
                ("data-name", &name),
            ],
        );
        doc.text_el(
            "title",
            &[],
            &format!("{} · {name} · {:?} · {domain:?}", i + 1, stage.kind),
        );
        doc.close();
        if step >= 37.0 {
            let max = ((step - 28.0) / 12.0) as usize;
            text(
                doc,
                x(i) + 4.0,
                446.0,
                "ink",
                &format!("{}  {}", i + 1, name.chars().take(max).collect::<String>()),
            );
        }
    }
    let mut prev = spec.host_entry.then_some(Adiabatic2Lal);
    let exit = spec.host_exit.then_some(Adiabatic2Lal);
    let mut conversions = 0;
    for (i, next) in best.assignment.iter().copied().chain(exit).enumerate() {
        if let Some(from) = prev
            && (from == Adiabatic2Lal) != (next == Adiabatic2Lal)
        {
            conversions += 1;
            let direction = if from == Adiabatic2Lal {
                "E→O"
            } else {
                "O→E"
            };
            doc.open("g", &[("data-eoe", &direction), ("data-boundary", &i)]);
            doc.text_el("title", &[], &format!("EOE · {direction}"));
            doc.leaf(
                "line",
                &[
                    ("class", &"l7"),
                    ("x1", &Px(x(i))),
                    ("x2", &Px(x(i))),
                    ("y1", &390),
                    ("y2", &429),
                ],
            );
            doc.leaf(
                "rect",
                &[
                    ("class", &"m7"),
                    ("x", &-4),
                    ("y", &-4),
                    ("width", &8),
                    ("height", &8),
                    (
                        "transform",
                        &format!("translate({} 390) rotate(45)", Px(x(i))),
                    ),
                ],
            );
            doc.close();
        }
        prev = Some(next);
    }
    if conversions != best.eoe_crossings {
        return Err(invalid(
            "EOE crossings",
            "assignment and conversion count differ",
        ));
    }
    Ok(())
}

fn dominates(a: &Partition, b: &Partition) -> bool {
    a.meets_constraints
        && a.total_energy_j <= b.total_energy_j
        && a.total_latency_s <= b.total_latency_s
        && (a.total_energy_j < b.total_energy_j || a.total_latency_s < b.total_latency_s)
}

/// The DP exposes the optimum and uniform baselines. Restrict dominance
/// to feasible members of that set, including exact ties on the frontier.
fn tradeoffs(doc: &mut Doc, report: &HybridPartitionReport) -> Result<(), VizError> {
    let candidates = [
        ("All 2LAL", 0, Some(&report.all_2lal)),
        ("All Si", 5, report.all_photonic_si.as_ref()),
        ("All LiNbO₃", 6, report.all_photonic_ln.as_ref()),
        ("DP optimum", 1, Some(&report.optimal_hybrid)),
    ];
    let rows: Vec<_> = candidates
        .into_iter()
        .filter_map(|(name, slot, p)| Some((name, slot, p?)))
        .collect();
    for (_, _, p) in &rows {
        if ![p.total_latency_s, p.total_energy_j]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
        {
            return Err(invalid(
                "partition",
                "expected positive finite latency and energy",
            ));
        }
    }
    let f = half_frame(513.0, 673.0);
    let x = Axis::new(
        rows.iter().map(|(_, _, p)| p.total_latency_s),
        f.x0(),
        f.x1(),
    );
    let y = Axis::new(
        rows.iter().map(|(_, _, p)| p.total_energy_j),
        f.y0(),
        f.y1(),
    );
    text(
        doc,
        28.0,
        482.0,
        "title",
        "Energy and latency   /   Pareto frontier among feasible reported placements",
    );
    chart::x_axis(doc, &f, &x.ticks(4, 1.0), "Serial latency (s)");
    chart::y_axis(doc, &f, &y.ticks(4, 1.0), "Energy (J)");
    for (x, label) in [
        (554.0, "Placement"),
        (698.0, "Energy (J)"),
        (794.0, "Latency (s)"),
        (896.0, "Status"),
    ] {
        text(doc, x, 521.0, "ink", label);
    }
    let mut front = Vec::new();
    for (i, &(name, slot, p)) in rows.iter().enumerate() {
        let pareto = p.meets_constraints && !rows.iter().any(|(_, _, q)| dominates(q, p));
        let status = if pareto {
            "Pareto"
        } else if p.meets_constraints {
            "Dominated"
        } else {
            "Infeasible"
        };
        let cx = x.at(p.total_latency_s);
        let cy = y.at(p.total_energy_j);
        if pareto {
            front.push((cx, cy));
        }
        let class = format!("{}{slot}", if pareto { 'm' } else { 'o' });
        chart::datum(
            doc,
            "circle",
            &[
                ("cx", &Px(cx)),
                ("cy", &Px(cy)),
                ("class", &class),
                ("r", &if slot == 1 { 4 } else { 7 }),
                ("data-placement", &name),
                ("data-latency-s", &p.total_latency_s),
                ("data-pareto", &pareto),
                ("data-feasible", &p.meets_constraints),
                ("data-eoe-crossings", &p.eoe_crossings),
                ("data-chip-crossings", &p.chip_crossings),
            ],
            "energy-j",
            i,
            p.total_energy_j,
            &format!("{name} · {status}"),
        );
        let baseline = 554.0 + i as f64 * 36.0;
        doc.leaf(
            "circle",
            &[
                ("cx", &538),
                ("cy", &Px(baseline - 4.0)),
                ("class", &class),
                ("r", &5),
            ],
        );
        text(doc, 554.0, baseline, "ink", name);
        text(doc, 698.0, baseline, "", &short(p.total_energy_j));
        text(doc, 794.0, baseline, "", &short(p.total_latency_s));
        text(doc, 896.0, baseline, "", status);
    }
    if front.len() > 1 {
        front.sort_by(|a, b| a.0.total_cmp(&b.0));
        chart::polyline(doc, 1, &front);
    }
    Ok(())
}

/// Plot both trim policies with inclusive fidelity threshold bands. Each
/// curve fixes the other horizontal variable and the modulator technology.
/// A panel accepts up to 4,096 corners.
pub fn render_yield_hybrid_svg(
    points: &[YieldPoint],
    report: &HybridPartitionReport,
) -> Result<String, VizError> {
    limit(points.len(), 4096)?;
    for p in points {
        p.config
            .validate()
            .map_err(|e| invalid("yield config", e))?;
        for m in [p.trimmed, p.untrimmed] {
            let f = m.fidelity;
            if !p.loss_db.is_finite()
                || p.loss_db < 0.0
                || !m.energy_per_op_j.is_finite()
                || !(0.0 <= f.yield_99
                    && f.yield_99 <= f.yield_95
                    && f.yield_95 <= f.yield_90
                    && f.yield_90 <= 1.0)
            {
                return Err(invalid(
                    "yield point",
                    "invalid loss, energy or nested yield fractions",
                ));
            }
        }
    }
    let mut doc = begin_panel(
        "yield-hybrid",
        if points.is_empty() { 520.0 } else { 742.0 },
        "Photonic MZI yield   /   Hybrid 2LAL placement",
        "Curves count dies at fidelity ≥ 0.95. Shading spans thresholds 0.99 to 0.90. Link loss is priced separately.",
    );
    if points.is_empty() {
        text(
            &mut doc,
            28.0,
            78.0,
            "ink",
            "No fabrication corners selected",
        );
        doc.open("g", &[("transform", &"translate(0 -222)")]);
    } else {
        chart::legend(
            &mut doc,
            28.0,
            71.0,
            &[(0, "Untrimmed", Mark::Dot), (5, "Trimmed", Mark::Dot)],
        );
        text(
            &mut doc,
            342.0,
            75.0,
            "",
            "Each curve holds the other axis fixed. Hover over a point for its process corner.",
        );
        curves(&mut doc, points, false);
        curves(&mut doc, points, true);
    }
    stages(&mut doc, report)?;
    tradeoffs(&mut doc, report)?;
    Ok(doc.finish())
}
