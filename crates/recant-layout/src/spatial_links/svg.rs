#![doc = "Zero-dependency valid XML/SVG multi-tier spatial interconnect overlay."]

use std::collections::BTreeSet;
use std::fmt::Write;

use super::geometry::RoutedGeometry;
use super::report::fixed;
use super::{PROVENANCE, SpatialLinkAssembly};
use crate::island_floorplan_svg::label;

fn cardinal(d: f64) -> f64 {
    if d > 1e-12 {
        1.0
    } else if d < -1e-12 {
        -1.0
    } else {
        0.0
    }
}

pub(super) fn polyline_d(points: &[(f64, f64)], radius: f64) -> String {
    let (x0, y0) = points[0];
    let mut d = format!("M{} {}", fixed(x0, 2), fixed(y0, 2));
    if radius <= 0.0 || points.len() <= 2 {
        for &(x, y) in &points[1..] {
            let _ = write!(d, " L{} {}", fixed(x, 2), fixed(y, 2));
        }
        return d;
    }
    for turn in points.windows(3) {
        let (x, y) = turn[1];
        let dir = |(a, b): (f64, f64)| (cardinal(a - x), cardinal(b - y));
        let (u, v) = dir(turn[0]);
        let (s, t) = dir(turn[2]);
        let sweep = u8::from(v * s - u * t > 0.0);
        let _ = write!(
            d,
            " L{} {} A{} {} 0 0 {sweep} {} {}",
            fixed(x + radius * u, 2),
            fixed(y + radius * v, 2),
            fixed(radius, 2),
            fixed(radius, 2),
            fixed(x + radius * s, 2),
            fixed(y + radius * t, 2),
        );
    }
    let (xe, ye) = points[points.len() - 1];
    let _ = write!(d, " L{} {}", fixed(xe, 2), fixed(ye, 2));
    d
}

impl SpatialLinkAssembly {
    /// Render a standalone valid XML/SVG multi-tier overlay covering all 4 interconnect fabrics.
    pub fn svg(&self) -> String {
        let r = self.rules;
        let tiers = usize::from(r.tier_count);
        let panel_w = 540.0;
        let gap = 40.0;
        let margin_x = 40.0;
        let panels_w =
            margin_x * 2.0 + tiers as f64 * panel_w + (tiers.saturating_sub(1)) as f64 * gap;
        let canvas_w = panels_w.max(1100.0);
        let scale = (panel_w / r.die_width_um).min(420.0 / r.die_height_um);
        let draw_w = r.die_width_um * scale;
        let draw_h = r.die_height_um * scale;
        let top = 115.0;
        let bottom = top + draw_h;
        let canvas_h = bottom + 85.0;
        let title = label(&self.name);
        let mut out = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">
<title>{title} · 4-Link Spatial Interconnect Signoff</title>
<style>
text {{ font-family: sans-serif; fill: #142f44 }}
.die {{ fill: #f8fafc; stroke: #64748b; stroke-width: 2 }}
.island {{ fill: #e2eef8; stroke: #476c8e; stroke-width: 1.5 }}
.sync-wire {{ fill: none; stroke: #1d4ed8; stroke-width: 3 }}
.hybrid-koz {{ fill: #fef3c7; fill-opacity: .55; stroke: #b45309; stroke-dasharray: 4 3; stroke-width: 1.5 }}
.hybrid-rdl {{ fill: none; stroke: #b45309; stroke-width: 2 }}
.hybrid-bond {{ fill: #f59e0b; stroke: #92400e; stroke-width: 1.2 }}
.hybrid-bump {{ fill: #78350f }}
.serdes-p {{ fill: none; stroke: #7c3aed; stroke-width: 2 }}
.serdes-n {{ fill: none; stroke: #a855f7; stroke-width: 2; stroke-dasharray: 4 2 }}
.optical-wdm {{ fill: none; stroke: #0f766e; stroke-width: 3 }}
.mrr-halo {{ fill: #be185d; fill-opacity: .09; stroke: #be185d; stroke-dasharray: 3 2; stroke-width: 1.2 }}
.crossing {{ fill: white; stroke: #0f766e; stroke-width: 2 }}
</style>
<rect width="100%" height="100%" fill="white"/>
<text x="40" y="42" font-size="24" font-weight="bold">{title}</text>
<text x="{}" y="42" text-anchor="end" font-size="15">{PROVENANCE}</text>
<text x="40" y="72" font-size="14">{} × {} µm · {} tiers · {} links · Co-DRC pass</text>
"##,
            fixed(canvas_w, 1),
            fixed(canvas_h, 1),
            fixed(canvas_w, 1),
            fixed(canvas_h, 1),
            fixed(canvas_w - 40.0, 1),
            fixed(r.die_width_um, 1),
            fixed(r.die_height_um, 1),
            r.tier_count,
            self.links.len(),
        );
        for tier in 0..r.tier_count {
            let panel_x = 0.5 * (canvas_w - panels_w)
                + margin_x
                + f64::from(tier) * (panel_w + gap)
                + 0.5 * (panel_w - draw_w);
            let _ = writeln!(
                out,
                r#"<text x="{}" y="{}" font-size="14" font-weight="bold">Tier {tier}</text>"#,
                fixed(panel_x, 2),
                fixed(top - 10.0, 2),
            );
            let _ = writeln!(
                out,
                r#"<g class="tier-panel" data-tier="{tier}" transform="translate({} {}) scale({} -{})">"#,
                fixed(panel_x, 2),
                fixed(bottom, 2),
                fixed(scale, 6),
                fixed(scale, 6),
            );
            let _ = writeln!(
                out,
                r#"<rect class="die" x="0" y="0" width="{}" height="{}"/>"#,
                fixed(r.die_width_um, 2),
                fixed(r.die_height_um, 2),
            );
            for island in &self.islands {
                if island.bounds.tier != tier {
                    continue;
                }
                let b = island.bounds;
                let _ = writeln!(
                    out,
                    r#"<rect class="island" x="{}" y="{}" width="{}" height="{}"><title>{}</title></rect>"#,
                    fixed(b.x0_um, 2),
                    fixed(b.y0_um, 2),
                    fixed(b.width_um(), 2),
                    fixed(b.height_um(), 2),
                    label(&island.name),
                );
                let cx = 0.5 * (b.x0_um + b.x1_um);
                let cy = 0.5 * (b.y0_um + b.y1_um);
                let _ = writeln!(
                    out,
                    r#"<text transform="translate({} {}) scale(1 -1)" text-anchor="middle" font-size="18">{}</text>"#,
                    fixed(cx, 2),
                    fixed(cy, 2),
                    label(&island.name),
                );
            }
            let mut crossings = BTreeSet::new();
            for link in &self.links {
                let lname = label(&link.spec.name);
                match &link.geometry {
                    RoutedGeometry::SyncWire(g) if g.tier == tier => {
                        let d = polyline_d(&g.points_um, 0.0);
                        let _ = writeln!(
                            out,
                            r#"<path class="sync-wire" d="{d}"><title>{lname} · SyncWire · {} ps</title></path>"#,
                            fixed(link.parasitics.elmore_ps, 2),
                        );
                    }
                    RoutedGeometry::HybridBond(g) if tier >= g.tier_low && tier <= g.tier_high => {
                        if tier == link.spec.src.tier && !g.rdl_points_um.is_empty() {
                            let d = polyline_d(&g.rdl_points_um, 0.0);
                            let _ = writeln!(
                                out,
                                r#"<path class="hybrid-rdl" d="{d}"><title>{lname} · RDL</title></path>"#
                            );
                        }
                        let k = g.koz_bbox_um;
                        let a = g.array_bbox_um;
                        let _ = writeln!(
                            out,
                            r#"<rect class="hybrid-koz" x="{}" y="{}" width="{}" height="{}"/>"#,
                            fixed(k.x0_um, 2),
                            fixed(k.y0_um, 2),
                            fixed(k.width_um(), 2),
                            fixed(k.height_um(), 2),
                        );
                        let _ = writeln!(
                            out,
                            r#"<rect class="hybrid-bond" x="{}" y="{}" width="{}" height="{}"><title>{lname} · 3D HybridBond T{}-T{}</title></rect>"#,
                            fixed(a.x0_um, 2),
                            fixed(a.y0_um, 2),
                            fixed(a.width_um(), 2),
                            fixed(a.height_um(), 2),
                            g.tier_low,
                            g.tier_high,
                        );
                        let bump_r = (0.4 * g.tsv_diameter_um).max(0.8);
                        for &(bx, by) in &g.bump_centers_um {
                            let _ = writeln!(
                                out,
                                r#"<circle class="hybrid-bump" cx="{}" cy="{}" r="{}"/>"#,
                                fixed(bx, 2),
                                fixed(by, 2),
                                fixed(bump_r, 2),
                            );
                        }
                    }
                    RoutedGeometry::SerDes(g) if g.tier == tier => {
                        for lane in &g.lanes_geom {
                            let dp = polyline_d(&lane.p_points_um, 0.0);
                            let dn = polyline_d(&lane.n_points_um, 0.0);
                            let _ = writeln!(
                                out,
                                r#"<path class="serdes-p" d="{dp}"><title>{lname} · SerDes lane {} P</title></path>"#,
                                lane.lane_index,
                            );
                            let _ = writeln!(
                                out,
                                r#"<path class="serdes-n" d="{dn}"><title>{lname} · SerDes lane {} N</title></path>"#,
                                lane.lane_index,
                            );
                        }
                    }
                    RoutedGeometry::OpticalWdm(g) if g.tier == tier => {
                        let d = polyline_d(&g.points_um, g.bend_radius_um);
                        let _ = writeln!(
                            out,
                            r#"<path class="optical-wdm" d="{d}"><title>{lname} · OpticalWdm · {} dB</title></path>"#,
                            fixed(link.parasitics.insertion_loss_db, 4),
                        );
                        for &(mx, my) in &[g.points_um[0], g.points_um[g.points_um.len() - 1]] {
                            let _ = writeln!(
                                out,
                                r#"<circle class="mrr-halo" cx="{}" cy="{}" r="{}"/>"#,
                                fixed(mx, 2),
                                fixed(my, 2),
                                fixed(g.mrr_keepout_um, 2),
                            );
                        }
                        for &(cx, cy) in &g.crossing_points_um {
                            crossings.insert((cx.to_bits(), cy.to_bits()));
                        }
                    }
                    _ => {}
                }
            }
            for (x, y) in crossings {
                let _ = writeln!(
                    out,
                    r#"<circle class="crossing" cx="{}" cy="{}" r="5"/>"#,
                    fixed(f64::from_bits(x), 2),
                    fixed(f64::from_bits(y), 2),
                );
            }
            out.push_str("</g>\n");
        }
        let legend_y = bottom + 45.0;
        let _ = writeln!(
            out,
            r#"<g transform="translate(40 {})" font-size="14">"#,
            fixed(legend_y, 1)
        );
        for (i, (color, text)) in [
            ("#1d4ed8", "SyncWire (M5/M6)"),
            ("#f59e0b", "3D HybridBond / TSV KOZ"),
            ("#7c3aed", "SerDes (Diff Pair)"),
            ("#0f766e", "OpticalWdm (Waveguide)"),
            ("#be185d", "MRR Halo"),
        ]
        .iter()
        .enumerate()
        {
            let x = i * 215;
            let _ = writeln!(
                out,
                r#"<rect x="{x}" y="-11" width="20" height="12" fill="{color}"/><text x="{}">{text}</text>"#,
                x + 28
            );
        }
        out.push_str("</g>\n</svg>\n");
        out
    }
}
