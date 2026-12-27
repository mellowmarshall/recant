#![doc = "Standalone overlay. Geometry uses a single southwest-origin micrometre transform."]

use super::{FullDie, UmRect};
use crate::clock_tree::CLOCK_TREE_PROVENANCE;
use crate::island_floorplan::Point;
use crate::island_floorplan_svg::label;
use std::fmt::Write;

fn rect(out: &mut String, class: &str, r: UmRect) {
    let _ = writeln!(
        out,
        r#"<rect class="{class}" x="{}" y="{}" width="{}" height="{}"/>"#,
        r.x0,
        r.y0,
        r.x1 - r.x0,
        r.y1 - r.y0
    );
}

fn path(points: &[Point], r: i64) -> String {
    let (x, y) = points[0];
    let mut d = format!("M{x} {y}");
    for turn in points.windows(3) {
        let (x, y) = turn[1];
        let direction = |(a, b): Point| ((a - x).signum(), (b - y).signum());
        let (u, v) = direction(turn[0]);
        let (s, t) = direction(turn[2]);
        let sweep = u8::from(v * s - u * t > 0);
        let _ = write!(
            d,
            " L{} {} A{r} {r} 0 0 {sweep} {} {}",
            x + r * u,
            y + r * v,
            x + r * s,
            y + r * t
        );
    }
    let (x, y) = points[points.len() - 1];
    let _ = write!(d, " L{x} {y}");
    d
}

impl FullDie {
    pub(crate) fn draw_clock_islands(&self, out: &mut String) {
        let f = &self.floorplan;
        for (site, clock) in f.islands.iter().zip(&self.clocks) {
            for (class, r) in [("guard", site.keepout()), ("core", site.core)] {
                let _ = writeln!(
                    out,
                    r#"<rect class="{class}" x="{}" y="{}" width="{}" height="{}"/>"#,
                    r.x0,
                    r.y0,
                    r.w(),
                    r.h()
                );
            }
            for &hot in &clock.hotspots_um {
                rect(out, "hotspot", hot);
            }
            for phase in &clock.phases {
                let _ = writeln!(
                    out,
                    r#"<g class="clock"><title>{} · {}</title>"#,
                    label(&site.spec.name),
                    phase.name
                );
                for m in &phase.metal {
                    rect(out, m.layer, m.bounds);
                }
                for &id in &phase.taps {
                    let (x, y) = phase.nodes_um[id];
                    let _ = writeln!(out, r#"<circle cx="{x}" cy="{y}" r="2"/>"#);
                }
                out.push_str("</g>\n");
            }
            let x = (site.core.x0 + site.core.x1) as f64 * 0.5;
            let y = site.core.y1 as f64 - site.core.h() as f64 * 0.14;
            let chars = site.spec.name.chars().count() + 5;
            let size =
                (site.core.w() as f64 / chars.max(10) as f64).min(site.core.h() as f64 / 10.);
            let _ = writeln!(
                out,
                r#"<text transform="translate({x} {y}) scale(1 -1)" text-anchor="middle" font-size="{size}" font-weight="bold">{} · {}φ</text>"#,
                label(&site.spec.name),
                clock.phases.len()
            );
        }
    }

    /// Emit all metal layers, optical routes, coupler squares, microring
    /// halos and hot regions. Thin metal gets a visible outline at die scale.
    pub fn svg(&self) -> String {
        let f = &self.floorplan;
        let (w, h) = (f.width_um, f.height_um);
        let scale = (1120. / w as f64).min(780. / h as f64);
        let left = (1200. - scale * w as f64) / 2.;
        let bottom = 105. + scale * h as f64;
        let height = bottom + 85.;
        let title = label(&self.name);
        let mut out = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="{height}" viewBox="0 0 1200 {height}">
<title>{title} · Full-die signoff</title>
<style>
text {{ font-family: sans-serif; fill: #142f44 }}
.die {{ fill: #f8fafc; stroke: #8299ae }}
.guard {{ fill: #fff4d8; stroke: #b48940; stroke-dasharray: 5 4 }}
.core {{ fill: #e3eff9; stroke: #6a89a8 }}
.hotspot {{ fill: #f7b997; fill-opacity: .6 }}
.clock {{ fill: #20449c; stroke: #20449c; stroke-width: 1.3 }}
.wdm {{ fill: none; stroke: #00796a; stroke-width: 3 }}
.mrr {{ fill: #c3296c; fill-opacity: .08; stroke: #c3296c; stroke-dasharray: 3 2 }}
.coupler {{ fill: none; stroke: #72399e }}
</style>
<rect width="100%" height="100%" fill="white"/>
<text x="40" y="44" font-size="26" font-weight="bold">{title}</text>
<text x="1160" y="44" text-anchor="end" font-size="16">{CLOCK_TREE_PROVENANCE}</text>
<text x="40" y="76" font-size="16">{w} × {h} µm · {} islands · {} · worst loss {:.4} dB · Co-DRC pass</text>
<g transform="translate({left} {bottom}) scale({scale} -{scale})">
<rect class="die" width="{w}" height="{h}"/>
"##,
            f.islands.len(),
            self.link_count_label(),
            self.worst_loss_db()
        );
        self.draw_clock_islands(&mut out);
        for g in &self.routing.links {
            let d = path(&g.points, f.rules.min_bend_radius_um);
            let _ = writeln!(
                out,
                r#"<path class="wdm" d="{d}"><title>{} · {:.4} dB</title></path>"#,
                label(&g.link.name),
                g.metrics.loss_db
            );
        }
        for &(x, y) in &self.routing.crossings {
            let _ = writeln!(
                out,
                r##"<circle class="crossing" cx="{x}" cy="{y}" r="4" fill="white" stroke="#00796a"/>"##
            );
        }
        for site in &f.islands {
            for port in &site.spec.ports {
                let (x, y) = port.position(site.core);
                let half = self.clearances.coupler_keepout_um;
                let _ = writeln!(
                    out,
                    r#"<circle class="mrr" cx="{x}" cy="{y}" r="{}"><title>{}</title></circle>"#,
                    self.clearances.mrr_keepout_um,
                    label(&port.name)
                );
                let _ = writeln!(
                    out,
                    r#"<rect class="coupler" x="{}" y="{}" width="{}" height="{}"/>"#,
                    x as f64 - half,
                    y as f64 - half,
                    2. * half,
                    2. * half
                );
            }
        }
        let _ = writeln!(
            out,
            r#"</g><g transform="translate(40 {})" font-size="16">"#,
            bottom + 45.
        );
        for (i, (color, text)) in [
            ("#20449c", "H-tree"),
            ("#00796a", "WDM"),
            ("#fff4d8", "Guard ring"),
            ("#f7b997", "Hotspot"),
            ("#c3296c", "MRR halo"),
            ("#72399e", "Coupler"),
        ]
        .iter()
        .enumerate()
        {
            let x = i * 190;
            let _ = writeln!(
                out,
                r#"<rect x="{x}" y="-12" width="24" height="12" fill="{color}"/><text x="{}">{text}</text>"#,
                x + 34
            );
        }
        out.push_str("</g></svg>\n");
        out
    }
}
