#![doc = "Deterministic reports from a checked, immutable assembly."]

use std::fmt::Write;

use super::{FullDie, Schedule};
use crate::clock_tree::CLOCK_TREE_PROVENANCE;
use crate::island_floorplan_report::{cell, json as floorplan_json, quote};

fn number(n: f64) -> String {
    if n == 0.0 {
        "0.0".into()
    } else {
        n.to_string()
    }
}

fn metric(n: f64) -> String {
    if n == 0.0 {
        number(n)
    } else if n < 1e-6 {
        format!("{n:.6e}")
    } else {
        format!("{n:.6}")
    }
}

impl FullDie {
    pub(super) fn link_count_label(&self) -> String {
        match self.routing.links.len() {
            1 => "1 WDM link".into(),
            n => format!("{n} WDM links"),
        }
    }

    /// Strict JSON with the original floorplan, WDM paths and loss model
    /// embedded alongside the two assignments on the same geometry.
    /// The floorplan clock summaries use the nominal 10 fF tap. The
    /// schedule-specific verdicts and parasitics are under `clocks`.
    pub fn json(&self) -> String {
        let r = self.clearances;
        let mut out = format!(
            concat!(
                r#"{{"schema":"recant.layout.full_die.v1","provenance":{},"co_drc":"pass","#,
                r#""mrr_keepout_um":{},"coupler_keepout_um":{},"thermal_keepout_um":{},"#,
                r#""worst_loss_db":{},"floorplan":{},"clocks":["#
            ),
            quote(CLOCK_TREE_PROVENANCE),
            number(r.mrr_keepout_um),
            number(r.coupler_keepout_um),
            number(r.thermal_keepout_um),
            number(self.worst_loss_db()),
            floorplan_json(&self.name, &self.floorplan, &self.routing),
        );
        for (i, (site, clock)) in self.floorplan.islands.iter().zip(&self.clocks).enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"island":{},"hotspots_um":["#,
                quote(&site.spec.name)
            );
            for (j, hot) in clock.hotspots_um.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "[{},{},{},{}]",
                    number(hot.x0),
                    number(hot.y0),
                    number(hot.x1),
                    number(hot.y1)
                );
            }
            out.push(']');
            for schedule in Schedule::BOTH {
                let e = clock.extraction(schedule);
                let _ = write!(
                    out,
                    r#","{schedule:?}":{{"timing":"{}","variance_ff2":{},"skew_ps":{},"worst_elmore_ps":{},"phases":["#,
                    e.timing.as_str(),
                    number(e.variance_ff2),
                    number(e.skew_ps),
                    number(e.worst_elmore_ps)
                );
                for (j, (p, m)) in clock.phases.iter().zip(&e.phases).enumerate() {
                    if j > 0 {
                        out.push(',');
                    }
                    let _ = write!(
                        out,
                        concat!(
                            r#"{{"name":{},"segments":{},"taps":{},"tap_ff":{},"r_ohm":{},"#,
                            r#""wire_ff":{},"effective_ff":{},"elmore_ps":{}}}"#
                        ),
                        quote(&p.name),
                        p.segments.len(),
                        p.taps.len(),
                        number(m.tap_ff),
                        number(m.r_ohm),
                        number(m.wire_ff),
                        number(m.effective_ff),
                        number(m.elmore_ps)
                    );
                }
                out.push_str("]}");
            }
            out.push('}');
        }
        out.push_str("]}");
        out
    }

    /// Escaped Markdown comparison tables, with skew confined to each
    /// island because unrelated clock domains have no common phase origin.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# Full-die signoff · {}\n\n{CLOCK_TREE_PROVENANCE} · Co-DRC pass · {} × {} µm · {} · worst loss {:.6} dB\n\n",
            cell(&self.name),
            self.floorplan.width_um,
            self.floorplan.height_um,
            self.link_count_label(),
            self.worst_loss_db()
        );
        let r = self.clearances;
        let _ = writeln!(
            out,
            "MRR radius {} µm · coupler half-width {} µm · thermal clearance {} µm · bend radius {} µm\n",
            r.mrr_keepout_um,
            r.coupler_keepout_um,
            r.thermal_keepout_um,
            self.floorplan.rules.min_bend_radius_um
        );
        out.push_str("Both schedules use the same routed wires and vias. Tap loads are per leaf. Variance and skew are measured within each island.\n\n");
        out.push_str("| Island | Phases | Schedule | Variance (fF²) | Skew (ps) | Worst Elmore (ps) | Timing |\n|---|---:|---|---:|---:|---:|---|\n");
        for (site, clock) in self.floorplan.islands.iter().zip(&self.clocks) {
            for schedule in Schedule::BOTH {
                let e = clock.extraction(schedule);
                let _ = writeln!(
                    out,
                    "| {} | {} | {schedule:?} | {} | {} | {:.6} | {} |",
                    cell(&site.spec.name),
                    clock.phases.len(),
                    metric(e.variance_ff2),
                    metric(e.skew_ps),
                    e.worst_elmore_ps,
                    e.timing.as_str()
                );
            }
        }
        out.push_str("\n## Phase networks\n\n| Island | Schedule | Phase | R (Ω) | Wire (fF) | Tap (fF) | Total (fF) | Elmore (ps) |\n|---|---|---|---:|---:|---:|---:|---:|\n");
        for (site, clock) in self.floorplan.islands.iter().zip(&self.clocks) {
            for schedule in Schedule::BOTH {
                for (p, m) in clock.phases.iter().zip(&clock.extraction(schedule).phases) {
                    let _ = writeln!(
                        out,
                        "| {} | {schedule:?} | {} | {:.6} | {:.6} | {} | {:.6} | {:.6} |",
                        cell(&site.spec.name),
                        p.name,
                        m.r_ohm,
                        m.wire_ff,
                        number(m.tap_ff),
                        m.effective_ff,
                        m.elmore_ps
                    );
                }
            }
        }
        out.push_str("\n## Optical links\n\n| Link | Length (µm) | Bends | Crossings | Loss (dB) |\n|---|---:|---:|---:|---:|\n");
        for g in &self.routing.links {
            let m = g.metrics;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {:.6} |",
                cell(&g.link.name),
                m.length_um,
                m.bends,
                m.crossings,
                m.loss_db
            );
        }
        out
    }
}

#[cfg(test)]
#[test]
fn signed_zero_is_canonical() {
    assert_eq!(number(-0.0), "0.0");
    assert_eq!(number(0.0), "0.0");
}
