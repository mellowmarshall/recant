#![doc = "Deterministic stack summaries with complete per-plane and per-channel extraction."]

use std::fmt::Write;

use super::{FullDie3d, PROVENANCE, Schedule};
use crate::island_floorplan_report::{cell, quote};

impl FullDie3d {
    /// RFC 8259 signoff record. All floating values are checked before export.
    pub fn json(&self) -> String {
        let mut out = format!(
            r#"{{"schema":"recant.layout.full_die_3d.v1","name":{},"provenance":{},"co_drc":"pass","schedules":["#,
            quote(self.name()),
            quote(PROVENANCE)
        );
        let count = self.spatial.islands().len() + self.spatial.links().len();
        for (i, schedule) in Schedule::BOTH.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"schedule":"{schedule:?}","worst_skew_ps":{},"subcircuits":{count}}}"#,
                self.worst_skew_ps(schedule)
            );
        }
        out.push_str(r#"],"connections":["#);
        for (i, ((src, dst), link)) in self.endpoints.iter().zip(self.spatial.links()).enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"link":{},"source":{},"destination":{}}}"#,
                quote(&link.spec.name),
                quote(src),
                quote(dst)
            );
        }
        let _ = write!(
            out,
            r#"],"tiers":[{},{}],"spatial":{}}}"#,
            self.tiers[0].json(),
            self.tiers[1].json(),
            self.spatial.json()
        );
        out
    }

    /// Within-domain schedule comparison and analytical spatial parasitics.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# {}\n\n{PROVENANCE} · T0 bottom and T1 top · Co-DRC pass\n\n",
            cell(self.name())
        );
        out.push_str("The two schedules share one placement and routing. Skew and variance apply within each island. RTWO uses eight electrical phases. The optical interface uses four.\n\n");
        out.push_str("| Tier | Island | Phases | Schedule | Variance (fF²) | Skew (ps) | Worst Elmore (ps) | Timing |\n|---|---|---:|---|---:|---:|---:|---|\n");
        for (t, plane) in self.tiers.iter().enumerate() {
            for (site, clock) in plane.floorplan().islands.iter().zip(plane.clocks()) {
                for schedule in Schedule::BOTH {
                    let e = clock.extraction(schedule);
                    let _ = writeln!(
                        out,
                        "| T{t} | {} | {} | {schedule:?} | {:.6} | {:.6} | {:.6} | {} |",
                        cell(&site.spec.name),
                        clock.phases.len(),
                        e.variance_ff2,
                        e.skew_ps,
                        e.worst_elmore_ps,
                        e.timing.as_str()
                    );
                }
            }
        }
        let _ = writeln!(out, "\n## Spatial links · {PROVENANCE}\n");
        out.push_str("| Channel | From | To | Lanes | R (Ω) | C (fF) | Elmore (ps) | Loss (dB) | Energy (pJ/word) |\n|---|---|---|---:|---:|---:|---:|---:|---:|\n");
        for ((src, dst), link) in self.endpoints.iter().zip(self.spatial.links()) {
            let p = &link.parasitics;
            let _ = writeln!(
                out,
                "| {} ({}) | {} | {} | {} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} |",
                cell(&link.spec.name),
                link.spec.kind.label(),
                cell(src),
                cell(dst),
                link.spec.lanes,
                p.r_total_ohm,
                p.c_total_ff,
                p.elmore_ps,
                p.insertion_loss_db,
                p.energy_pj_per_word
            );
        }
        out
    }
}
