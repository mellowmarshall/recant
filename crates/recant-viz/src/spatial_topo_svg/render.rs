#![doc = "SVG rendering routines for spatial region and channel topology graphs."]

use super::layout::{self, CARD_H, CARD_W, EdgeGeom};
use super::{CanonicalTopology, SpatialArch, SpatialChannelEdge, SpatialLink, SpatialRegionNode};
use crate::markup::{Doc, Px, exact};
use crate::panel::{begin_tagged_panel, column_text, short, text, trim_label};

fn draw_pill(doc: &mut Doc, rect: (f64, f64, f64, f64), color: &str, label: &str, bold: bool) {
    let (x, y, w, h) = rect;
    doc.leaf(
        "rect",
        &[
            ("x", &Px(x)),
            ("y", &Px(y)),
            ("width", &Px(w)),
            ("height", &Px(h)),
            ("rx", &4),
            ("fill", &color),
            ("fill-opacity", &"0.16"),
            ("stroke", &color),
            ("stroke-width", &"1.3"),
        ],
    );
    let fill = if bold { color } else { "var(--ink)" };
    let weight = if bold { "700" } else { "500" };
    doc.text_el(
        "text",
        &[
            ("x", &Px(x + w / 2.0)),
            ("y", &Px(y + h * 0.7)),
            ("text-anchor", &"middle"),
            (
                "style",
                &format!("font:{weight} 10px system-ui;fill:{fill}"),
            ),
        ],
        label,
    );
}

fn draw_edge_stroke(doc: &mut Doc, d: &str, link: SpatialLink) {
    let color = format!("var(--s{})", link.slot());
    let (w, dash, overlay) = match link {
        SpatialLink::SyncWire => ("2.2", None, None),
        SpatialLink::HybridBond => ("5.4", None, Some(("var(--surface)", "1.6", None))),
        SpatialLink::SerDes => ("2.4", Some("7 4"), None),
        SpatialLink::OpticalWdm => ("3.4", None, Some(("var(--s3)", "1.5", Some("3 5")))),
    };
    let mut base: Vec<(&str, &dyn std::fmt::Display)> = vec![
        ("d", &d),
        ("fill", &"none"),
        ("stroke", &color),
        ("stroke-width", &w),
    ];
    if let Some(ref pat) = dash {
        base.push(("stroke-dasharray", pat));
    }
    doc.leaf("path", &base);
    if let Some((ov_color, ov_w, ov_dash)) = overlay {
        let mut ov: Vec<(&str, &dyn std::fmt::Display)> = vec![
            ("d", &d),
            ("fill", &"none"),
            ("stroke", &ov_color),
            ("stroke-width", &ov_w),
        ];
        if let Some(ref pat) = ov_dash {
            ov.push(("stroke-dasharray", pat));
        }
        doc.leaf("path", &ov);
    }
}

fn draw_legend(doc: &mut Doc) {
    for (i, arch) in SpatialArch::ALL.iter().enumerate() {
        let x = 28.0 + i as f64 * 124.0;
        let fill = format!("var(--s{})", arch.slot());
        doc.leaf(
            "rect",
            &[
                ("x", &Px(x)),
                ("y", &60),
                ("width", &12),
                ("height", &12),
                ("rx", &3),
                ("fill", &fill),
            ],
        );
        text(doc, x + 18.0, 70.0, "ink", arch.label());
    }
    for (i, &link) in SpatialLink::ALL.iter().enumerate() {
        let x = 28.0 + i as f64 * 165.0;
        let d = format!("M {},92 L {},92", Px(x), Px(x + 28.0));
        draw_edge_stroke(doc, &d, link);
        text(doc, x + 36.0, 96.0, "ink", link.key());
    }
    draw_pill(
        doc,
        (716.0, 82.0, 58.0, 18.0),
        "var(--flag)",
        "COMMIT",
        true,
    );
    text(doc, 782.0, 95.0, "", "Irreversible commit horizon sink");
}

fn draw_arrow(doc: &mut Doc, x: f64, y: f64, dx: f64, dy: f64, color: &str) {
    let len = dx.hypot(dy).max(1e-6);
    let (ux, uy) = (dx / len, dy / len);
    let (px, py) = (-uy, ux);
    let (bx, by) = (x - ux * 9.0, y - uy * 9.0);
    let pts = format!(
        "{},{} {},{} {},{}",
        Px(x),
        Px(y),
        Px(bx + px * 4.5),
        Px(by + py * 4.5),
        Px(bx - px * 4.5),
        Px(by - py * 4.5)
    );
    doc.leaf("polygon", &[("points", &pts), ("fill", &color)]);
}

fn draw_channel(doc: &mut Doc, idx: usize, c: &SpatialChannelEdge, g: &EdgeGeom) {
    let pj_exact = exact(c.pj_per_word);
    let stream_lbl = format!("Stream<{}, {}>", c.elem_type, c.capacity);
    let color = format!("var(--s{})", c.link.slot());
    doc.open(
        "g",
        &[
            ("class", &"spatial-channel"),
            ("data-series", &"channel-pj-per-word"),
            ("data-index", &idx),
            ("data-source", &pj_exact),
            ("data-channel-id", &c.id),
            ("data-channel-name", &c.name),
            ("data-from", &c.src),
            ("data-to", &c.dst),
            ("data-link", &c.link.key()),
            ("data-elem-type", &c.elem_type),
            ("data-capacity", &c.capacity),
            ("data-eoe", &c.eoe_conversions),
            ("data-commit-horizon", &c.has_commit_horizon),
        ],
    );
    doc.text_el(
        "title",
        &[],
        &format!(
            "{} ({} -> {}): {stream_lbl} · {} · {} EOE · {} pJ/word",
            c.name,
            c.src,
            c.dst,
            c.link.key(),
            c.eoe_conversions,
            pj_exact
        ),
    );
    draw_edge_stroke(doc, &g.path_d, c.link);
    if c.link == SpatialLink::HybridBond {
        let (dx, dy) = if g.bottom { (7.0, 0.0) } else { (0.0, 7.0) };
        for (bx, by) in [(g.x1, g.y1), (g.x2, g.y2)] {
            doc.leaf(
                "line",
                &[
                    ("x1", &Px(bx - dx)),
                    ("y1", &Px(by - dy)),
                    ("x2", &Px(bx + dx)),
                    ("y2", &Px(by + dy)),
                    ("stroke", &color),
                    ("stroke-width", &"3"),
                ],
            );
        }
    }
    let (dx, dy) = if g.bottom { (0.0, -1.0) } else { (1.0, 0.0) };
    draw_arrow(doc, g.x2, g.y2, dx, dy, &color);
    doc.text_el(
        "text",
        &[
            ("x", &Px(g.mx)),
            ("y", &Px(g.my)),
            ("text-anchor", &"middle"),
            ("class", &"ink"),
            ("style", &"font:10.5px monospace"),
            ("data-series", &"channel-capacity"),
            ("data-index", &idx),
            ("data-source", &c.capacity),
        ],
        &trim_label(&stream_lbl, 25),
    );
    doc.text_el(
        "text",
        &[
            ("x", &Px(g.mx)),
            ("y", &Px(g.my + 25.0)),
            ("text-anchor", &"middle"),
            ("style", &"font:10px monospace"),
        ],
        &trim_label(
            &format!("{} · {} pJ/w", c.link.key(), short(c.pj_per_word)),
            26,
        ),
    );
    if c.link == SpatialLink::OpticalWdm || c.eoe_conversions > 0 {
        doc.open("g", &[("data-eoe-badge", &"true")]);
        let width = 52.0 + 6.5 * c.eoe_conversions.to_string().len() as f64;
        draw_pill(
            doc,
            (g.mx - width / 2.0, g.my + 32.0, width, 16.0),
            "var(--s3)",
            &format!("EOE ×{}", c.eoe_conversions),
            false,
        );
        doc.close();
    }
    if c.has_commit_horizon {
        doc.open("g", &[("data-commit-badge", &"true")]);
        draw_pill(
            doc,
            (g.mx - 27.0, g.my - 31.0, 54.0, 17.0),
            "var(--flag)",
            "COMMIT",
            true,
        );
        doc.close();
    }
    doc.close();
}

fn draw_region(doc: &mut Doc, idx: usize, r: &SpatialRegionNode, layer: usize, (x, y): (f64, f64)) {
    let accent = format!("var(--s{})", r.arch.slot());
    doc.open(
        "g",
        &[
            ("class", &"spatial-region"),
            ("data-series", &"region-clock-ps"),
            ("data-index", &idx),
            ("data-source", &r.clock_ps),
            ("data-region-id", &r.id),
            ("data-region-name", &r.name),
            ("data-arch", &r.arch.key()),
            ("data-local-words", &r.local_words),
        ],
    );
    doc.text_el(
        "title",
        &[],
        &format!(
            "{} ({}) · {} · {} ps · {} local words",
            r.name,
            r.id,
            r.arch.label(),
            r.clock_ps,
            r.local_words
        ),
    );
    doc.leaf(
        "rect",
        &[
            ("x", &Px(x)),
            ("y", &Px(y)),
            ("width", &Px(CARD_W)),
            ("height", &Px(CARD_H)),
            ("rx", &8),
            ("fill", &"var(--surface)"),
            ("stroke", &accent),
            ("stroke-width", &"2.2"),
        ],
    );
    doc.leaf(
        "rect",
        &[
            ("x", &Px(x)),
            ("y", &Px(y)),
            ("width", &Px(CARD_W)),
            ("height", &24),
            ("rx", &8),
            ("fill", &accent),
            ("fill-opacity", &"0.16"),
        ],
    );
    text(doc, x + 10.0, y + 16.5, "ink", r.arch.label());
    doc.text_el(
        "text",
        &[
            ("x", &Px(x + CARD_W - 10.0)),
            ("y", &Px(y + 16.5)),
            ("text-anchor", &"end"),
            ("font-size", &"10"),
        ],
        &format!("L{layer}"),
    );
    doc.text_el(
        "text",
        &[
            ("x", &Px(x + 10.0)),
            ("y", &Px(y + 46.0)),
            ("class", &"title"),
            ("style", &"font:600 14px monospace"),
        ],
        &trim_label(&r.name, 15),
    );
    column_text(
        doc,
        x + 10.0,
        y + 68.0,
        "",
        &format!("Clock  {} ps", r.clock_ps),
        18,
    );
    doc.text_el(
        "text",
        &[
            ("x", &Px(x + 10.0)),
            ("y", &Px(y + 88.0)),
            ("style", &"font:12px monospace"),
            ("data-series", &"region-local-words"),
            ("data-index", &idx),
            ("data-source", &r.local_words),
        ],
        &trim_label(&format!("Local  {} words", r.local_words), 18),
    );
    doc.close();
}

pub(super) fn draw(topo: &CanonicalTopology) -> String {
    let layout = layout::compute(topo);
    let mut doc = begin_tagged_panel(
        "spatial-topology",
        layout.width,
        layout.height,
        topo.provenance,
        &topo.title,
        &topo.note,
    );
    draw_legend(&mut doc);

    for (idx, (c, geom)) in topo.channels.iter().zip(&layout.edges).enumerate() {
        draw_channel(&mut doc, idx, c, geom);
    }
    for (idx, r) in topo.regions.iter().enumerate() {
        draw_region(
            &mut doc,
            idx,
            r,
            topo.layers[&r.id],
            layout.pos[r.id.as_str()],
        );
    }

    text(&mut doc, 28.0, layout.table_top, "title", "Channel ledger");
    if topo.channels.is_empty() {
        text(
            &mut doc,
            28.0,
            layout.table_top + 24.0,
            "",
            "No directed SPSC channels declared.",
        );
    } else {
        for (idx, c) in topo.channels.iter().enumerate() {
            let y = layout.table_top + 26.0 + 26.0 * idx as f64;
            column_text(&mut doc, 28.0, y, "ink", &c.name, 20);
            doc.open("g", &[]);
            doc.text_el("title", &[], &format!("{} → {}", c.src, c.dst));
            doc.text_el(
                "text",
                &[
                    ("x", &185),
                    ("y", &Px(y)),
                    ("style", &"font:12px monospace"),
                ],
                &format!("{} → {}", trim_label(&c.src, 11), trim_label(&c.dst, 11)),
            );
            doc.close();
            column_text(
                &mut doc,
                380.0,
                y,
                "ink",
                &format!("Stream<{}, {}>", c.elem_type, c.capacity),
                26,
            );
            text(&mut doc, 585.0, y, "", c.link.key());
            doc.text_el(
                "text",
                &[
                    ("x", &680),
                    ("style", &"font:10px monospace"),
                    ("y", &Px(y)),
                    ("data-series", &"channel-eoe"),
                    ("data-index", &idx),
                    ("data-source", &c.eoe_conversions),
                ],
                &format!("EOE {}", c.eoe_conversions),
            );
            doc.text_el(
                "text",
                &[
                    ("x", &775),
                    ("y", &Px(y)),
                    ("style", &"font:10px monospace"),
                ],
                &format!("{} pJ/word", short(c.pj_per_word)),
            );
            if c.has_commit_horizon {
                text(&mut doc, 900.0, y, "ink", "COMMIT horizon");
            }
        }
    }
    doc.finish()
}
