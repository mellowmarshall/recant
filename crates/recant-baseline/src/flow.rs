//! The flow steps, each a tool run in its own directory under the work
//! directory (default `/data/Dev/recant/scratch/baseline/run`). `D` is a
//! design option ([`design::DESIGNS`]: `ungated`, `gated`), `W` a workload
//! ([`suite::NAMES`]):
//!
//! | step | tool | runs | output |
//! |---|---|---|---|
//! | `firmware` | cargo (riscv32im) | once | `fw/image.hex` |
//! | `synth` | yosys | per D | `D/synth/synth.v` |
//! | `pnr` | OpenROAD | per D | `D/pnr/final.{odb,v,spef,sdc,sdf}`, reports |
//! | `rtl` | Icarus | per W | `rtl/W/rtl.log` (retired instructions by key) |
//! | `gate` | Icarus | per D and short W | `D/W/gate_{sdf,zero}.{log,vcd}` (the power step deletes the VCD) |
//! | `power` | OpenROAD (OpenSTA) | per D and short W | `D/W/power/{sdf,zero}/{power.rpt,toggles.txt}` |
//! | `windows` | Icarus, OpenSTA | per D, sampled W and window k | `D/W/window_k/window_{sdf,zero}.log`, `D/W/window_k/power/{sdf,zero}/` |
//!
//! One firmware image holds every workload; the testbench tells it which
//! one to run (`+workload=N`), so each simulation is compiled once (`rtl/`,
//! `D/gate/`) and run per workload. The RTL run does not depend on the
//! design option. Gate-level simulation runs twice on each post-route
//! netlist: with the post-route SDF delays (the activity used for the
//! energy numbers, which includes glitches) and with zero delays
//! (functional activity only). Only the short workloads run at gate level:
//! those whose RTL run took at most [`mix::GATE_MAX_CYCLES`] cycles
//! ([`Flow::gate_workloads`]). The others are sampled ([`crate::sample`]):
//! the `rtl` step takes their checkpoints (`rtl/W/ckptK.{mem,state}`, the
//! plan in `rtl/W/`[`PLAN`]), scheduled from the cycles of the workload's
//! previous RTL log in the work directory, and the `windows` step resumes
//! each on the netlist, timed and with zero delays ([`crate::windows`]);
//! with no previous log the `rtl` step must run twice. `--validate W`
//! samples a short workload too, to compare the estimate with its full
//! run. Independent simulations and power analyses run [`Flow::jobs`] at
//! a time. The power step keeps the power report and the toggle counts
//! of each VCD, tied to the files they were made from, and deletes the
//! VCD ([`crate::activity`], [`crate::provenance`]).

use crate::design::{self, Gating};
use crate::tools::Tools;
use crate::{mix, pnr, sdf, sim, suite, synth, workload};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The flow steps, in order.
pub const STEPS: [&str; 7] = [
    "firmware", "synth", "pnr", "rtl", "gate", "power", "windows",
];

/// The checkpoint plan of a sampled workload, in its RTL directory: the
/// RTL cycles the schedule was made from, then the trigger cycles
/// ([`crate::sample::triggers`]).
pub const PLAN: &str = "plan.txt";

/// The two gate-level simulation variants: name and whether SDF delays
/// are annotated.
pub const GATE_RUNS: [(&str, bool); 2] = [("sdf", true), ("zero", false)];

/// Paths and scope of one flow run.
#[derive(Clone, Debug)]
pub struct Flow {
    /// The tools.
    pub tools: Tools,
    /// The work directory.
    pub work: PathBuf,
    /// The design options to run, as [`design::DESIGNS`].
    pub designs: Vec<Gating>,
    /// The workloads to run: indices of [`suite::NAMES`].
    pub workloads: Vec<usize>,
    /// Short workloads also sampled, to validate the sampling.
    pub validate: Vec<usize>,
    /// Simulations and power analyses run at once.
    pub jobs: usize,
}

/// Run `f` on every item, at most `jobs` at once; the first error, if any.
pub fn each<T: Sync>(
    jobs: usize,
    items: &[T],
    f: &(dyn Fn(&T) -> Result<(), String> + Sync),
) -> Result<(), String> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let errors = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let Some(item) = items.get(i) else { break };
                    if let Err(e) = f(item) {
                        errors.lock().map(|mut v| v.push(e)).ok();
                    }
                }
            }));
        }
    });
    let errors = errors.into_inner().unwrap_or_default();
    match errors.first() {
        None => Ok(()),
        Some(_) => Err(errors.join("; ")),
    }
}

/// The file a step's standard error goes to: `log` with `.err` appended.
pub fn err_log(log: &Path) -> PathBuf {
    let mut p = log.as_os_str().to_owned();
    p.push(".err");
    PathBuf::from(p)
}

/// Run `c` with its standard output in `log` and its standard error in
/// [`err_log`], kept apart so that tool messages cannot split result lines.
pub(crate) fn run(mut c: Command, log: &Path) -> Result<(), String> {
    let create = |p: &Path| std::fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()));
    let out = create(log)?;
    let err = create(&err_log(log))?;
    // the tool, not the `nice` that wraps it
    let tool = c
        .get_args()
        .find(|a| a.to_string_lossy().contains('/'))
        .unwrap_or(c.get_program())
        .to_owned();
    let status = c
        .stdout(out)
        .stderr(err)
        .status()
        .map_err(|e| format!("{tool:?}: {e}"))?;
    if !status.success() {
        return Err(format!("{tool:?} failed ({status}); see {}", log.display()));
    }
    Ok(())
}

pub(crate) fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn mkdir(path: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

impl Flow {
    /// Every design option and workload, in `work`.
    pub fn all(tools: Tools, work: PathBuf) -> Self {
        Flow {
            tools,
            work,
            designs: design::DESIGNS.to_vec(),
            workloads: (0..suite::NAMES.len()).collect(),
            validate: Vec::new(),
            jobs: 1,
        }
    }

    /// Directory `name` of the work directory.
    pub fn dir(&self, name: &str) -> PathBuf {
        self.work.join(name)
    }

    /// Directory `name` of design option `g`.
    pub fn design_dir(&self, g: Gating, name: &str) -> PathBuf {
        self.work.join(g.name()).join(name)
    }

    /// The directory of workload `w`'s gate-level runs on design `g`.
    pub fn run_dir(&self, g: Gating, w: usize) -> PathBuf {
        self.work.join(g.name()).join(suite::NAMES[w])
    }

    /// The log of workload `w`'s RTL run.
    pub fn rtl_log(&self, w: usize) -> PathBuf {
        self.dir("rtl").join(suite::NAMES[w]).join("rtl.log")
    }

    /// The firmware memory image.
    pub fn image(&self) -> PathBuf {
        self.dir("fw").join("image.hex")
    }

    /// The unpacked Liberty files (TT, RVT); the last one is the flop library.
    pub fn libs(&self) -> Vec<PathBuf> {
        design::LIBS
            .iter()
            .map(|l| self.dir("lib").join(l.trim_end_matches(".gz")))
            .collect()
    }

    /// Run one step over its scope.
    pub fn step(&self, name: &str) -> Result<(), String> {
        let each_design =
            |f: &dyn Fn(Gating) -> Result<(), String>| self.designs.iter().try_for_each(|&g| f(g));
        match name {
            "firmware" => self.firmware(),
            "synth" => self
                .unpack_libs()
                .and_then(|()| each_design(&|g| self.synth(g))),
            "pnr" => each_design(&|g| self.pnr(g)),
            "rtl" => self.rtl(),
            "gate" => {
                let short = self.gate_workloads()?;
                each_design(&|g| {
                    GATE_RUNS
                        .iter()
                        .try_for_each(|&(n, with_sdf)| self.gate(g, n, with_sdf, &short))
                })
            }
            "power" => {
                let short = self.gate_workloads()?;
                each_design(&|g| {
                    let d = crate::activity::Design::read(self, g)?;
                    let jobs: Vec<(usize, &str)> = short
                        .iter()
                        .flat_map(|&w| GATE_RUNS.iter().map(move |&(n, _)| (w, n)))
                        .collect();
                    each(self.jobs, &jobs, &|&(w, n)| {
                        let run = self.run_dir(g, w);
                        self.power_of(
                            &d,
                            (
                                &run.join(format!("gate_{n}.log")),
                                &run.join(format!("gate_{n}.vcd")),
                            ),
                            &run.join("power").join(n),
                        )
                    })
                })
            }
            "windows" => each_design(&|g| self.windows(g)),
            s => Err(format!("unknown step {s:?}; steps: {}", STEPS.join(" "))),
        }
    }

    /// The workloads of this run that are short enough for gate-level
    /// simulation: those whose RTL run (the `rtl` step's log) took at most
    /// [`mix::GATE_MAX_CYCLES`] cycles.
    pub fn gate_workloads(&self) -> Result<Vec<usize>, String> {
        let mut out = Vec::new();
        for &w in &self.workloads {
            let log = self.rtl_log(w);
            let text = std::fs::read_to_string(&log)
                .map_err(|e| format!("{}: {e} (run the rtl step first)", log.display()))?;
            let r = sim::SimRun::parse(&text).map_err(|e| format!("{}: {e}", log.display()))?;
            if mix::gate_level(r.cycles) {
                out.push(w);
            }
        }
        Ok(out)
    }

    fn firmware(&self) -> Result<(), String> {
        let fw = mkdir(&self.dir("fw"))?;
        workload::build(&fw.join("target"), &self.image()).map(|_| ())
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

    fn synth(&self, g: Gating) -> Result<(), String> {
        let dir = mkdir(&self.design_dir(g, "synth"))?;
        let libs = self.libs();
        let refs: Vec<&Path> = libs.iter().map(PathBuf::as_path).collect();
        let script = synth::script(
            g,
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

    fn pnr(&self, g: Gating) -> Result<(), String> {
        let dir = mkdir(&self.design_dir(g, "pnr"))?;
        let libs = self.libs();
        let refs: Vec<&Path> = libs.iter().map(PathBuf::as_path).collect();
        write(
            &dir.join("pnr.tcl"),
            &pnr::script(
                g,
                &self.tools.platform(),
                &refs,
                &self.design_dir(g, "synth").join("synth.v"),
            ),
        )?;
        let mut c = self.tools.openroad();
        c.arg("pnr.tcl").current_dir(&dir);
        run(c, &dir.join(pnr::files::LOG))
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
        let base = sim::base_defines(&self.image(), max_cycles);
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

    fn rtl(&self) -> Result<(), String> {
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

    fn gate(&self, g: Gating, name: &str, with_sdf: bool, short: &[usize]) -> Result<(), String> {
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
