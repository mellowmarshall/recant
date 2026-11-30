//! The simulation steps of [`Flow`]: the RTL runs of every core, and
//! PicoRV32's gate-level runs on each post-route netlist (with the SDF
//! delays and with zero delays).
//!
//! PicoRV32's RTL runs its Verilog source in the testbench of
//! [`crate::sim`]. CV32E40P's RTL is SystemVerilog, which Icarus does not
//! read: yosys-slang elaborates it with the wrapper into one flat Verilog
//! module (`rtl/elab.v`, [`sim_obi::elab_script`]), which runs in the OBI
//! testbench of [`sim_obi`] with the ASAP7 clock-gating cell's model. It
//! runs each of the core's images ([`Core::images`]), each in its own RTL
//! directory ([`Flow::rtl_dir`]): B-simd, then B-scalar.

use crate::core::Core;
use crate::design::Gating;
use crate::flow::{Flow, each, mkdir, run, write};
use crate::{mix, pnr, sdf, sim, sim_obi, suite};
use std::path::{Path, PathBuf};
use std::process::Command;

impl Flow {
    /// The `rtl` step for the flow's core.
    pub(crate) fn rtl(&self) -> Result<(), String> {
        match self.core {
            Core::PicoRV32 => self.rtl_picorv32(),
            Core::Cv32e40p => self.rtl_cv32e40p(),
        }
    }

    /// CV32E40P's RTL: elaborate (yosys-slang), compile once with each
    /// image's defines, and run every workload on each image.
    fn rtl_cv32e40p(&self) -> Result<(), String> {
        self.unpack_libs()?;
        let dir = mkdir(&self.dir("rtl"))?;
        let wrapper = dir.join("cv32_wrap.sv");
        write(&wrapper, &crate::cv32_wrap::wrapper())?;
        let libs = self.libs();
        let seq = libs.last().ok_or("no Liberty files")?;
        let elab = dir.join("elab.v");
        write(
            &dir.join("elab.ys"),
            &sim_obi::elab_script(&self.rtl_source(&wrapper), seq, &elab),
        )?;
        let mut c = self.tools.yosys();
        c.arg("-q")
            .arg("-l")
            .arg(dir.join("elab.log"))
            .arg(dir.join("elab.ys"));
        run(c, &dir.join("elab.out"))?;
        write(&dir.join("tb.v"), &sim_obi::testbench())?;
        let mut sources = vec![elab];
        sources.extend(self.cell_models(&dir)?);
        for &image in self.core.images() {
            let vvp = format!("rtl_{}.vvp", image.dir);
            let mut c = self.tools.iverilog();
            c.args(["-g2012", "-o", &vvp]);
            for d in sim::base_defines(&self.image_hex(image), mix::SIM_MAX_CYCLES) {
                c.arg(format!("-D{d}"));
            }
            c.arg(dir.join("tb.v")).args(&sources).current_dir(&dir);
            let rtl_dir = |w| self.rtl_dir(image).join(suite::NAMES[w]);
            self.simulate(
                &dir,
                c,
                &vvp,
                (&self.workloads, &rtl_dir),
                ("rtl.log", &|_| Ok(Vec::new())),
            )?;
        }
        Ok(())
    }

    /// Write the testbench into `dir` (created).
    fn testbench(&self, dir: &Path) -> Result<PathBuf, String> {
        let dir = mkdir(dir)?;
        write(&dir.join("tb.v"), &sim::testbench())?;
        Ok(dir)
    }

    /// The compile of the testbench in `dir` with `sources`; the run fails
    /// after `max_cycles` cycles.
    pub(crate) fn iverilog(
        &self,
        dir: &Path,
        (vvp, max_cycles): (&str, u64),
        defines: &[String],
        sources: &[PathBuf],
        extra: &[&str],
    ) -> Command {
        let mut c = self.tools.iverilog();
        c.args(["-g2012", "-o", vvp]).args(extra);
        let base = sim::base_defines(&self.image_hex(self.core.images()[0]), max_cycles);
        for d in base.iter().chain(defines) {
            c.arg(format!("-D{d}"));
        }
        c.arg(dir.join("tb.v")).args(sources).current_dir(dir);
        c
    }

    /// Compile in `dir`, then run the compiled `vvp` once per workload of
    /// `workloads` ([`Flow::jobs`] at a time), each in `run_dir(w)` with
    /// its output in `log` there and the extra arguments `args(w)`.
    fn simulate(
        &self,
        dir: &Path,
        compile: Command,
        vvp: &str,
        (workloads, run_dir): (&[usize], &(dyn Fn(usize) -> PathBuf + Sync)),
        (log, args): (&str, &(dyn Fn(usize) -> Result<Vec<String>, String> + Sync)),
    ) -> Result<(), String> {
        run(compile, &dir.join(format!("{vvp}.iverilog.log")))?;
        each(self.jobs, workloads, &|&w| {
            let out = mkdir(&run_dir(w))?;
            let mut c = self.tools.vvp();
            c.arg("-n")
                .arg(dir.join(vvp))
                .arg(format!("+workload={w}"))
                .args(args(w)?)
                .current_dir(&out);
            run(c, &out.join(log))?;
            let text = std::fs::read_to_string(out.join(log)).map_err(|e| e.to_string())?;
            sim::SimRun::parse(&text).map_err(|e| format!("{}: {e}", out.join(log).display()))?;
            Ok(())
        })
    }

    /// PicoRV32's RTL run of its one image, with the checkpoints of the
    /// sampled workloads ([`crate::sample`]).
    fn rtl_picorv32(&self) -> Result<(), String> {
        let dir = self.testbench(&self.dir("rtl"))?;
        let defines = [
            sim::rtl_params(),
            "RISCV_FORMAL".to_string(),
            "CKPT".to_string(),
        ];
        let c = self.iverilog(
            &dir,
            ("rtl.vvp", mix::SIM_MAX_CYCLES),
            &defines,
            &[self.tools.picorv32()],
            &[],
        );
        let rtl_dir = |w| self.dir("rtl").join(suite::NAMES[w]);
        // the plans first: each reads the previous log, which its run replaces
        let mut args = Vec::new();
        for &w in &self.workloads {
            args.push((w, self.checkpoints(w)?));
        }
        let args_of = |w: usize| {
            Ok(args
                .iter()
                .find(|(x, _)| *x == w)
                .map(|(_, a)| a.clone())
                .unwrap_or_default())
        };
        self.simulate(
            &dir,
            c,
            "rtl.vvp",
            (&self.workloads, &rtl_dir),
            ("rtl.log", &args_of),
        )
    }

    /// The cell models with a 1 ps time precision (they declare 10 ps,
    /// which would round the SDF delays to 10 ps steps).
    pub(crate) fn cell_models(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        let cells = mkdir(&dir.join("cells"))?;
        let mut out = Vec::new();
        for src in self.tools.cell_models() {
            let text =
                std::fs::read_to_string(&src).map_err(|e| format!("{}: {e}", src.display()))?;
            let dst = cells.join(src.file_name().ok_or("cell model path")?);
            write(
                &dst,
                &text.replace("`timescale 1ns/10ps", "`timescale 1ns/1ps"),
            )?;
            out.push(dst);
        }
        Ok(out)
    }

    pub(crate) fn gate(
        &self,
        g: Gating,
        name: &str,
        with_sdf: bool,
        short: &[usize],
    ) -> Result<(), String> {
        let dir = self.testbench(&self.design_dir(g, "gate"))?;
        let pnr = self.design_dir(g, "pnr");
        let mut sources = vec![pnr.join(pnr::files::NETLIST)];
        sources.extend(self.cell_models(&dir)?);
        let mut defines = vec![
            "PARAMS=".to_string(),
            format!("VCD=\"gate_{name}.vcd\""),
            crate::provenance::define(crate::provenance::PowerInputs::of(self, g).netlist_key()?),
        ];
        let mut extra: Vec<&str> = Vec::new();
        if with_sdf {
            let text =
                std::fs::read_to_string(pnr.join(pnr::files::SDF)).map_err(|e| e.to_string())?;
            let (icarus, edits) = sdf::for_icarus(&text);
            write(&dir.join(sdf::ICARUS), &icarus)?;
            write(&dir.join(sdf::EDITS), &format!("{edits:?}\n"))?;
            defines.push(format!("SDF=\"{}\"", dir.join(sdf::ICARUS).display()));
            extra.extend(["-gspecify", "-ginterconnect"]);
        }
        let vvp = format!("gate_{name}.vvp");
        let c = self.iverilog(
            &dir,
            (&vvp, mix::SIM_MAX_CYCLES),
            &defines,
            &sources,
            &extra,
        );
        // a new log must not sit beside the power analysis of an old one
        for &w in short {
            let old = self.run_dir(g, w).join("power").join(name);
            if old.exists() {
                std::fs::remove_dir_all(&old).map_err(|e| format!("{}: {e}", old.display()))?;
            }
        }
        let run_dir = |w| self.run_dir(g, w);
        self.simulate(
            &dir,
            c,
            &vvp,
            (short, &run_dir),
            (&format!("gate_{name}.log"), &|_| Ok(Vec::new())),
        )
    }
}
