//! The sampling steps ([`crate::sample`]): the checkpoint plan the `rtl`
//! step follows ([`Flow::plan`]), and the `windows` step: resume each
//! checkpoint of each sampled workload on the post-route netlist twice,
//! with the SDF delays and with zero delays (#276: the glitch share,
//! [`crate::glitch`]), as the full runs ([`GATE_RUNS`]), then run the
//! power analysis on each window's VCD. One compiled simulation per
//! variant (`D/gate/window_{sdf,zero}.vvp`) serves every window; window
//! `k` of workload `W` runs in `D/W/window_k/` ([`Flow::window_dir`]),
//! both variants in one job.

use crate::activity::Design;
use crate::design::Gating;
use crate::flow::{Flow, GATE_RUNS, PLAN, each, mkdir, write};
use crate::{pnr, provenance, sample, sdf, sim, suite};
use std::path::{Path, PathBuf};

/// The log of a window's run `name` ([`GATE_RUNS`]), in its directory.
pub fn log(name: &str) -> String {
    format!("window_{name}.log")
}

/// The VCD of a window's run `name`, in its directory (deleted once its
/// power analysis is made, [`crate::activity`]).
pub fn vcd(name: &str) -> String {
    format!("window_{name}.vcd")
}

impl Flow {
    /// The checkpoint plan of workload `w`, if its RTL run took
    /// checkpoints: the cycles it was made from and the triggers.
    pub fn plan(&self, w: usize) -> Option<(u64, Vec<u64>)> {
        let path = self.dir("rtl").join(suite::NAMES[w]).join(PLAN);
        let text = std::fs::read_to_string(path).ok()?;
        let mut nums = text.split_whitespace().map(|n| n.parse::<u64>().ok());
        let cycles = nums.next()??;
        Some((cycles, nums.collect::<Option<Vec<u64>>>()?))
    }

    /// The checkpoint arguments of workload `w`'s RTL run: none unless it
    /// is sampled (long by its previous RTL log, or validated); then the
    /// plan is written and the triggers passed.
    pub(crate) fn checkpoints(&self, w: usize) -> Result<Vec<String>, String> {
        let dir = mkdir(&self.dir("rtl").join(suite::NAMES[w]))?;
        let previous = std::fs::read_to_string(self.rtl_log(w))
            .ok()
            .and_then(|t| sim::SimRun::parse(&t).ok())
            .map(|r| r.cycles);
        // a plan left from an earlier run would bring back its checkpoints
        let unplanned = || match std::fs::remove_file(dir.join(PLAN)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", dir.join(PLAN).display()))
            }
            _ => Ok(Vec::new()),
        };
        let Some(cycles) = previous else {
            return unplanned();
        };
        if !sample::by_default(cycles) && !self.validate.contains(&w) {
            return unplanned();
        }
        let triggers = sample::triggers(cycles);
        let plan: Vec<String> = std::iter::once(cycles)
            .chain(triggers.iter().copied())
            .map(|n| n.to_string())
            .collect();
        write(&dir.join(PLAN), &(plan.join("\n") + "\n"))?;
        let hex: Vec<String> = triggers.iter().map(|t| format!("{t:016x}")).collect();
        write(&dir.join("ckpt.hex"), &(hex.join("\n") + "\n"))?;
        Ok(vec![
            format!("+ckpts={}", triggers.len()),
            "+ckpt=ckpt.hex".to_string(),
        ])
    }

    /// The workloads of this run whose RTL run took checkpoints, with the
    /// number of checkpoints.
    pub fn sampled_workloads(&self) -> Vec<(usize, usize)> {
        self.workloads
            .iter()
            .filter_map(|&w| self.plan(w).map(|(_, t)| (w, t.len())))
            .filter(|&(_, n)| n > 0)
            .collect()
    }

    /// The directory of window `k` of workload `w` on design `g`.
    pub fn window_dir(&self, g: Gating, w: usize, k: usize) -> PathBuf {
        self.run_dir(g, w).join(format!("window_{k}"))
    }

    /// Checkpoint file `ckpt{k}.{ext}` of workload `w`'s RTL run.
    pub fn checkpoint(&self, w: usize, k: usize, ext: &str) -> PathBuf {
        self.dir("rtl")
            .join(suite::NAMES[w])
            .join(format!("ckpt{k}.{ext}"))
    }

    pub(crate) fn windows(&self, g: Gating) -> Result<(), String> {
        let jobs: Vec<(usize, usize)> = self
            .sampled_workloads()
            .into_iter()
            .flat_map(|(w, n)| (0..n).map(move |k| (w, k)))
            .collect();
        if jobs.is_empty() {
            return Ok(());
        }
        let dir = mkdir(&self.design_dir(g, "gate"))?;
        write(&dir.join("tb.v"), &crate::sim::testbench())?;
        let pnr = self.design_dir(g, "pnr");
        let mut sources = vec![pnr.join(pnr::files::NETLIST)];
        sources.extend(self.cell_models(&dir)?);
        let text = std::fs::read_to_string(pnr.join(pnr::files::SDF)).map_err(|e| e.to_string())?;
        let (icarus, edits) = sdf::for_icarus(&text);
        write(&dir.join(sdf::ICARUS), &icarus)?;
        write(&dir.join(sdf::EDITS), &format!("{edits:?}\n"))?;
        let design = Design::read(self, g)?;
        let mut vvps = Vec::new();
        for (name, with_sdf) in GATE_RUNS {
            let mut defines = vec![
                "PARAMS=".to_string(),
                "RESUME".to_string(),
                format!("VCD=\"{}\"", vcd(name)),
                provenance::define(design.keys.netlist),
            ];
            let mut extra: &[&str] = &[];
            if with_sdf {
                defines.push(format!("SDF=\"{}\"", dir.join(sdf::ICARUS).display()));
                extra = &["-gspecify", "-ginterconnect"];
            }
            let vvp = format!("window_{name}.vvp");
            let c = self.iverilog(
                &dir,
                (&vvp, sample::RESUME_MAX_CYCLES),
                &defines,
                &sources,
                extra,
            );
            crate::flow::run(c, &dir.join(format!("{vvp}.iverilog.log")))?;
            vvps.push((name, dir.join(vvp)));
        }
        each(self.jobs, &jobs, &|&(w, k)| {
            self.window(&design, &vvps, w, k)
        })
    }

    fn window(
        &self,
        d: &Design,
        vvps: &[(&str, PathBuf)],
        w: usize,
        k: usize,
    ) -> Result<(), String> {
        // no log, VCD or power report of an earlier run stays beside this one
        let dir = self.window_dir(d.gating, w, k);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let out = mkdir(&dir)?;
        let state_path = self.checkpoint(w, k, "state");
        let state = std::fs::read_to_string(&state_path)
            .map_err(|e| format!("{}: {e} (run the rtl step again)", state_path.display()))?;
        let pc = sample::hex_words(&state)?
            .first()
            .copied()
            .ok_or(format!("{}: empty", state_path.display()))?;
        let stub: Vec<String> = sample::stub(pc)
            .iter()
            .map(|x| format!("{x:08x}"))
            .collect();
        write(&out.join("stub.hex"), &(stub.join("\n") + "\n"))?;
        for (name, vvp) in vvps {
            self.window_run(d, (name, vvp), (w, k), &out)?;
        }
        Ok(())
    }

    /// Run `name` of window `k` of workload `w` in `out`, then its power
    /// analysis.
    fn window_run(
        &self,
        d: &Design,
        (name, vvp): (&str, &Path),
        (w, k): (usize, usize),
        out: &Path,
    ) -> Result<(), String> {
        let log = out.join(log(name));
        let mut c = self.tools.vvp();
        c.arg("-n")
            .arg(vvp)
            .arg(format!("+workload={w}"))
            .arg(format!("+k={k}"))
            .arg(format!("+mem={}", self.checkpoint(w, k, "mem").display()))
            .arg(format!(
                "+state={}",
                self.checkpoint(w, k, "state").display()
            ))
            .arg("+stub=stub.hex")
            .current_dir(out);
        crate::flow::run(c, &log)?;
        let text = std::fs::read_to_string(&log).map_err(|e| e.to_string())?;
        let lines =
            sample::HashLine::parse_all(&text).map_err(|e| format!("{}: {e}", log.display()))?;
        if lines.len() != 1 {
            return Err(format!("{}: {} HASH lines", log.display(), lines.len()));
        }
        self.power_of(
            d,
            (&log, &out.join(vcd(name))),
            &out.join("power").join(name),
        )
    }
}
