//! A chart's frame and chrome: the SVG root (title, description, style
//! sheet, surface), the axes with their ticks and gridlines, the legend
//! and the heading. The views draw their data inside the frame's plot box.

use crate::markup::{Attrs, Doc, px};
use crate::palette::style;
use crate::scale::Tick;

/// An SVG's size and the margins around its plot box (user units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
    /// Left margin.
    pub left: f64,
    /// Right margin.
    pub right: f64,
    /// Top margin.
    pub top: f64,
    /// Bottom margin.
    pub bottom: f64,
}

impl Frame {
    /// The plot box's left edge.
    pub fn x0(&self) -> f64 {
        self.left
    }

    /// The plot box's right edge.
    pub fn x1(&self) -> f64 {
        self.w - self.right
    }

    /// The plot box's bottom edge (the baseline).
    pub fn y0(&self) -> f64 {
        self.h - self.bottom
    }

    /// The plot box's top edge.
    pub fn y1(&self) -> f64 {
        self.top
    }
}

/// Open the SVG root of view `view` with `extra` attributes, then its
/// `<title>`, `<desc>`, style sheet and surface. [`Doc::finish`] closes it.
pub fn begin(doc: &mut Doc, f: &Frame, view: &str, extra: &Attrs, title: &str, desc: &str) {
    let vb = format!("0 0 {} {}", px(f.w), px(f.h));
    let (w, h) = (px(f.w), px(f.h));
    let mut attrs: Vec<(&str, &dyn std::fmt::Display)> = vec![
        ("xmlns", &"http://www.w3.org/2000/svg"),
        ("class", &"viz"),
        ("viewBox", &vb),
        ("width", &w),
        ("height", &h),
        ("role", &"img"),
        ("data-view", &view),
    ];
    attrs.extend_from_slice(extra);
    doc.open("svg", &attrs);
    doc.text_el("title", &[], title);
    doc.text_el("desc", &[], desc);
    doc.open("style", &[]);
    doc.raw(&style());
    doc.close();
    doc.leaf(
        "rect",
        &[
            ("class", &"bg"),
            ("width", &w),
            ("height", &h),
            ("rx", &"6"),
        ],
    );
    doc.nl();
}

/// The heading: the title at the top left and a subtitle under it.
pub fn heading(doc: &mut Doc, f: &Frame, title: &str, subtitle: &str) {
    let x = px(f.left);
    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &x), ("y", &"22")],
        title,
    );
    doc.text_el("text", &[("x", &x), ("y", &"40")], subtitle);
    doc.nl();
}

/// The x axis: baseline, tick marks and labels under the plot box, and
/// the axis title centred under them.
pub fn x_axis(doc: &mut Doc, f: &Frame, ticks: &[Tick], title: &str) {
    let (y0, x0, x1) = (px(f.y0()), px(f.x0()), px(f.x1()));
    doc.leaf(
        "line",
        &[
            ("class", &"axis"),
            ("x1", &x0),
            ("y1", &y0),
            ("x2", &x1),
            ("y2", &y0),
        ],
    );
    let (yt, yl) = (px(f.y0() + 5.0), px(f.y0() + 18.0));
    for (x, label) in ticks {
        let x = px(*x);
        doc.leaf(
            "line",
            &[
                ("class", &"axis"),
                ("x1", &x),
                ("y1", &y0),
                ("x2", &x),
                ("y2", &yt),
            ],
        );
        doc.text_el(
            "text",
            &[("x", &x), ("y", &yl), ("text-anchor", &"middle")],
            label,
        );
    }
    let (xm, ym) = (px((f.x0() + f.x1()) / 2.0), px(f.y0() + 36.0));
    doc.text_el(
        "text",
        &[("x", &xm), ("y", &ym), ("text-anchor", &"middle")],
        title,
    );
    doc.nl();
}

/// The y axis: a gridline and a label at each tick, and the axis title
/// turned along the left edge.
pub fn y_axis(doc: &mut Doc, f: &Frame, ticks: &[Tick], title: &str) {
    let (x0, x1, xl) = (px(f.x0()), px(f.x1()), px(f.x0() - 8.0));
    for (y, label) in ticks {
        let (yg, yl) = (px(*y), px(*y + 4.0));
        doc.leaf(
            "line",
            &[
                ("class", &"grid"),
                ("x1", &x0),
                ("y1", &yg),
                ("x2", &x1),
                ("y2", &yg),
            ],
        );
        doc.text_el(
            "text",
            &[("x", &xl), ("y", &yl), ("text-anchor", &"end")],
            label,
        );
    }
    let (xt, ym) = (16.0, (f.y0() + f.y1()) / 2.0);
    let rot = format!("rotate(-90 {} {})", px(xt), px(ym));
    doc.text_el(
        "text",
        &[
            ("x", &px(xt)),
            ("y", &px(ym)),
            ("text-anchor", &"middle"),
            ("transform", &rot),
        ],
        title,
    );
    doc.nl();
}

/// A legend item's mark: a dot on a short line (a series drawn as a
/// line or range), or a lone diamond (a series of single points).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A dot on a short line.
    Dot,
    /// A diamond, as [`diamond`] draws it.
    Diamond,
}

/// The geometry of a diamond marker centred at `(cx, cy)`: an 8-unit
/// square turned 45°, as `<rect>` attributes (x, y, width, height,
/// transform).
pub fn diamond(cx: f64, cy: f64) -> [(&'static str, String); 5] {
    [
        ("x", px(cx - 4.0)),
        ("y", px(cy - 4.0)),
        ("width", "8".to_string()),
        ("height", "8".to_string()),
        ("transform", format!("rotate(45 {} {})", px(cx), px(cy))),
    ]
}

/// A one-row legend from `(x, y)`: per item its mark in its series slot,
/// then its label in the secondary ink.
pub fn legend(doc: &mut Doc, x: f64, y: f64, items: &[(usize, &str, Mark)]) {
    doc.open("g", &[("class", &"legend")]);
    let mut at = x;
    for (slot, label, mark) in items {
        let (l, m) = (format!("l{slot}"), format!("m{slot}"));
        let (ly, ty) = (px(y), px(y + 4.0));
        match mark {
            Mark::Dot => {
                doc.leaf(
                    "line",
                    &[
                        ("class", &l),
                        ("x1", &px(at)),
                        ("y1", &ly),
                        ("x2", &px(at + 18.0)),
                        ("y2", &ly),
                    ],
                );
                doc.leaf(
                    "circle",
                    &[
                        ("class", &m),
                        ("cx", &px(at + 9.0)),
                        ("cy", &ly),
                        ("r", &"3.5"),
                    ],
                );
            }
            Mark::Diamond => {
                let g = diamond(at + 9.0, y);
                let mut attrs: Vec<(&str, &dyn std::fmt::Display)> = vec![("class", &m)];
                attrs.extend(g.iter().map(|(k, v)| (*k, v as &dyn std::fmt::Display)));
                doc.leaf("rect", &attrs);
            }
        }
        doc.text_el("text", &[("x", &px(at + 24.0)), ("y", &ty)], label);
        at += 24.0 + 7.0 * label.chars().count() as f64 + 18.0;
    }
    doc.close();
    doc.nl();
}

/// A polyline through `points` in series slot `slot` (no data: the
/// markers on it carry the values).
pub fn polyline(doc: &mut Doc, slot: usize, points: &[(f64, f64)]) {
    let pts: Vec<String> = points
        .iter()
        .map(|(x, y)| format!("{},{}", px(*x), px(*y)))
        .collect();
    let class = format!("l{slot}");
    doc.leaf(
        "polyline",
        &[
            ("class", &class),
            ("points", &pts.join(" ")),
            ("aria-hidden", &"true"),
        ],
    );
}

/// One plotted datum: element `el` with geometry `geom`, tagged
/// `data-series`, `data-index` and `data-source` (the exact source value,
/// [`crate::markup::exact`]), with `tip` as its hover title.
pub fn datum(
    doc: &mut Doc,
    el: &'static str,
    geom: &Attrs,
    series: &str,
    index: usize,
    value: f64,
    tip: &str,
) {
    let source = crate::markup::exact(value);
    let mut attrs: Vec<(&str, &dyn std::fmt::Display)> = geom.to_vec();
    attrs.extend_from_slice(&[
        ("data-series", &series),
        ("data-index", &index),
        ("data-source", &source),
    ]);
    doc.open(el, &attrs);
    doc.text_el("title", &[], tip);
    doc.close();
}
