#![doc = "Pluggable target architecture cost models for R-MIR evaluation and hybrid pebbling."]

use crate::cost::{self, Events, WORD_BITS};
use crate::invert::Oriented;
use crate::ir::{Dir, Instr, Module, Proc};
use crate::wf;
use std::fmt;
use std::str::FromStr;

pub use crate::target_models::{
    Adiabatic2LalCostModel, NativeHostCostModel, OpticalMziCostModel, PisaTCostModel,
    is_heavy_cpu_expr, is_nonlinear_update,
};

#[doc = "Target hardware architecture for R-MIR cost evaluation and hybrid pebbling."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TargetArch {
    #[doc = "32-bit reversible PISA-T / S2LAL baseline architecture."]
    #[default]
    PisaT,
    #[doc = "Adiabatic 2LAL/S2LAL CMOS profile with non-adiabatic burn and rail hold pressure."]
    Adiabatic2Lal,
    #[doc = "Photonic Clements MZI mesh profile with passive swaps, optical depth loss, and O-E-O burn."]
    OpticalMzi,
    #[doc = "Irreversible native host CPU (x86-64/ARM64) favoring minimal instruction latency."]
    NativeHost,
}

impl TargetArch {
    #[doc = "All supported target architectures in canonical order."]
    pub const ALL: [TargetArch; 4] = [
        TargetArch::PisaT,
        TargetArch::Adiabatic2Lal,
        TargetArch::OpticalMzi,
        TargetArch::NativeHost,
    ];

    #[doc = "Canonical kebab-case identifier of the target architecture."]
    pub const fn name(self) -> &'static str {
        match self {
            TargetArch::PisaT => "pisa-t",
            TargetArch::Adiabatic2Lal => "adiabatic-2lal",
            TargetArch::OpticalMzi => "optical-mzi",
            TargetArch::NativeHost => "native-host",
        }
    }

    #[doc = "Parse a target architecture name or common alias."]
    pub fn parse(raw: &str) -> Option<TargetArch> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pisa-t" | "pisat" | "pisa_t" => Some(TargetArch::PisaT),
            "adiabatic-2lal" | "adiabatic2lal" | "adiabatic_2lal" | "2lal" | "s2lal" => {
                Some(TargetArch::Adiabatic2Lal)
            }
            "optical-mzi" | "opticalmzi" | "optical_mzi" | "mzi" | "optical" => {
                Some(TargetArch::OpticalMzi)
            }
            "native-host" | "nativehost" | "native_host" | "native" | "host" => {
                Some(TargetArch::NativeHost)
            }
            _ => None,
        }
    }

    #[doc = "Construct the default cost model implementation for this target architecture."]
    pub fn default_model(self) -> Box<dyn TargetCostModel> {
        match self {
            TargetArch::PisaT => Box::new(PisaTCostModel::default()),
            TargetArch::Adiabatic2Lal => Box::new(Adiabatic2LalCostModel::default()),
            TargetArch::OpticalMzi => Box::new(OpticalMziCostModel::default()),
            TargetArch::NativeHost => Box::new(NativeHostCostModel::default()),
        }
    }
}

impl fmt::Display for TargetArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for TargetArch {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        TargetArch::parse(s).ok_or_else(|| {
            format!("unknown target architecture `{s}` (expected pisa-t, adiabatic-2lal, optical-mzi, or native-host)")
        })
    }
}

#[doc = "Idle-slot hold and park/wake transition weights exported by a target cost model."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParkWeights {
    #[doc = "Per-step hold pressure of keeping one live slot unparked."]
    pub idle_step: u64,
    #[doc = "Cost of peak park."]
    pub park_cost: u64,
    #[doc = "Cost of peak wake."]
    pub wake_cost: u64,
    #[doc = "Cost of NullZero parkz."]
    pub parkz_cost: u64,
    #[doc = "Cost of NullZero wakez."]
    pub wakez_cost: u64,
}

impl Default for ParkWeights {
    fn default() -> Self {
        Self {
            idle_step: 1,
            park_cost: 4,
            wake_cost: 4,
            parkz_cost: 2,
            wakez_cost: 2,
        }
    }
}

impl ParkWeights {
    #[doc = "Weights with zero idle hold pressure so parking never breaks even."]
    pub const fn disabled() -> Self {
        Self {
            idle_step: 0,
            park_cost: 4,
            wake_cost: 4,
            parkz_cost: 2,
            wakez_cost: 2,
        }
    }

    #[doc = "Weights with uniform park/wake/parkz/wakez switch cost."]
    pub const fn uniform(idle_step: u64, switch_cost: u64) -> Self {
        Self {
            idle_step,
            park_cost: switch_cost,
            wake_cost: switch_cost,
            parkz_cost: switch_cost,
            wakez_cost: switch_cost,
        }
    }
}

#[doc = "Inferred worst-case execution cost and active depth of one table procedure."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CalleeCost {
    #[doc = "Worst-case target execution cost of one call to the procedure."]
    pub exec: u64,
    #[doc = "Worst-case active depth or clocked work steps of one call to the procedure."]
    pub depth: u64,
}

#[doc = "Pluggable target-architecture physical cost model for R-MIR evaluation and hybrid pebbling."]
pub trait TargetCostModel: Send + Sync {
    #[doc = "Target architecture identifier."]
    fn arch(&self) -> TargetArch;

    #[doc = "Weighted cost of an R-MIR event vector."]
    fn events_cost(&self, events: Events) -> u64;

    #[doc = "Execution cost of one forward R-MIR instruction, excluding any callee body."]
    fn instr_cost(&self, instr: &Instr) -> u64;

    #[doc = "Active optical depth or clocked hold steps of one forward R-MIR instruction, excluding callee body."]
    fn instr_depth(&self, instr: &Instr) -> u64;

    #[doc = "Execution cost of one 32-bit irreversible burn instruction."]
    fn burn_word_cost(&self) -> u64;

    #[doc = "Active depth or clocked hold steps attributed to one burn instruction."]
    fn burn_depth(&self) -> u64 {
        1
    }

    #[doc = "Per-slot hold or insertion-loss pressure charged per active depth step during pebbling."]
    fn hold_per_slot_step(&self) -> u64 {
        0
    }

    #[doc = "Execution cost of one procedure basic-block end."]
    fn block_end_cost(&self) -> u64 {
        0
    }

    #[doc = "Active depth or clocked work steps of one procedure basic-block end."]
    fn block_end_depth(&self) -> u64 {
        0
    }

    #[doc = "Idle-slot hold and park/wake transition weights for combined pebble-and-park optimization."]
    fn park_weights(&self) -> ParkWeights {
        ParkWeights::disabled()
    }

    #[doc = "Whether callee worst-case pricing aggregates per-class event bounds rather than per-instruction weights."]
    fn uses_event_callees(&self) -> bool {
        false
    }
}

fn static_proc_events(p: &Proc) -> Events {
    p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(Events::default(), |acc, i| {
            acc.plus(Events::of(Oriented::of(i, Dir::Forward)))
        })
}

fn event_work_steps(Events(e): Events) -> u64 {
    e[0].saturating_add(e[1] / WORD_BITS)
        .saturating_add(e[4])
        .saturating_add(e[5])
}

fn static_proc_cost(p: &Proc, model: &dyn TargetCostModel) -> CalleeCost {
    p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(CalleeCost::default(), |acc, i| CalleeCost {
            exec: acc.exec.saturating_add(model.instr_cost(i)),
            depth: acc.depth.saturating_add(model.instr_depth(i)),
        })
}

#[doc = "Map precomputed callee event summaries to target callee costs."]
pub fn callees_from_events(events: &[Events], model: &dyn TargetCostModel) -> Vec<CalleeCost> {
    events
        .iter()
        .map(|&ev| CalleeCost {
            exec: model.events_cost(ev),
            depth: event_work_steps(ev),
        })
        .collect()
}

fn infer_event_callees(m: &Module, model: &dyn TargetCostModel) -> Vec<CalleeCost> {
    if m.procs.is_empty() {
        return Vec::new();
    }
    let events = if wf::check(m).is_ok() {
        let costs = cost::infer(m);
        m.procs
            .iter()
            .zip(costs.procs)
            .map(|(p, w)| w.unwrap_or_else(|_| static_proc_events(p)))
            .collect::<Vec<_>>()
    } else {
        m.procs.iter().map(static_proc_events).collect()
    };
    callees_from_events(&events, model)
}

fn solve_proc_cost(
    m: &Module,
    start: usize,
    writes: &[Vec<bool>],
    model: &dyn TargetCostModel,
    memo: &mut [Option<CalleeCost>],
) {
    let mut stack = vec![start];
    let mut open = vec![false; memo.len()];
    while let Some(&p) = stack.last() {
        if memo[p].is_some() {
            stack.pop();
            continue;
        }
        open[p] = true;
        let mut pending = None;
        let mut cycle = false;
        for blk in &m.procs[p].blocks {
            for i in &blk.body {
                if let Instr::Call { proc: q, .. } = i {
                    let q = *q;
                    if q == p || q >= memo.len() || memo[q].is_some() {
                        continue;
                    }
                    if open[q] {
                        cycle = true;
                    } else if pending.is_none() {
                        pending = Some(q);
                    }
                }
            }
        }
        if cycle {
            memo[p] = Some(static_proc_cost(&m.procs[p], model));
            open[p] = false;
            stack.pop();
        } else if let Some(q) = pending {
            stack.push(q);
        } else {
            let own: Vec<[u64; 2]> = m.procs[p]
                .blocks
                .iter()
                .map(|blk| {
                    let mut exec = model.block_end_cost();
                    let mut depth = model.block_end_depth();
                    for i in &blk.body {
                        exec = exec.saturating_add(model.instr_cost(i));
                        depth = depth.saturating_add(model.instr_depth(i));
                        if let Instr::Call { proc: q, .. } = i
                            && *q != p
                            && let Some(c) = memo.get(*q).and_then(|x| *x)
                        {
                            exec = exec.saturating_add(c.exec);
                            depth = depth.saturating_add(c.depth);
                        }
                    }
                    [exec, depth]
                })
                .collect();
            let solved = cost::worst_self(&m.procs[p], Some((p, Dir::Forward)), writes, &own)
                .map(|[exec, depth]| CalleeCost { exec, depth })
                .unwrap_or_else(|_| static_proc_cost(&m.procs[p], model));
            memo[p] = Some(solved);
            open[p] = false;
            stack.pop();
        }
    }
}

#[doc = "Infer target-weighted worst-case execution cost and active depth for every procedure in `m.procs`."]
pub fn callee_costs(m: &Module, model: &dyn TargetCostModel) -> Vec<CalleeCost> {
    if m.procs.is_empty() {
        return Vec::new();
    }
    if model.uses_event_callees() {
        return infer_event_callees(m, model);
    }
    if wf::check(m).is_err() {
        return m.procs.iter().map(|p| static_proc_cost(p, model)).collect();
    }
    let writes = cost::writes(m);
    let mut memo: Vec<Option<CalleeCost>> = vec![None; m.procs.len()];
    for idx in 0..m.procs.len() {
        solve_proc_cost(m, idx, &writes, model, &mut memo);
    }
    memo.into_iter().map(Option::unwrap_or_default).collect()
}

#[doc = "Execution cost of one instruction in `main`, including its callee cost when it is a call."]
pub fn instr_exec_cost(i: &Instr, model: &dyn TargetCostModel, callees: &[CalleeCost]) -> u64 {
    match i {
        Instr::Call { proc, .. } => {
            let c = callees.get(*proc).copied().unwrap_or_default();
            model.instr_cost(i).saturating_add(c.exec)
        }
        _ => model.instr_cost(i),
    }
}

#[doc = "Active depth or clocked work steps of one instruction in `main`, including its callee depth."]
pub fn instr_active_depth(i: &Instr, model: &dyn TargetCostModel, callees: &[CalleeCost]) -> u64 {
    match i {
        Instr::Call { proc, .. } => {
            let c = callees.get(*proc).copied().unwrap_or_default();
            model.instr_depth(i).saturating_add(c.depth)
        }
        _ => model.instr_depth(i),
    }
}

#[doc = "Total execution cost of `m.main` under `model` using precomputed callee costs."]
pub fn main_exec_cost(m: &Module, model: &dyn TargetCostModel, callees: &[CalleeCost]) -> u64 {
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(0u64, |acc, i| {
            acc.saturating_add(instr_exec_cost(i, model, callees))
        })
}

#[doc = "Total execution plus slot-hold pressure cost of `m.main` under `model` using precomputed callee costs."]
pub fn main_total_cost(m: &Module, model: &dyn TargetCostModel, callees: &[CalleeCost]) -> u64 {
    let slot_hold = (m.vars.len() as u64).saturating_mul(model.hold_per_slot_step());
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(0u64, |acc, i| {
            let exec = instr_exec_cost(i, model, callees);
            let hold = instr_active_depth(i, model, callees).saturating_mul(slot_hold);
            acc.saturating_add(exec.saturating_add(hold))
        })
}

#[doc = "Total target cost of `m.main` under `model`, inferring callee costs automatically."]
pub fn module_cost(m: &Module, model: &dyn TargetCostModel) -> u64 {
    let callees = callee_costs(m, model);
    main_total_cost(m, model, &callees)
}
