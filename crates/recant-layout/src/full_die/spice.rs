#![doc = "One independent multi-phase subcircuit per island, with an explicit return pin."]

use super::{FullDie, Schedule};
use crate::clock_tree::CLOCK_TREE_PROVENANCE;
use std::fmt::Write;

impl FullDie {
    /// Emit an includable subcircuit library. Node zero of each phase maps
    /// to its input pin. All other nets are scoped by phase and island.
    pub fn spice(&self, schedule: Schedule) -> String {
        self.clock_spice(schedule, |i| format!("die_{schedule:?}_i{i}"))
    }

    pub(crate) fn clock_spice(
        &self,
        schedule: Schedule,
        name_for: impl Fn(usize) -> String,
    ) -> String {
        let mut out = format!(
            "* {CLOCK_TREE_PROVENANCE} analytical sheet resistance and fringe capacitance\n* {schedule:?} distributed RC, ohms and farads, islands in floorplan order\n"
        );
        for (i, clock) in self.clocks.iter().enumerate() {
            let name = name_for(i);
            let _ = write!(out, ".subckt {name}");
            for p in &clock.phases {
                let _ = write!(out, " {}", p.name);
            }
            out.push_str(" vss\n");
            for (p, metrics) in clock.phases.iter().zip(&clock.extraction(schedule).phases) {
                let pin = &p.name;
                let node = |id| {
                    if id == 0 {
                        pin.clone()
                    } else {
                        format!("{pin}_n{id}")
                    }
                };
                for (k, e) in p.segments.iter().enumerate() {
                    let (a, b) = (node(e.from), node(e.to));
                    let _ = writeln!(out, "R{pin}_{k} {a} {b} {:e}", e.r_ohm);
                    if e.half_c_ff > 0. {
                        let c = e.half_c_ff * 1e-15;
                        let _ = writeln!(out, "C{pin}_{k}a {a} vss {c:e}");
                        let _ = writeln!(out, "C{pin}_{k}b {b} vss {c:e}");
                    }
                }
                for (k, &id) in p.taps.iter().enumerate() {
                    let _ = writeln!(
                        out,
                        "C{pin}_tap{k} {} vss {:e}",
                        node(id),
                        metrics.tap_ff * 1e-15
                    );
                }
            }
            let _ = writeln!(out, ".ends {name}\n");
        }
        out
    }
}
