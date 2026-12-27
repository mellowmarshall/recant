//! Four issue and idle policies on the same five-slot Recant-Core (#2538).
//!
//! Each leg runs to a checked stop. The host retains every loaded context
//! for reversal. Only empty slots are released for the entire leg, so each
//! wire end has just two possible tank floors. The stop ledger decides
//! independently at each pick and η whether the interval pays for restart.
//! The forward and backward ledgers each price a standalone run, including
//! its own restart, against the same optional forward reference.

mod metrics;
mod render;
pub(crate) use render::point as energy_json;

use recant_emu::machine::{Dir, Machine, Trap};

use crate::energy::{Hold, Prices, Tables};
use crate::events::Events;
use crate::front_measured::{FrontPrices, Shape};
use crate::lockstep::{Leg, Reference};
use crate::pipeline::{Core, UnFetch};
use crate::tank::core_bits;
use crate::tank_stream::TankPeak;
use crate::timing::Timing;
use crate::trace::drained;
pub use metrics::{CoreEnergy, EnergyPoint, WireEnd};
pub use render::{render_workload_suite_json, render_workload_suite_markdown};

/// Efficiency scenarios, independent of the measured bank's own η grid.
pub const ETAS: [f64; 4] = [0.85, 0.90, 0.95, 0.98];

/// The issue policy and the treatment of released context rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipelineMode {
    /// One instruction per slot, all contexts held.
    SingleIssue,
    /// Pair independent words in ID, all contexts held.
    DualIssue,
    /// One instruction per slot, stop released rings at break-even.
    SingleIssueParked,
    /// Pair independent words and stop released rings at break-even.
    DualIssueParked,
}

impl PipelineMode {
    /// Stable report order.
    pub const ALL: [Self; 4] = [
        Self::SingleIssue,
        Self::DualIssue,
        Self::SingleIssueParked,
        Self::DualIssueParked,
    ];

    /// Whether the core may issue two words in a slot.
    pub fn dual(self) -> bool {
        matches!(self, Self::DualIssue | Self::DualIssueParked)
    }

    /// Context accounting for this mode.
    pub fn hold(self) -> Hold {
        match self {
            Self::SingleIssue | Self::DualIssue => Hold::All,
            Self::SingleIssueParked | Self::DualIssueParked => Hold::Stopped,
        }
    }
}

/// One batch. The reference covers the entire batch, in joules.
/// State the source and any scaling of a reference in `baseline_basis`.
#[derive(Clone, Debug)]
pub struct Workload<'a> {
    /// Report label.
    pub name: &'a str,
    /// Loaded slots in barrel order. The remaining slots are released.
    pub machines: &'a [Machine],
    /// Optional reference energy for the same batch.
    pub baseline_a_j: Option<f64>,
    /// Workload and scope of the CMOS measurement or proxy.
    pub baseline_basis: &'a str,
}

/// Observed ID slots and retirements of one direction, including fill and drain.
#[derive(Clone, Debug, PartialEq)]
pub struct LegReport {
    /// Emulator-checked retirements and stops per loaded context.
    pub threads: Vec<Leg>,
    /// Exact pipeline counters for this direction.
    pub events: Events,
    /// Cycles with at least one successful ID issue.
    pub active_issue_cycles: u64,
    /// Retired words divided by all cycles.
    pub ipc: f64,
    /// Percent of active ID slots that issued a pair.
    pub bundle_pct: f64,
    /// Every price pick and requested efficiency.
    pub energy: Vec<EnergyPoint>,
}

/// Both legs of one checked mode.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeReport {
    /// Issue and idle policy.
    pub mode: PipelineMode,
    /// Entry through HALT.
    pub forward: LegReport,
    /// Reversal on the same drained core.
    pub backward: LegReport,
}

/// All modes agreed on this complete forward state. Each restored the
/// supplied machines after the host switched DIR back to forward.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkloadReport {
    /// Workload label.
    pub name: String,
    /// CMOS reference for the batch, when available.
    pub baseline_a_j: Option<f64>,
    /// Provenance of the reference.
    pub baseline_basis: String,
    /// Forward HALT machines in input order.
    pub final_machines: Vec<Machine>,
    /// One result per policy, in PipelineMode::ALL order.
    pub modes: Vec<ModeReport>,
}

/// Results in input order. Renderers omit the architectural payload.
#[derive(Clone, Debug, PartialEq)]
pub struct SuiteReport {
    /// One result per input batch.
    pub workloads: Vec<WorkloadReport>,
}

struct Sweep<'a> {
    timing: Timing,
    limit: u64,
    etas: &'a [f64],
    prices: Vec<(Prices, FrontPrices)>,
}

impl Sweep<'_> {
    fn leg(
        &self,
        core: &mut Core,
        reference: &mut Reference,
        mode: PipelineMode,
        leg: usize,
        baseline: Option<f64>,
    ) -> Result<LegReport, String> {
        core.events = Events::default();
        let mut replay = core.clone();
        let bits = core_bits(core);
        let idle = bits.contexts - core.threads.len() as u64;
        let mut peaks = vec![(0, TankPeak::new(bits.core())?)];
        if mode.hold() == Hold::Stopped && idle > 0 {
            peaks.push((idle, TankPeak::new(bits.core() - idle * bits.context)?));
        }
        let mut active = 0;
        let mut pairs = 0;
        let stats = reference.run_leg(core, self.limit, leg, |view, _| {
            active += u64::from(view.snap.id_ops[0].is_some());
            pairs += u64::from(view.snap.id_ops[1].is_some());
            for (_, peak) in &mut peaks {
                peak.push(view.snap);
            }
        })?;
        drained(core)?;
        let ev = &core.events;
        if active == 0
            || active + pairs != ev.retired
            || pairs != ev.bundles
            || ev.retired != stats.threads.iter().map(|x| x.retired).sum()
            || ev.passes != stats.classes
            || ev.mem_accesses + ev.rom_reads != stats.mem
        {
            return Err(format!(
                "leg {leg}: no work or inconsistent issue and retirement counts"
            ));
        }

        let mut streams: Vec<_> = peaks.into_iter().map(|(n, p)| (n, p.stream())).collect();
        replay
            .run_observed(
                self.limit,
                |_, _| {},
                |snap| {
                    for (_, stream) in &mut streams {
                        stream.push(snap);
                    }
                },
            )
            .map_err(|v| v.to_string())?;
        if replay.events != *ev {
            return Err(format!("leg {leg}: tank replay events differ"));
        }
        let mut tanks = Vec::new();
        for (n, stream) in streams {
            tanks.push((n, stream.finish()?));
        }
        let bits = core_bits(core);
        let mut energy = Vec::new();
        for prices in &self.prices {
            for &eta in self.etas {
                energy.push(EnergyPoint::price(
                    ev,
                    &bits,
                    prices,
                    eta,
                    mode.hold(),
                    baseline,
                    &tanks,
                )?);
            }
        }
        Ok(LegReport {
            threads: stats.threads,
            active_issue_cycles: active,
            ipc: ev.retired as f64 / ev.cycles as f64,
            bundle_pct: 100.0 * pairs as f64 / active as f64,
            events: std::mem::take(&mut core.events),
            energy,
        })
    }

    fn mode(
        &self,
        w: &Workload<'_>,
        mode: PipelineMode,
        finals: &mut Vec<Machine>,
    ) -> Result<ModeReport, String> {
        let mut core = Core::new(self.timing, UnFetch::Carried, w.machines.to_vec());
        if mode.dual() {
            core = core.with_dual_issue();
        }
        let bits = core_bits(&core);
        for (_, fp) in &self.prices {
            Shape::of(&bits, fp)?;
        }
        let mut reference = Reference::new(&core)?;
        let forward = self.leg(&mut core, &mut reference, mode, 0, w.baseline_a_j)?;
        for (t, thread) in core.threads.iter().enumerate() {
            if thread.stop != Some(Trap::THalt) {
                return Err(format!("thread {t}: expected HALT, got {:?}", thread.stop));
            }
            if mode == PipelineMode::SingleIssue {
                finals.push(thread.m.clone());
            } else if thread.m != finals[t] {
                return Err(format!("thread {t}: forward state differs across modes"));
            }
        }
        reference.reverse(&mut core)?;
        let backward = self.leg(&mut core, &mut reference, mode, 1, w.baseline_a_j)?;
        for (t, initial) in w.machines.iter().enumerate() {
            let back = backward.threads[t];
            if !matches!(back.trap, Some(Trap::TPc | Trap::THalt))
                || back.retired != forward.threads[t].retired
                || core.threads[t].m.dir != Dir::Backward
            {
                return Err(format!("thread {t}: incomplete reverse leg {back:?}"));
            }
            core.set_dir(t, Dir::Forward).map_err(|v| v.to_string())?;
            if core.threads[t].m != *initial {
                return Err(format!(
                    "thread {t}: reverse did not restore the initial machine"
                ));
            }
        }
        Ok(ModeReport {
            mode,
            forward,
            backward,
        })
    }

    fn workload(&self, w: &Workload<'_>) -> Result<WorkloadReport, String> {
        if w.machines.is_empty() || w.machines.len() > self.timing.threads {
            return Err("expected one to five loaded contexts".into());
        }
        if w.baseline_a_j.is_some_and(|j| !j.is_finite() || j <= 0.0) {
            return Err("baseline_a_j must be finite and positive".into());
        }
        for (t, m) in w.machines.iter().enumerate() {
            if m.dir != Dir::Forward
                || m.prog.is_empty()
                || m.regs.len() != 32
                || m.park.len() != 32
            {
                return Err(format!(
                    "thread {t}: expected forward program, 32 registers and flags"
                ));
            }
        }
        let mut final_machines = Vec::new();
        let mut modes = Vec::new();
        for mode in PipelineMode::ALL {
            modes.push(
                self.mode(w, mode, &mut final_machines)
                    .map_err(|e| format!("{mode:?}: {e}"))?,
            );
        }
        Ok(WorkloadReport {
            name: w.name.into(),
            baseline_a_j: w.baseline_a_j,
            baseline_basis: w.baseline_basis.into(),
            final_machines,
            modes,
        })
    }
}

/// Run and compare every mode at both committed TT picks. The limit is
/// per context per leg and must allow the terminating step.
pub fn run_workload_suite(
    workloads: &[Workload<'_>],
    limit_per_thread: u64,
    etas: &[f64],
) -> Result<SuiteReport, String> {
    if workloads.is_empty() || limit_per_thread == 0 {
        return Err("expected workloads and a positive step limit".into());
    }
    if etas.is_empty() || etas.iter().any(|&e| !(0.0..=1.0).contains(&e) || e == 0.0) {
        return Err("expected finite eta in (0, 1]".into());
    }
    let timing = Timing::at(10e6)?;
    let tables = Tables::committed()?;
    let mut prices = Vec::new();
    for p in Prices::all(&tables)? {
        if Timing::at(p.hz)? != timing {
            return Err(format!("different pipeline timing at {} Hz", p.hz));
        }
        let front = FrontPrices::at(&tables, &p)?;
        prices.push((p, front));
    }
    let sweep = Sweep {
        timing,
        limit: limit_per_thread,
        etas,
        prices,
    };
    let workloads = workloads
        .iter()
        .map(|w| sweep.workload(w).map_err(|e| format!("{}: {e}", w.name)))
        .collect::<Result<_, _>>()?;
    Ok(SuiteReport { workloads })
}
