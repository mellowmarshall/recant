//! The flow steps, each a tool run in its own directory under the work
//! directory (default `/data/Dev/recant/scratch/baseline/run`), in the
//! directory of its core ([`Core::name`], `C` below: Baseline A's
//! `picorv32`, Baseline B's `cv32e40p`). `D` is a design option
//! ([`design::DESIGNS`]: `ungated`, `gated`), `W` a workload
//! ([`suite::NAMES`]), `I` a firmware image of the core ([`Core::images`]:
//! `fw`, and `fw_b` for CV32E40P's CORE-V image):
//!
//! | step | tool | runs | output |
//! |---|---|---|---|
//! | `firmware` | cargo (riscv32im) | per I | `C/I/image.hex` |
//! | `synth` | yosys | per D | `C/D/synth/synth.v` |
//! | `pnr` | OpenROAD | per D | `C/D/pnr/final.{odb,v,spef,sdc,sdf}`, reports |
//! | `rtl` | Icarus | per I and W | `C/rtl/W/rtl.log` (the core's own image), `C/rtl_scalar/W/rtl.log` (CV32E40P's RV32IM image) |
//! | `gate` | Icarus | per D and short W | `C/D/W/gate_{sdf,zero}.{log,vcd}` (the power step deletes the VCD) |
//! | `power` | OpenROAD (OpenSTA) | per D and short W | `C/D/W/power/{sdf,zero}/{power.rpt,toggles.txt}` |
//! | `windows` | Icarus, OpenSTA | per D, sampled W and window k | `C/D/W/window_k/window_{sdf,zero}.log`, `C/D/W/window_k/power/{sdf,zero}/` |
//!
//! The table's `gate`, `power` and `windows` rows are PicoRV32's
//! (Baseline A). CV32E40P (Baseline B) runs every workload of both its
//! images at gate level in full, timed only, in `C/D/I/W`, each run's
//! power analysis right after it ([`crate::flow_gate_b`]), and samples
//! none. The RTL steps are in [`crate::flow_sim`].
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

use crate::core::{Core, Image};
use crate::design::{self, Gating};
use crate::synth::Rtl;
use crate::tools::Tools;
use crate::{cv32_wrap, mix, pnr, sim, suite, synth, workload};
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
    /// The core.
    pub core: Core,
    /// The tools.
    pub tools: Tools,
    /// The work directory; the core's outputs are in its directory
    /// ([`Flow::root`]).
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
    /// Every design option and every workload of `core`
    /// ([`Core::workloads`]), in `work`.
    pub fn all(core: Core, tools: Tools, work: PathBuf) -> Self {
        Flow {
            core,
            tools,
            work,
            designs: design::DESIGNS.to_vec(),
            workloads: core.workloads(),
            validate: Vec::new(),
            jobs: 1,
        }
    }

    /// The core's directory of the work directory.
    pub fn root(&self) -> PathBuf {
        self.work.join(self.core.name())
    }

    /// Directory `name` of the core's directory.
    pub fn dir(&self, name: &str) -> PathBuf {
        self.root().join(name)
    }

    /// Directory `name` of design option `g`.
    pub fn design_dir(&self, g: Gating, name: &str) -> PathBuf {
        self.root().join(g.name()).join(name)
    }

    /// The directory of workload `w`'s gate-level runs on design `g`.
    pub fn run_dir(&self, g: Gating, w: usize) -> PathBuf {
        self.root().join(g.name()).join(suite::NAMES[w])
    }

    /// The RTL directory of `image`: `rtl` for the core's own image (the
    /// first of [`Core::images`]), `rtl_scalar` for the other.
    pub fn rtl_dir(&self, image: Image) -> PathBuf {
        if image == self.core.images()[0] {
            self.dir("rtl")
        } else {
            self.dir("rtl_scalar")
        }
    }

    /// The log of workload `w`'s RTL run on `image`.
    pub fn rtl_log_of(&self, image: Image, w: usize) -> PathBuf {
        self.rtl_dir(image).join(suite::NAMES[w]).join("rtl.log")
    }

    /// The log of workload `w`'s RTL run on the core's own image.
    pub fn rtl_log(&self, w: usize) -> PathBuf {
        self.rtl_log_of(self.core.images()[0], w)
    }

    /// The memory image of firmware `image`.
    pub fn image_hex(&self, image: Image) -> PathBuf {
        self.dir(image.dir).join("image.hex")
    }

    /// The core's own firmware image (the first of [`Core::images`]).
    pub fn image(&self) -> PathBuf {
        self.image_hex(self.core.images()[0])
    }

    /// The core's RTL for synthesis and elaboration; `wrapper` is where
    /// CV32E40P's wrapper source is (or will be) written.
    pub fn rtl_source(&self, wrapper: &Path) -> Rtl {
        match self.core {
            Core::PicoRV32 => Rtl::PicoRV32(self.tools.picorv32()),
            Core::Cv32e40p => Rtl::Cv32e40p {
                sources: cv32_wrap::sources(&self.tools.cv32e40p_rtl()),
                include: self.tools.cv32e40p_rtl().join("include"),
                wrapper: wrapper.to_path_buf(),
            },
        }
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
            "gate" if self.core == Core::Cv32e40p => each_design(&|g| self.gate_b(g)),
            "power" if self.core == Core::Cv32e40p => each_design(&|g| self.power_b(g)),
            // CV32E40P runs every workload in full (crate::flow_gate_b)
            "windows" if self.core == Core::Cv32e40p => Ok(()),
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

    /// Build every firmware image of the core.
    fn firmware(&self) -> Result<(), String> {
        self.core.images().iter().try_for_each(|&image| {
            let fw = mkdir(&self.dir(image.dir))?;
            workload::build(&fw.join("target"), &self.image_hex(image), image.features).map(|_| ())
        })
    }

    pub(crate) fn unpack_libs(&self) -> Result<(), String> {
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
        let wrapper = dir.join("cv32_wrap.sv");
        if self.core == Core::Cv32e40p {
            write(&wrapper, &cv32_wrap::wrapper())?;
        }
        let abc_speed = dir.join("abc_speed.script");
        if synth::timing_drive(self.core) == synth::TimingDrive::Speed {
            write(&abc_speed, synth::ABC_SPEED)?;
        }
        let script = synth::script(
            g,
            &self.rtl_source(&wrapper),
            (&refs, refs[refs.len() - 1]),
            (&dir.join("synth.v"), &dir.join("stat.txt"), &abc_speed),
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
                self.core,
                &self.tools.platform(),
                &refs,
                &self.design_dir(g, "synth").join("synth.v"),
            ),
        )?;
        let threads = match self.core {
            Core::PicoRV32 => crate::tools::OPENROAD_THREADS,
            Core::Cv32e40p => crate::tools::CV32E40P_PNR_THREADS,
        };
        let mut c = self.tools.openroad(threads);
        c.arg("pnr.tcl").current_dir(&dir);
        run(c, &dir.join(pnr::files::LOG))
    }
}
