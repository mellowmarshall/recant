#![doc = "SVG drawing routines for 2x2 MZI blocks, crossings, control taps, and O-E-O absorbers."]

use super::layout::{AbsorberGeom, CrossingGeom, MziGeom};
use crate::markup::{Doc, Px, exact};

pub(super) fn draw_crossings(doc: &mut Doc, crossings: &[CrossingGeom]) {
    if crossings.is_empty() {
        return;
    }
    doc.open("g", &[("class", &"mzi-crossings")]);
    for c in crossings {
        let r = 4.5;
        doc.open(
            "g",
            &[
                ("class", &"mzi-crossing"),
                ("data-column", &c.column),
                ("data-mzi-index", &c.mzi_index),
                ("data-crossed-rail", &c.crossed_rail),
            ],
        );
        doc.leaf(
            "line",
            &[
                ("class", &"mzi-cross-x"),
                ("x1", &Px(c.x - r)),
                ("y1", &Px(c.y - r)),
                ("x2", &Px(c.x + r)),
                ("y2", &Px(c.y + r)),
            ],
        );
        doc.leaf(
            "line",
            &[
                ("class", &"mzi-cross-x"),
                ("x1", &Px(c.x + r)),
                ("y1", &Px(c.y - r)),
                ("x2", &Px(c.x - r)),
                ("y2", &Px(c.y + r)),
            ],
        );
        doc.close();
    }
    doc.close();
    doc.nl();
}

pub(super) fn draw_mzi(doc: &mut Doc, m: &MziGeom) {
    let cx = m.x + m.width * 0.5;
    let kind = m.kind.as_str();
    let theta_s = exact(m.theta);
    let phi_s = exact(m.phi);
    let ctrl_s = m
        .control
        .map_or_else(|| "none".to_string(), |c| c.to_string());
    doc.open(
        "g",
        &[
            ("class", &"mzi-cell"),
            ("data-mzi-index", &m.index),
            ("data-column", &m.column),
            ("data-kind", &kind),
            ("data-rail-a", &m.rail_a),
            ("data-rail-b", &m.rail_b),
            ("data-control", &ctrl_s),
            ("data-theta", &theta_s),
            ("data-phi", &phi_s),
        ],
    );
    let tip = format!(
        "col {} {} rails ({},{}) ctrl={} {}",
        m.column, m.label, m.rail_a, m.rail_b, ctrl_s, m.phase_label
    );
    doc.text_el("title", &[], &tip);

    if m.rail_b > m.rail_a + 1 {
        doc.leaf(
            "line",
            &[
                ("class", &"mzi-swap-route"),
                ("x1", &Px(cx)),
                ("y1", &Px(m.rail_a_y)),
                ("x2", &Px(cx)),
                ("y2", &Px(m.rail_b_y)),
            ],
        );
        doc.leaf(
            "circle",
            &[
                ("class", &"mzi-ctrl-dot"),
                ("cx", &Px(cx)),
                ("cy", &Px(m.rail_a_y)),
                ("r", &"3.2"),
            ],
        );
        doc.leaf(
            "circle",
            &[
                ("class", &"mzi-ctrl-dot"),
                ("cx", &Px(cx)),
                ("cy", &Px(m.rail_b_y)),
                ("r", &"3.2"),
            ],
        );
    }

    if let Some(cy) = m.control_y {
        let target_edge_y = cy.clamp(m.y, m.y + m.height);
        doc.leaf(
            "line",
            &[
                ("class", &"mzi-ctrl-line"),
                ("x1", &Px(cx)),
                ("y1", &Px(cy)),
                ("x2", &Px(cx)),
                ("y2", &Px(target_edge_y)),
            ],
        );
        doc.leaf(
            "circle",
            &[
                ("class", &"mzi-ctrl-dot"),
                ("cx", &Px(cx)),
                ("cy", &Px(cy)),
                ("r", &"4"),
            ],
        );
    }

    let box_cls = format!("mzi-box {}", m.kind.css_class());
    doc.leaf(
        "rect",
        &[
            ("class", &box_cls),
            ("x", &Px(m.x)),
            ("y", &Px(m.y)),
            ("width", &Px(m.width)),
            ("height", &Px(m.height)),
            ("rx", &"5"),
        ],
    );

    let y_top = m.y + 6.0;
    let y_bot = m.y + m.height - 6.0;
    let lx1 = m.x + 6.0;
    let lx2 = m.x + 14.0;
    let rx1 = m.x + m.width - 14.0;
    let rx2 = m.x + m.width - 6.0;
    for (ax1, ax2) in [(lx1, lx2), (rx1, rx2)] {
        doc.leaf(
            "line",
            &[
                ("class", &"mzi-coupler"),
                ("x1", &Px(ax1)),
                ("y1", &Px(y_top)),
                ("x2", &Px(ax2)),
                ("y2", &Px(y_bot)),
            ],
        );
        doc.leaf(
            "line",
            &[
                ("class", &"mzi-coupler"),
                ("x1", &Px(ax1)),
                ("y1", &Px(y_bot)),
                ("x2", &Px(ax2)),
                ("y2", &Px(y_top)),
            ],
        );
    }

    doc.text_el(
        "text",
        &[
            ("class", &"mzi-title"),
            ("x", &Px(cx)),
            ("y", &Px(m.y + 13.0)),
            ("text-anchor", &"middle"),
        ],
        &m.label,
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mzi-phase"),
            ("x", &Px(cx)),
            ("y", &Px(m.y + m.height - 6.0)),
            ("text-anchor", &"middle"),
        ],
        &m.phase_label,
    );
    doc.close();
}

pub(super) fn draw_absorbers(doc: &mut Doc, absorbers: &[AbsorberGeom]) {
    if absorbers.is_empty() {
        return;
    }
    doc.open("g", &[("class", &"mzi-absorbers")]);
    for a in absorbers {
        let cx = a.x + a.width * 0.5;
        doc.open(
            "g",
            &[
                ("class", &"mzi-oeo"),
                ("data-column", &a.column),
                ("data-absorber-bit", &a.bit),
            ],
        );
        let tip = format!(
            "col {} O-E-O burn absorber bit {} rails ({},{})",
            a.column, a.bit, a.rail_0, a.rail_1
        );
        doc.text_el("title", &[], &tip);
        doc.leaf(
            "rect",
            &[
                ("class", &"mzi-oeo-box"),
                ("x", &Px(a.x)),
                ("y", &Px(a.y)),
                ("width", &Px(a.width)),
                ("height", &Px(a.height)),
                ("rx", &"4"),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("class", &"mzi-oeo-txt"),
                ("x", &Px(cx)),
                ("y", &Px(a.y + a.height * 0.5 + 3.5)),
                ("text-anchor", &"middle"),
            ],
            "O-E-O",
        );
        doc.close();
    }
    doc.close();
    doc.nl();
}
