//! Pure-XML SVG renderers for the workspace crate DAG and per-crate
//! internal module sub-DAGs.
//!
//! Uses `crate::markup::Doc` and `crate::palette` custom properties
//! (light and dark schemes via `prefers-color-scheme`), with geometric
//! arrowheads so multiple SVGs compose in one HTML document with zero
//! duplicate element IDs and zero `url(...)` references.

use std::collections::BTreeMap;

use crate::arch_layout::{DagEdgeInput, DagLayout, DagNodeInput, NodeBox, RoutedEdge, layout};
use crate::arch_scan::{CrateArch, WorkspaceArch};
use crate::markup::{Doc, Px};
use crate::palette::style;

/// Extra CSS rules for architecture DAG SVGs, layered on `palette::style()`.
pub const ARCH_SVG_CSS: &str = concat!(
    ".viz .dag-band{fill:var(--q0);fill-opacity:.55;stroke:var(--grid);stroke-width:1}\n",
    ".viz .dag-lvl{font:600 10px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .dag-edge{fill:none;stroke:var(--ink2);stroke-width:1.35;opacity:.48}\n",
    ".viz .dag-edge.extra{stroke-dasharray:3 3;stroke-width:1;opacity:.28;display:none}\n",
    ".viz.show-all .dag-edge.extra{display:inline}\n",
    ".viz .dag-edge.back{stroke:var(--flag);stroke-dasharray:5 3;stroke-width:1.45;opacity:.85}\n",
    ".viz .dag-arr{fill:var(--ink2);opacity:.6}\n",
    ".viz .dag-arr.extra{opacity:.4;display:none}\n",
    ".viz.show-all .dag-arr.extra{display:inline}\n",
    ".viz .dag-arr.back{fill:var(--flag);opacity:.9}\n",
    ".viz .dag-edge.dim,.viz .dag-arr.dim{opacity:.08}\n",
    ".viz .dag-edge.up{stroke:var(--s0);stroke-width:2.1;opacity:1}\n",
    ".viz .dag-arr.up{fill:var(--s0);opacity:1}\n",
    ".viz .dag-edge.down{stroke:var(--s1);stroke-width:2.1;opacity:1}\n",
    ".viz .dag-arr.down{fill:var(--s1);opacity:1}\n",
    ".viz .dag-node{cursor:pointer}\n",
    ".viz .dag-node.dim{opacity:.22}\n",
    ".viz .dag-card{fill:var(--surface);stroke:var(--axis);stroke-width:1.25}\n",
    ".viz .dag-node:hover .dag-card{stroke:var(--ink);stroke-width:1.75}\n",
    ".viz .dag-node.sel .dag-card{stroke:var(--s0);stroke-width:2.25}\n",
    ".viz .dag-node.up .dag-card{stroke:var(--s0);stroke-width:1.8}\n",
    ".viz .dag-node.down .dag-card{stroke:var(--s1);stroke-width:1.8}\n",
    ".viz .dag-name{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".viz .dag-meta{font:600 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .dag-sub{font:10px system-ui,-apple-system,\"Segoe UI\",sans-serif;fill:var(--ink2)}\n",
    ".viz .dag-chip-bg{fill:var(--q0);stroke:var(--grid);stroke-width:.8}\n",
    ".viz .dag-chip-txt{font:9px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
);

/// Compute the layered layout of the workspace crate DAG.
pub fn workspace_layout(arch: &WorkspaceArch) -> Result<DagLayout, String> {
    let nodes: Vec<DagNodeInput> = arch
        .crates
        .iter()
        .map(|c| {
            let mut top_mods: Vec<(&str, usize)> = c
                .modules
                .iter()
                .map(|m| (m.name.as_str(), m.members.len()))
                .collect();
            top_mods.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let chips: Vec<String> = top_mods
                .into_iter()
                .take(3)
                .map(|(name, count)| {
                    if count > 1 {
                        format!("{name}({count})")
                    } else {
                        name.to_string()
                    }
                })
                .collect();
            let subtitle = short_role(c);
            DagNodeInput {
                id: c.name.clone(),
                title: short_crate_name(&c.name),
                subtitle,
                metric: format_loc(c.loc),
                slot: c.band.slot(),
                band: c.band.key().to_string(),
                chips,
                files: c.files,
                loc: c.loc,
            }
        })
        .collect();

    let mut edges = Vec::new();
    for c in &arch.crates {
        for dep in &c.deps {
            edges.push(DagEdgeInput {
                from: dep.clone(),
                to: c.name.clone(),
            });
        }
    }
    layout(nodes, &edges)
}

/// Compute the layered layout of one crate's internal module sub-DAG.
pub fn crate_layout(krate: &CrateArch) -> Result<DagLayout, String> {
    if krate.modules.is_empty() {
        return Err(format!(
            "crate {} has no declared top-level modules",
            krate.name
        ));
    }
    let slot = krate.band.slot();
    let band = krate.band.key().to_string();
    let nodes: Vec<DagNodeInput> = krate
        .modules
        .iter()
        .map(|m| {
            let subtitle = if m.members.len() > 1 {
                format!("{} mods · {} files", m.members.len(), m.files)
            } else if m.files > 1 {
                format!("{} files", m.files)
            } else {
                "1 file".to_string()
            };
            let chips = if m.members.len() > 1 {
                m.members.iter().take(3).cloned().collect()
            } else {
                Vec::new()
            };
            DagNodeInput {
                id: m.name.clone(),
                title: m.name.clone(),
                subtitle,
                metric: format_loc(m.loc),
                slot,
                band: band.clone(),
                chips,
                files: m.files,
                loc: m.loc,
            }
        })
        .collect();

    let mut edges = Vec::new();
    for m in &krate.modules {
        for dep in &m.deps {
            edges.push(DagEdgeInput {
                from: dep.clone(),
                to: m.name.clone(),
            });
        }
    }
    layout(nodes, &edges)
}

/// Render the standalone SVG for the workspace crate DAG.
pub fn workspace_svg(arch: &WorkspaceArch) -> Result<String, String> {
    let laid = workspace_layout(arch)?;
    Ok(render_svg(
        &laid,
        "arch-workspace",
        &arch.workspace_name,
        false,
        true,
    ))
}

/// Render the standalone SVG for one crate's internal module sub-DAG.
pub fn crate_svg(krate: &CrateArch) -> Result<String, String> {
    let laid = crate_layout(krate)?;
    Ok(render_svg(
        &laid,
        "arch-crate",
        &krate.name,
        krate.clustered,
        true,
    ))
}

/// Render a laid-out DAG SVG without duplicating `<style>` when embedded
/// inside an HTML page that already supplies `palette::style()` +
/// [`ARCH_SVG_CSS`].
pub(crate) fn render_embedded_svg(
    laid: &DagLayout,
    view: &str,
    subject: &str,
    clustered: bool,
) -> String {
    render_svg(laid, view, subject, clustered, false)
}

fn render_svg(
    laid: &DagLayout,
    view: &str,
    subject: &str,
    clustered: bool,
    embed_style: bool,
) -> String {
    let mut doc = Doc::new();
    let w = Px(laid.width);
    let h = Px(laid.height);
    let vb = format_args!("0 0 {w} {h}");
    let clustered_s = if clustered { "true" } else { "false" };
    doc.open(
        "svg",
        &[
            ("xmlns", &"http://www.w3.org/2000/svg"),
            ("class", &"viz dag-svg"),
            ("viewBox", &vb),
            ("width", &w),
            ("height", &h),
            ("data-view", &view),
            ("data-subject", &subject),
            ("data-clustered", &clustered_s),
            ("data-nodes", &laid.boxes.len()),
            ("data-reduced-edges", &laid.reduced_edges),
            ("data-forward-edges", &laid.forward_edges),
            ("data-back-edges", &laid.back_edges),
        ],
    );
    if embed_style {
        doc.open("style", &[]);
        doc.raw(&style());
        doc.raw(ARCH_SVG_CSS);
        doc.close();
    }
    doc.leaf(
        "rect",
        &[
            ("class", &"bg"),
            ("width", &w),
            ("height", &h),
            ("rx", &"6"),
        ],
    );

    // Level guide bands.
    let band_w = Px(laid.width - 16.0);
    for lb in &laid.levels {
        let by = Px(lb.y);
        let bh = Px(lb.h);
        doc.leaf(
            "rect",
            &[
                ("class", &"dag-band"),
                ("x", &"8"),
                ("y", &by),
                ("width", &band_w),
                ("height", &bh),
                ("rx", &"6"),
            ],
        );
        let ly = Px(lb.y + 16.0);
        let lbl = format!("L{}", lb.level);
        doc.text_el(
            "text",
            &[("class", &"dag-lvl"), ("x", &"14"), ("y", &ly)],
            &lbl,
        );
    }

    let by_id: BTreeMap<&str, &NodeBox> =
        laid.boxes.iter().map(|b| (b.node.id.as_str(), b)).collect();

    // Edges first so nodes paint cleanly above curves.
    doc.open("g", &[("class", &"dag-edges")]);
    for e in &laid.edges {
        draw_edge(&mut doc, e, &by_id);
    }
    doc.close();

    // Nodes.
    doc.open("g", &[("class", &"dag-nodes")]);
    for b in &laid.boxes {
        draw_node(&mut doc, b);
    }
    doc.close();
    doc.finish()
}

fn draw_edge(doc: &mut Doc, e: &RoutedEdge, by_id: &BTreeMap<&str, &NodeBox>) {
    let kind = if e.back { "back" } else { "forward" };
    let red = if e.reduced { "true" } else { "false" };
    let mut cls = String::from("dag-edge");
    let mut acls = String::from("dag-arr");
    if e.back {
        cls.push_str(" back");
        acls.push_str(" back");
    } else if !e.reduced {
        cls.push_str(" extra");
        acls.push_str(" extra");
    }
    doc.leaf(
        "path",
        &[
            ("class", &cls),
            ("d", &e.path),
            ("data-from", &e.from),
            ("data-to", &e.to),
            ("data-kind", &kind),
            ("data-reduced", &red),
        ],
    );
    if let Some(b) = by_id.get(e.to.as_str()) {
        let poly = arrowhead_points(b, e.back);
        doc.leaf(
            "polygon",
            &[
                ("class", &acls),
                ("points", &poly),
                ("data-from", &e.from),
                ("data-to", &e.to),
                ("data-kind", &kind),
                ("data-reduced", &red),
            ],
        );
    }
}

fn arrowhead_points(b: &NodeBox, back: bool) -> String {
    if back {
        let tx = b.x + b.w - 10.0;
        let ty = b.y + b.h * 0.5;
        format!(
            "{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}",
            tx,
            ty,
            tx + 6.5,
            ty - 3.2,
            tx + 6.5,
            ty + 3.2
        )
    } else {
        let tx = b.x + b.w / 2.0;
        let ty = b.y;
        format!(
            "{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}",
            tx,
            ty,
            tx - 3.4,
            ty - 6.5,
            tx + 3.4,
            ty - 6.5
        )
    }
}

fn draw_node(doc: &mut Doc, b: &NodeBox) {
    let x = Px(b.x);
    let y = Px(b.y);
    let w = Px(b.w);
    let h = Px(b.h);
    doc.open(
        "g",
        &[
            ("class", &"dag-node"),
            ("data-id", &b.node.id),
            ("data-level", &b.level),
            ("data-band", &b.node.band),
            ("data-loc", &b.node.loc),
            ("data-files", &b.node.files),
        ],
    );
    doc.leaf(
        "rect",
        &[
            ("class", &"dag-card"),
            ("x", &x),
            ("y", &y),
            ("width", &w),
            ("height", &h),
            ("rx", &"6"),
        ],
    );
    let ax = Px(b.x + 1.0);
    let ay = Px(b.y + 4.0);
    let ah = Px(b.h - 8.0);
    let fill = format_args!("var(--s{})", b.node.slot);
    doc.leaf(
        "rect",
        &[
            ("x", &ax),
            ("y", &ay),
            ("width", &"3.5"),
            ("height", &ah),
            ("rx", &"2"),
            ("fill", &fill),
        ],
    );

    let max_title_chars = ((b.w - 48.0) / 6.6).floor().max(6.0) as usize;
    let title = truncate(&b.node.title, max_title_chars);
    let tx = Px(b.x + 9.0);
    let ty = Px(b.y + 16.0);
    doc.text_el(
        "text",
        &[("class", &"dag-name"), ("x", &tx), ("y", &ty)],
        &title,
    );

    let mx = Px(b.x + b.w - 6.0);
    doc.text_el(
        "text",
        &[
            ("class", &"dag-meta"),
            ("x", &mx),
            ("y", &ty),
            ("text-anchor", &"end"),
        ],
        &b.node.metric,
    );

    let max_sub_chars = ((b.w - 16.0) / 5.5).floor().max(8.0) as usize;
    let sub = truncate(&b.node.subtitle, max_sub_chars);
    let sy = Px(b.y + 30.0);
    doc.text_el(
        "text",
        &[("class", &"dag-sub"), ("x", &tx), ("y", &sy)],
        &sub,
    );

    if !b.node.chips.is_empty() && b.h >= 58.0 {
        let mut cx = b.x + 9.0;
        let cy = b.y + 39.0;
        let max_x = b.x + b.w - 6.0;
        for chip in &b.node.chips {
            let label = truncate(chip, 14);
            let cw = (label.len() as f64 * 5.2 + 9.0).max(24.0);
            if cx + cw > max_x {
                break;
            }
            let cxs = Px(cx);
            let cys = Px(cy);
            let cws = Px(cw);
            doc.leaf(
                "rect",
                &[
                    ("class", &"dag-chip-bg"),
                    ("x", &cxs),
                    ("y", &cys),
                    ("width", &cws),
                    ("height", &"15"),
                    ("rx", &"3"),
                ],
            );
            let ctx = Px(cx + 4.5);
            let cty = Px(cy + 10.5);
            doc.text_el(
                "text",
                &[("class", &"dag-chip-txt"), ("x", &ctx), ("y", &cty)],
                &label,
            );
            cx += cw + 4.0;
        }
    }
    doc.close();
}

/// Format a line count compactly (`711`, `3.9k`, `66.6k`).
pub fn format_loc(loc: usize) -> String {
    if loc >= 1000 {
        format!("{:.1}k", loc as f64 / 1000.0)
    } else {
        loc.to_string()
    }
}

fn short_crate_name(name: &str) -> String {
    name.strip_prefix("recant-").unwrap_or(name).to_string()
}

fn short_role(c: &CrateArch) -> String {
    let raw = c.description.trim();
    if raw.is_empty() {
        return format!("{} files", c.files);
    }
    let first = raw.split(':').next().unwrap_or(raw).trim();
    truncate(first, 26)
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 1 {
        let mut cut: String = head.chars().take(max_chars - 1).collect();
        cut.push('…');
        cut
    } else {
        head
    }
}
