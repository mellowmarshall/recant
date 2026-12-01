//! CV32E40P's (Baseline B) gate-level steps: every workload of the flow
//! on each of the core's images ([`Core::images`]: B-simd and B-scalar),
//! as full runs on the post-route netlist with the post-route SDF delays
//! (the timed run of [`crate::flow::GATE_RUNS`]; no zero-delay run), in
//! the OBI testbench of [`crate::sim_obi`], each followed at once by
//! OpenSTA's power report on its VCD ([`Flow::power_of`], which deletes
//! the VCD). Icarus runs the timed netlist at 12 to 25 cycles a second
//! and writes about 150 KB of VCD a cycle, so the longest runs (`qcnn`
//! on B-scalar: 0.95 million cycles) take most of a day and over 100 GB
//! of VCD each; deleting each VCD as soon as its run is analysed, and
//! starting the longest runs first, bounds the disk held at once by the
//! [`Flow::jobs`] runs in flight (#1033).
//!
//! The runs are in `C/D/I/W` ([`Flow::gate_dir_b`]), with `gate_sdf.log`
//! and, until its power analysis has read it, `gate_sdf.vcd`; the power
//! analysis writes `power/sdf/`. The `power` step analyses a VCD left
//! by an interrupted run, and checks every other run's analysis.
//!
//! [`Core::images`]: crate::core::Core::images

use crate::core::Image;
use crate::design::Gating;
use crate::flow::{Flow, each, mkdir, run, write};
use crate::{mix, pnr, sdf, sim, sim_obi, suite};
use std::cmp::Reverse;
use std::path::PathBuf;

/// The gate-level run's name (the timed one of [`crate::flow::GATE_RUNS`]).
pub const RUN: &str = "sdf";

impl Flow {
    /// The directory of workload `w`'s gate-level run of `image` on
    /// design `g`.
    pub fn gate_dir_b(&self, g: Gating, image: Image, w: usize) -> PathBuf {
        self.root()
            .join(g.name())
            .join(image.dir)
            .join(suite::NAMES[w])
    }

    /// The log of workload `w`'s gate-level run of `image` on design `g`.
    pub fn gate_log_b(&self, g: Gating, image: Image, w: usize) -> PathBuf {
        self.gate_dir_b(g, image, w).join(format!("gate_{RUN}.log"))
    }

    /// The (image, workload) runs of the flow, the longest RTL run (the
    /// `rtl` step's log) first.
    pub fn runs_b(&self) -> Result<Vec<(Image, usize)>, String> {
        let mut out = Vec::new();
        for &image in self.core.images() {
            for &w in &self.workloads {
                let log = self.rtl_log_of(image, w);
                let text = std::fs::read_to_string(&log)
                    .map_err(|e| format!("{}: {e} (run the rtl step first)", log.display()))?;
                let r = sim::SimRun::parse(&text).map_err(|e| format!("{}: {e}", log.display()))?;
                out.push((r.cycles, image, w));
            }
        }
        out.sort_by_key(|&(cycles, ..)| Reverse(cycles));
        Ok(out.into_iter().map(|(_, image, w)| (image, w)).collect())
    }

    /// The `gate` step: compile the testbench on design `g`'s netlist with
    /// its SDF once per image, then run every workload of both images,
    /// each followed by its power analysis.
    pub(crate) fn gate_b(&self, g: Gating) -> Result<(), String> {
        let runs = self.runs_b()?;
        let dir = mkdir(&self.design_dir(g, "gate"))?;
        let pnr = self.design_dir(g, "pnr");
        write(&dir.join("tb.v"), &sim_obi::testbench())?;
        let text = std::fs::read_to_string(pnr.join(pnr::files::SDF))
            .map_err(|e| format!("{}: {e}", pnr.join(pnr::files::SDF).display()))?;
        let (icarus, edits) = sdf::for_icarus(&text);
        write(&dir.join(sdf::ICARUS), &icarus)?;
        write(&dir.join(sdf::EDITS), &format!("{edits:?}\n"))?;
        let mut sources = vec![pnr.join(pnr::files::NETLIST)];
        sources.extend(self.cell_models(&dir)?);
        let key = crate::provenance::PowerInputs::of(self, g).netlist_key()?;
        let design = crate::activity::Design::read(self, g)?;
        for &image in self.core.images() {
            let mut c = self.tools.iverilog();
            let vvp = format!("gate_{}.vvp", image.dir);
            c.args(["-g2012", "-gspecify", "-ginterconnect", "-o", &vvp]);
            let defines = sim::base_defines(&self.image_hex(image), mix::SIM_MAX_CYCLES)
                .into_iter()
                .chain([
                    crate::provenance::define(key),
                    format!("VCD=\"gate_{RUN}.vcd\""),
                    format!("SDF=\"{}\"", dir.join(sdf::ICARUS).display()),
                ]);
            for d in defines {
                c.arg(format!("-D{d}"));
            }
            c.arg(dir.join("tb.v")).args(&sources).current_dir(&dir);
            run(c, &dir.join(format!("{vvp}.iverilog.log")))?;
        }
        // a new log must not sit beside the power analysis of an old one
        for &(image, w) in &runs {
            let old = self.gate_dir_b(g, image, w).join("power").join(RUN);
            if old.exists() {
                std::fs::remove_dir_all(&old).map_err(|e| format!("{}: {e}", old.display()))?;
            }
        }
        each(self.jobs, &runs, &|&(image, w)| {
            let out = mkdir(&self.gate_dir_b(g, image, w))?;
            let log = self.gate_log_b(g, image, w);
            let mut c = self.tools.vvp();
            c.arg("-n")
                .arg(dir.join(format!("gate_{}.vvp", image.dir)))
                .arg(format!("+workload={w}"))
                .current_dir(&out);
            run(c, &log)?;
            let text = std::fs::read_to_string(&log).map_err(|e| e.to_string())?;
            sim::SimRun::parse(&text).map_err(|e| format!("{}: {e}", log.display()))?;
            self.power_of(
                &design,
                (&log, &out.join(format!("gate_{RUN}.vcd"))),
                &out.join("power").join(RUN),
            )
        })
    }

    /// The `power` step: OpenSTA's power report on the VCD of every run
    /// that still has one, and every other run's analysis checked.
    pub(crate) fn power_b(&self, g: Gating) -> Result<(), String> {
        let d = crate::activity::Design::read(self, g)?;
        each(self.jobs, &self.runs_b()?, &|&(image, w)| {
            let run = self.gate_dir_b(g, image, w);
            self.power_of(
                &d,
                (
                    &self.gate_log_b(g, image, w),
                    &run.join(format!("gate_{RUN}.vcd")),
                ),
                &run.join("power").join(RUN),
            )
        })
    }
}
