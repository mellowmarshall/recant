#![doc = "Ranked PVT variance contributions and architecture shares for energy per operation."]

use crate::VizError;
use crate::chart;
use crate::markup::{Doc, Px};
use crate::panel::{begin_panel, invalid, label, limit, short, text};

/// Column and legend order for the five system energy ledgers.
pub const ARCHITECTURES: [&str; 5] = [
    "Monolithic 2LAL",
    "Parked barrel",
    "RTWO SerDes",
    "Hybrid WDM",
    "RV32 CMOS",
];
const SLOTS: [usize; 5] = [0, 1, 6, 2, 7];
const EPS: f64 = 1e-6;

/// Independent inputs in the physical sweep order, also used to break ties.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Factor {
    /// Common process coordinate for resistance, leakage and capacitance.
    Process,
    /// Supply voltage.
    Vdd,
    /// Operating temperature.
    Temperature,
    /// Resonator quality factor.
    TankQ,
    /// Optical link loss.
    OpticalLoss,
}

impl Factor {
    /// Label shared by the plot and JSON.
    pub fn label(self) -> &'static str {
        match self {
            Self::Process => "Process",
            Self::Vdd => "V_DD",
            Self::Temperature => "Temperature",
            Self::TankQ => "Tank Q",
            Self::OpticalLoss => "Optical Loss",
        }
    }
}

/// Variance fractions for one input, alone and including interactions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SobolIndex {
    /// Unique physical input within this workload.
    pub factor: Factor,
    /// First-order index.
    pub s_i: f64,
    /// Total-order index.
    pub s_ti: f64,
}

/// Sensitivities of the most frequent energy winner. Equal win rates
/// select the first architecture in [`ARCHITECTURES`] order.
#[derive(Clone, Debug, PartialEq)]
pub struct SobolWorkload {
    /// Unique workload key.
    pub name: String,
    /// One to five distinct physical inputs, in any order.
    pub factors: Vec<SobolIndex>,
    /// Fraction of draws won by each entry in [`ARCHITECTURES`].
    pub win_rates: [f64; 5],
}

fn winner(rates: &[f64; 5]) -> usize {
    (1..5).fold(0, |best, i| if rates[i] > rates[best] { i } else { best })
}

pub(super) fn canonical(input: &[SobolWorkload]) -> Result<Vec<SobolWorkload>, VizError> {
    if input.is_empty() {
        return Err(VizError::EmptySeries("workloads"));
    }
    limit(input.len(), 64)?;
    let mut rows = Vec::with_capacity(input.len());
    for item in input {
        label(&item.name, "workload")?;
        if item.factors.is_empty() {
            return Err(VizError::EmptySeries("factors"));
        }
        limit(item.factors.len(), 5)?;
        let mut row = item.clone();
        let mut seen = [false; 5];
        for f in &mut row.factors {
            if std::mem::replace(&mut seen[f.factor as usize], true) {
                return Err(invalid("factor", "duplicate physical input"));
            }
            f.s_i += 0.0;
            f.s_ti += 0.0;
            if !f.s_i.is_finite()
                || f.s_i < 0.0
                || !(0.0..=1.0 + EPS).contains(&f.s_ti)
                || f.s_i > f.s_ti + EPS
            {
                return Err(invalid(
                    "Sobol indices",
                    "expected 0 ≤ S_i ≤ S_Ti ≤ 1 within tolerance",
                ));
            }
        }
        row.factors
            .sort_by(|a, b| b.s_ti.total_cmp(&a.s_ti).then(a.factor.cmp(&b.factor)));
        for rate in &mut row.win_rates {
            *rate += 0.0;
            if !(0.0..=1.0).contains(rate) {
                return Err(invalid("win rate", "expected a fraction in [0, 1]"));
            }
        }
        let sum = row.win_rates.iter().sum::<f64>();
        if !(1.0 - EPS..=1.0 + EPS).contains(&sum) {
            return Err(invalid("win rates", "fractions must sum to one"));
        }
        rows.push(row);
    }
    let order = [
        "fft8_q15",
        "fir",
        "arx_feistel",
        "baby_jev_tcn",
        "rev_transformer",
    ];
    let rank = |w: &SobolWorkload| {
        order
            .iter()
            .position(|&key| key == w.name)
            .unwrap_or(order.len())
    };
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.name.cmp(&b.name)));
    if rows.windows(2).any(|w| w[0].name == w[1].name) {
        return Err(invalid("workload", "duplicate workload key"));
    }
    Ok(rows)
}

fn caption(name: &str) -> String {
    if name.chars().count() > 18 {
        format!("{}…", name.chars().take(17).collect::<String>())
    } else {
        name.into()
    }
}

pub(super) fn mean_shares(rows: &[SobolWorkload]) -> [f64; 5] {
    std::array::from_fn(|j| rows.iter().map(|w| w.win_rates[j]).sum::<f64>() / rows.len() as f64)
}

fn shares(doc: &mut Doc, rows: &[SobolWorkload]) {
    for (i, name) in ARCHITECTURES.iter().enumerate() {
        let x = 28.0 + i as f64 * 195.0;
        doc.leaf(
            "rect",
            &[
                ("x", &Px(x)),
                ("y", &65),
                ("width", &14),
                ("height", &10),
                ("fill", &format!("var(--s{})", SLOTS[i])),
            ],
        );
        text(doc, x + 21.0, 74.0, "ink", name);
    }
    let average = mean_shares(rows);
    let rates = rows
        .iter()
        .map(|w| (w.name.as_str(), &w.win_rates))
        .chain([("Equal-weight mean", &average)]);
    for (i, (name, values)) in rates.enumerate() {
        let y = 103.0 + 25.0 * i as f64;
        let best = winner(values);
        text(doc, 28.0, y + 4.0, "ink", &caption(name));
        let mut x = 182.0;
        for (j, &rate) in values.iter().enumerate() {
            let width = 592.0 * rate;
            chart::datum(
                doc,
                "rect",
                &[
                    ("x", &Px(x)),
                    ("y", &Px(y - 7.0)),
                    ("width", &Px(width)),
                    ("height", &14),
                    ("fill", &format!("var(--s{})", SLOTS[j])),
                    ("data-workload", &name),
                    ("data-architecture", &ARCHITECTURES[j]),
                ],
                &format!("win-rate-{j}"),
                i,
                rate,
                &format!("{name} · {} · {}%", ARCHITECTURES[j], short(rate * 100.0)),
            );
            x += width;
        }
        text(doc, 792.0, y + 4.0, "ink", ARCHITECTURES[best]);
        text(
            doc,
            926.0,
            y + 4.0,
            "",
            &format!("{}%", short(100.0 * values[best])),
        );
    }
}

fn tornado(doc: &mut Doc, row: &SobolWorkload, index: usize, scale: f64) {
    let x = 28.0 + (index % 2) as f64 * 490.0;
    let y = (index / 2) as f64 * 201.0;
    let name = &row.name;
    doc.open(
        "g",
        &[
            ("transform", &format!("translate({x} {y})")),
            ("data-workload", name),
        ],
    );
    doc.text_el("title", &[], name);
    text(doc, 0.0, 0.0, "title", &caption(name));
    text(doc, 176.0, 0.0, "", ARCHITECTURES[winner(&row.win_rates)]);
    text(doc, 336.0, 0.0, "ink", "S_i");
    text(doc, 405.0, 0.0, "ink", "S_Ti");
    for step in 0..=4 {
        let x = 96 + step * 56;
        doc.leaf(
            "line",
            &[
                ("x1", &x),
                ("x2", &x),
                ("y1", &14),
                ("y2", &146),
                ("class", &"grid"),
            ],
        );
        doc.text_el(
            "text",
            &[("x", &x), ("y", &162), ("text-anchor", &"middle")],
            &short(f64::from(step) * scale / 4.0),
        );
    }
    for (rank, f) in row.factors.iter().enumerate() {
        let cy = 29.0 + rank as f64 * 26.0;
        let factor = f.factor.label();
        text(doc, 0.0, cy + 4.0, "ink", factor);
        for (series, v, height, color, col) in [
            ("s-ti", f.s_ti, 18.0, "var(--q2)", 405.0),
            ("s-i", f.s_i, 8.0, "var(--s0)", 336.0),
        ] {
            let width = 224.0 * v.min(f.s_ti).min(scale) / scale;
            chart::datum(
                doc,
                "rect",
                &[
                    ("x", &96),
                    ("y", &Px(cy - height / 2.0)),
                    ("width", &Px(width)),
                    ("height", &height),
                    ("fill", &color),
                    ("data-factor", &factor),
                ],
                &format!("{series}-{index}"),
                rank,
                v,
                &format!("{name} · {factor} · {series} = {v}"),
            );
            text(doc, col, cy + 4.0, "", &short(v));
        }
    }
    doc.close();
}

pub(super) fn draw(rows: &[SobolWorkload]) -> String {
    let top = 207.0 + 25.0 * rows.len() as f64;
    let mut doc = begin_panel(
        "sobol-tornado",
        top + 201.0 * rows.len().div_ceil(2) as f64 - 12.0,
        "PVT sensitivity   /   Energy per operation",
        "Each bar shows the fraction of draws won by each architecture. The right column lists the leading share.",
    );
    shares(&mut doc, rows);
    text(&mut doc, 28.0, top - 43.0, "title", "Sobol indices");
    text(
        &mut doc,
        174.0,
        top - 43.0,
        "",
        "The narrow bar shows the first-order effect (S_i). The wider bar includes interactions (S_Ti).",
    );
    let scale = if rows.iter().flat_map(|w| &w.factors).any(|f| f.s_ti > 0.5) {
        1.0
    } else {
        0.5
    };
    doc.open("g", &[("transform", &format!("translate(0 {top})"))]);
    for (i, row) in rows.iter().enumerate() {
        tornado(&mut doc, row, i, scale);
    }
    doc.finish()
}

/// Draw one to 64 workloads. Rank factors by total effect, with the
/// physical sweep order for ties. Both orders share one horizontal scale.
pub fn render_sobol_tornado_svg(input: &[SobolWorkload]) -> Result<String, VizError> {
    Ok(draw(&canonical(input)?))
}
