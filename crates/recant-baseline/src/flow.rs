//! The flow steps, each a tool run in its own directory under the work
//! directory (default `/data/Dev/recant/scratch/baseline/run`):
//!
//! | step | tool | output |
//! |---|---|---|
//! | `firmware` | cargo (riscv32im) | `fw/crc32.hex` |
//! | `synth` | yosys | `synth/synth.v` |
//! | `pnr` | OpenROAD | `pnr/final.{odb,v,spef,sdc,sdf}`, reports |
//! | `rtl` | Icarus | `sim/rtl.log` (retired instructions) |
//! | `gate` | Icarus | `sim/gate_sdf.{log,vcd}`, `sim/gate_zero.{log,vcd}` |
//! | `power` | OpenROAD (OpenSTA) | `power/{sdf,zero}/power.rpt` |
//!
//! Gate-level simulation runs twice on the post-route netlist: with the
//! post-route SDF delays (the activity used for the energy numbers, which
//! includes glitches) and with zero delays (functional activity only).

use crate::tools::Tools;
use crate::{design, memory_map, pnr, sdf, sim, synth, workload};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The flow steps, in order.
pub const STEPS: [&str; 6] = ["firmware", "synth", "pnr", "rtl", "gate", "power"];

/// The two gate-level simulation variants: name and whether SDF delays
/// are annotated.
pub const GATE_RUNS: [(&str, bool); 2] = [("sdf", true), ("zero", false)];

/// Paths of one flow run.
#[derive(Clone, Debug)]
pub struct Flow {
    /// The tools.
    pub tools: Tools,
    /// The work directory.
    pub work: PathBuf,
}

/// The file a step's standard error goes to: `log` with `.err` appended.
pub fn err_log(log: &Path) -> PathBuf {
    let mut p = log.as_os_str().to_owned();
    p.push(".err");
    PathBuf::from(p)
}

/// Run `c` with its standard output in `log` and its standard error in
/// [`err_log`], kept apart so that tool messages cannot split result lines.
fn run(mut c: Command, log: &Path) -> Result<(), String> {
    let create = |p: &Path| std::fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()));
    let out = create(log)?;
    let err = create(&err_log(log))?;
    let status = c
        .stdout(out)
        .stderr(err)
        .status()
        .map_err(|e| format!("{:?}: {e}", c.get_program()))?;
    if !status.success() {
        return Err(format!(
            "{:?} failed ({status}); see {}",
            c.get_program(),
            log.display()
        ));
    }
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn mkdir(path: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

impl Flow {
    /// Directory `name` of the work directory.
    pub fn dir(&self, name: &str) -> PathBuf {
        self.work.join(name)
    }

    /// The unpacked Liberty files (TT, RVT); the last one is the flop library.
    pub fn libs(&self) -> Vec<PathBuf> {
        design::LIBS
            .iter()
            .map(|l| self.dir("lib").join(l.trim_end_matches(".gz")))
            .collect()
    }

    /// Run one step.
    pub fn step(&self, name: &str) -> Result<(), String> {
        match name {
            "firmware" => self.firmware(),
            "synth" => self.synth(),
            "pnr" => self.pnr(),
            "rtl" => self.rtl(),
            "gate" => GATE_RUNS.iter().try_for_each(|&(n, sdf)| self.gate(n, sdf)),
            "power" => GATE_RUNS.iter().try_for_each(|&(n, _)| self.power(n)),
            s => Err(format!("unknown step {s:?}; steps: {}", STEPS.join(" "))),
        }
    }

    fn firmware(&self) -> Result<(), String> {
        let fw = mkdir(&self.dir("fw"))?;
        workload::build(&fw.join("target"), &fw.join("crc32.hex")).map(|_| ())
    }

    fn unpack_libs(&self) -> Result<(), String> {
        mkdir(&self.dir("lib"))?;
        for (name, out) in design::LIBS.iter().zip(self.libs()) {
            let src = self.tools.platform().join("lib/NLDM").join(name);
            if name.ends_with(".gz") {
                let mut c = Command::new("gzip");
                c.arg("-dc").arg(&src);
                let o = c.output().map_err(|e| format!("gzip: {e}"))?;
                if !o.status.success() {
                    return Err(format!("gzip -dc {} failed", src.display()));
                }
                std::fs::write(&out, o.stdout).map_err(|e| format!("{}: {e}", out.display()))?;
            } else {
                std::fs::copy(&src, &out).map_err(|e| format!("{}: {e}", src.display()))?;
            }
        }
        Ok(())
    }

    fn synth(&self) -> Result<(), String> {
        self.unpack_libs()?;
        let dir = mkdir(&self.dir("synth"))?;
        let libs = self.libs();
        let refs: Vec<&Path> = libs.iter().map(PathBuf::as_path).collect();
        let script = synth::script(
            &self.tools.picorv32(),
            &refs,
            refs[refs.len() - 1],
            &dir.join("synth.v"),
            &dir.join("stat.txt"),
        );
        write(&dir.join("synth.ys"), &script)?;
        let mut c = self.tools.yosys();
        c.arg("-q")
            .arg("-l")
            .arg(dir.join("synth.log"))
            .arg(dir.join("synth.ys"));
        run(c, &dir.join("yosys.out"))
    }

    fn pnr(&self) -> Result<(), String> {
        let dir = mkdir(&self.dir("pnr"))?;
        let libs = self.libs();
        let refs: Vec<&Path> = libs.iter().map(PathBuf::as_path).collect();
        write(
            &dir.join("pnr.tcl"),
            &pnr::script(&self.tools.platform(), &refs, &self.dir("synth/synth.v")),
        )?;
        let mut c = self.tools.openroad();
        c.arg("pnr.tcl").current_dir(&dir);
        run(c, &dir.join(pnr::files::LOG))
    }

    fn testbench(&self) -> Result<PathBuf, String> {
        let dir = mkdir(&self.dir("sim"))?;
        write(&dir.join("tb.v"), sim::TESTBENCH)?;
        Ok(dir)
    }

    fn iverilog(
        &self,
        dir: &Path,
        vvp: &str,
        defines: &[String],
        sources: &[PathBuf],
        extra: &[&str],
    ) -> Command {
        let mut c = self.tools.iverilog();
        c.args(["-g2012", "-o", vvp]).args(extra);
        let words = (memory_map::MEMORY_BYTES / 4).to_string();
        let image = format!("\"{}\"", self.dir("fw/crc32.hex").display());
        let in_delay = (design::IO_DELAY * f64::from(design::PERIOD_PS)).round();
        let base = [
            format!("PERIOD={}", design::PERIOD_PS),
            format!("IN_DELAY={in_delay}"),
            format!("WORDS={words}"),
            format!("RESULT=32'h{:08x}", memory_map::RESULT),
            format!("RESULT_WORDS={}", memory_map::RESULT_WORDS),
            format!("DONE=32'h{:08x}", memory_map::DONE),
            format!("IMAGE={image}"),
        ];
        for d in base.iter().chain(defines) {
            c.arg(format!("-D{d}"));
        }
        c.arg(dir.join("tb.v")).args(sources).current_dir(dir);
        c
    }

    fn simulate(&self, dir: &Path, compile: Command, vvp: &str, log: &str) -> Result<(), String> {
        run(compile, &dir.join(format!("{vvp}.iverilog.log")))?;
        let mut c = self.tools.vvp();
        c.arg("-n").arg(vvp).current_dir(dir);
        run(c, &dir.join(log))?;
        let text = std::fs::read_to_string(dir.join(log)).map_err(|e| e.to_string())?;
        sim::SimRun::parse(&text).map(|_| ())
    }

    fn rtl(&self) -> Result<(), String> {
        let dir = self.testbench()?;
        let params: Vec<String> = design::CORE_PARAMS
            .iter()
            .map(|(k, v)| format!(".{k}({v})"))
            .collect();
        let defines = [
            format!("PARAMS=#({})", params.join(",")),
            "RISCV_FORMAL".to_string(),
        ];
        let c = self.iverilog(&dir, "rtl.vvp", &defines, &[self.tools.picorv32()], &[]);
        self.simulate(&dir, c, "rtl.vvp", "rtl.log")
    }

    /// The cell models with a 1 ps time precision (they declare 10 ps,
    /// which would round the SDF delays to 10 ps steps).
    fn cell_models(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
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

    fn gate(&self, name: &str, with_sdf: bool) -> Result<(), String> {
        let dir = self.testbench()?;
        let pnr = self.dir("pnr");
        let mut sources = vec![pnr.join(pnr::files::NETLIST)];
        sources.extend(self.cell_models(&dir)?);
        let mut defines = vec!["PARAMS=".to_string(), format!("VCD=\"gate_{name}.vcd\"")];
        let mut extra: Vec<&str> = Vec::new();
        if with_sdf {
            let text =
                std::fs::read_to_string(pnr.join(pnr::files::SDF)).map_err(|e| e.to_string())?;
            let (icarus, edits) = sdf::for_icarus(&text);
            write(&dir.join("final_icarus.sdf"), &icarus)?;
            write(&dir.join("final_icarus.sdf.edits"), &format!("{edits:?}\n"))?;
            defines.push("SDF=\"final_icarus.sdf\"".to_string());
            extra.extend(["-gspecify", "-ginterconnect"]);
        }
        let vvp = format!("gate_{name}.vvp");
        let c = self.iverilog(&dir, &vvp, &defines, &sources, &extra);
        self.simulate(&dir, c, &vvp, &format!("gate_{name}.log"))
    }

    fn power(&self, name: &str) -> Result<(), String> {
        let dir = mkdir(&self.dir("power").join(name))?;
        let libs = self.libs();
        let refs: Vec<&Path> = libs.iter().map(PathBuf::as_path).collect();
        let vcd = self.dir("sim").join(format!("gate_{name}.vcd"));
        write(
            &dir.join("power.tcl"),
            &pnr::power_script(&self.dir("pnr"), &refs, &vcd, &dir),
        )?;
        let mut c = self.tools.openroad();
        c.arg("power.tcl").current_dir(&dir);
        run(c, &dir.join("power.log"))
    }
}
