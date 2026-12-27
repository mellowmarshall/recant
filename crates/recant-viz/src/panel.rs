//! Shared panel geometry and linear axes for the multi-architecture views.

use crate::chart::{self, Frame};
use crate::markup::{Doc, Px};
use crate::scale::{Linear, Tick};
use crate::{ProvenanceTag, VizError};

pub(super) const WIDTH: f64 = 1024.0;
pub(super) const BADGE: &str = ProvenanceTag::UncalibratedAnalytical.badge();

pub(super) fn invalid(field: &'static str, detail: impl ToString) -> VizError {
    VizError::InvalidParameter {
        field,
        detail: detail.to_string(),
    }
}

pub(super) fn limit(count: usize, limit: usize) -> Result<(), VizError> {
    if count > limit {
        return Err(VizError::TooManyPoints { count, limit });
    }
    Ok(())
}

/// Replace controls and XML 1.0 noncharacters before Doc escapes markup.
pub(super) fn clean(s: &str) -> String {
    s.replace(
        |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'),
        "�",
    )
}

pub(super) fn frame(top: f64, bottom: f64) -> Frame {
    Frame {
        w: WIDTH,
        h: bottom,
        top,
        bottom: 0.0,
        left: 100.0,
        right: 52.0,
    }
}

pub(super) fn begin_panel(view: &str, height: f64, title: &str, note: &str) -> Doc {
    let mut doc = Doc::new();
    let f = Frame {
        left: 28.0,
        ..frame(0.0, height)
    };
    chart::begin(
        &mut doc,
        &f,
        view,
        &[("data-provenance", &BADGE)],
        title,
        note,
    );
    chart::heading(&mut doc, &f, title, note);
    doc.leaf(
        "rect",
        &[
            ("class", &"flag"),
            ("x", &794),
            ("y", &11),
            ("width", &202),
            ("height", &30),
            ("rx", &6),
        ],
    );
    text(&mut doc, 804.0, 32.0, "flag", BADGE);
    doc
}

pub(super) fn trim_label(label: &str, columns: usize) -> String {
    let width = |c: char| if c.is_ascii() { 1 } else { 2 };
    if label.chars().map(width).sum::<usize>() <= columns {
        return label.to_owned();
    }
    let mut used = 2;
    let mut visible = String::new();
    for ch in label.chars() {
        used += width(ch);
        if used > columns {
            break;
        }
        visible.push(ch);
    }
    visible.push('…');
    visible
}

pub(super) fn column_text(doc: &mut Doc, x: f64, y: f64, class: &str, label: &str, columns: usize) {
    doc.open("g", &[]);
    doc.text_el("title", &[], label);
    doc.text_el(
        "text",
        &[
            ("x", &Px(x)),
            ("y", &Px(y)),
            ("class", &class),
            ("style", &"font:12px monospace"),
        ],
        &trim_label(label, columns),
    );
    doc.close();
}

pub(super) fn text(doc: &mut Doc, x: f64, y: f64, class: &str, label: &str) {
    doc.text_el(
        "text",
        &[("x", &Px(x)), ("y", &Px(y)), ("class", &class)],
        label,
    );
}

/// Source attributes stay in the original SI units. Near the f64 ceiling
/// keep six significant digits so the printed value cannot round to 1.80e308.
pub(super) fn short(v: f64) -> String {
    if v == 0.0 {
        "0".into()
    } else if v.abs() > 1.79e308 {
        format!("{v:.5e}")
    } else if (0.01..1e5).contains(&v.abs()) {
        format!("{v:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    } else {
        format!("{v:.2e}")
    }
}

/// A constant domain sits in the middle. Halving before subtraction handles
/// opposite extremes without losing the span of adjacent subnormal values.
#[derive(Clone, Copy)]
pub(super) struct Axis(Linear);

impl Axis {
    pub(super) fn new(values: impl IntoIterator<Item = f64>, r0: f64, r1: f64) -> Self {
        let mut iter = values.into_iter();
        let first = iter.next().unwrap_or(0.0);
        let (d0, d1) = iter.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
        Self(Linear { d0, d1, r0, r1 })
    }

    pub(super) fn at(self, v: f64) -> f64 {
        let s = self.0;
        if s.d0 == s.d1 {
            return (s.r0 + s.r1) / 2.0;
        }
        if (s.d1 - s.d0).is_finite() {
            s.at(v)
        } else {
            Linear {
                d0: s.d0 / 2.0,
                d1: s.d1 / 2.0,
                ..s
            }
            .at(v / 2.0)
        }
    }

    /// Prefer round intervals where the fixed-point labels fit the frame.
    pub(super) fn nice_ticks(self, count: usize) -> Vec<Tick> {
        let ticks = self.0.ticks(count);
        if ticks.len() < 2 || ticks.iter().any(|(_, label)| label.len() > 9) {
            self.ticks(count, 1.0)
        } else {
            ticks
        }
    }

    pub(super) fn ticks(self, count: usize, unit: f64) -> Vec<Tick> {
        let s = self.0;
        let mut ticks = Vec::new();
        for i in 0..=count {
            let t = i as f64 / count as f64;
            let v = if i == count {
                s.d1
            } else if (s.d1 - s.d0).is_finite() {
                s.d0 + (s.d1 - s.d0) * t
            } else {
                s.d0 * (1.0 - t) + s.d1 * t
            };
            let v = v.clamp(s.d0, s.d1);
            let label = short(v * unit);
            if ticks.last().is_none_or(|(_, prev)| prev != &label) {
                ticks.push((self.at(v), label));
            }
        }
        ticks
    }
}

/// Keep exact label keys in XML attributes and summary strings. XML parsers
/// normalize literal whitespace controls in attributes, so reject them too.
pub(super) fn label(value: &str, field: &'static str) -> Result<(), VizError> {
    limit(value.len(), 512)?;
    if value.trim().is_empty() {
        return Err(VizError::EmptyLabel(field));
    }
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err(invalid(field, "expected printable XML text"));
    }
    Ok(())
}

/// Validate printable XML text with a field-specific byte ceiling reported as
/// [`VizError::InvalidParameter`].
pub(super) fn bounded_label(
    value: &str,
    field: &'static str,
    max_len: usize,
) -> Result<(), VizError> {
    if value.trim().is_empty() {
        return Err(VizError::EmptyLabel(field));
    }
    if value.len() > max_len {
        return Err(invalid(
            field,
            format!("label length {} exceeds limit {max_len}", value.len()),
        ));
    }
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err(invalid(field, "expected printable XML text"));
    }
    Ok(())
}

/// Canonicalize IEEE-754 negative zero (`-0.0`) to positive zero (`0.0`).
pub(super) fn canon_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Begin a standalone panel with explicit canvas width and provenance badge.
pub(super) fn begin_tagged_panel(
    view: &str,
    width: f64,
    height: f64,
    provenance: ProvenanceTag,
    title: &str,
    note: &str,
) -> Doc {
    let badge = provenance.badge();
    let mut doc = Doc::new();
    let f = Frame {
        w: width,
        h: height,
        top: 0.0,
        bottom: 0.0,
        left: 28.0,
        right: 52.0,
    };
    chart::begin(
        &mut doc,
        &f,
        view,
        &[("data-provenance", &badge)],
        title,
        note,
    );
    chart::heading(&mut doc, &f, title, note);
    let bx = width - 230.0;
    if provenance.is_calibrated() {
        doc.leaf(
            "rect",
            &[
                ("x", &Px(bx)),
                ("y", &11),
                ("width", &202),
                ("height", &30),
                ("rx", &6),
                ("fill", &"var(--s5)"),
                ("fill-opacity", &"0.12"),
                ("stroke", &"var(--s5)"),
                ("stroke-width", &"2"),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("x", &Px(bx + 14.0)),
                ("y", &32),
                ("style", &"font:700 15px system-ui;fill:var(--s5)"),
            ],
            badge,
        );
    } else {
        doc.leaf(
            "rect",
            &[
                ("class", &"flag"),
                ("x", &Px(bx)),
                ("y", &11),
                ("width", &202),
                ("height", &30),
                ("rx", &6),
            ],
        );
        text(&mut doc, bx + 10.0, 32.0, "flag", badge);
    }
    doc
}
