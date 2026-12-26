#![doc = "Bidirectional per-target operation breakdown inference and symbolic cost decomposition."]

use super::{CostTerm, ModelProvenance, OpBreakdown, OpCostEntry, SymbolicCost};
use crate::cost::{self, Costs, Unbounded};
use crate::cost_target::Projection;
use crate::interp::Site;
use crate::invert;
use crate::ir::{Dir, FlagOp, Instr, UpdateOp};
use crate::target::{ParkWeights, TargetArch, TargetCostModel, is_nonlinear_update};
use crate::wf::Checked;

pub(super) const COUNT_DIMS: usize = 8;
pub(super) const MODEL_DIMS: usize = 9;
const TOTAL_COST: usize = MODEL_DIMS - 1;
pub(super) const ARCH_COUNT: usize = TargetArch::ALL.len();
pub(super) const ALL_DIMS: usize = COUNT_DIMS + MODEL_DIMS * ARCH_COUNT;
pub(super) const SINGLE_DIMS: usize = COUNT_DIMS + MODEL_DIMS;

#[derive(Clone, Copy)]
pub(crate) struct ModelPricing<'a> {
    model: &'a dyn TargetCostModel,
    hold: u64,
    park: ParkWeights,
}

impl<'a> ModelPricing<'a> {
    pub(crate) fn new(model: &'a dyn TargetCostModel, var_count: usize) -> Self {
        Self {
            model,
            hold: model.hold_per_slot_step().saturating_mul(var_count as u64),
            park: model.park_weights(),
        }
    }

    fn park_switch(&self, op: FlagOp) -> u64 {
        match op {
            FlagOp::Park { z: false } => self.park.park_cost,
            FlagOp::Park { z: true } => self.park.parkz_cost,
            FlagOp::Wake { z: false } => self.park.wake_cost,
            FlagOp::Wake { z: true } => self.park.wakez_cost,
            _ => 0,
        }
    }

    pub(crate) fn total_cost(&self, instr: Option<&Instr>) -> u64 {
        self.costs_of(instr)[TOTAL_COST]
    }

    fn costs_of(&self, instr: Option<&Instr>) -> [u64; MODEL_DIMS] {
        let mut row = [0u64; MODEL_DIMS];
        let (exec, depth, park_cost) = match instr {
            None => {
                let c = self.model.block_end_cost();
                row[2] = c;
                (c, self.model.block_end_depth(), 0)
            }
            Some(i) => {
                let exec = self.model.instr_cost(i);
                let depth = self.model.instr_depth(i);
                let park_cost = match i {
                    Instr::Update { op, e, .. } => {
                        if !matches!(op, UpdateOp::Xor) || is_nonlinear_update(*op, e) {
                            row[0] = exec;
                        } else {
                            row[1] = exec;
                        }
                        0
                    }
                    Instr::Swap { .. } => {
                        row[1] = exec;
                        0
                    }
                    Instr::Mem { .. } => {
                        row[3] = exec;
                        0
                    }
                    Instr::Call { .. } => {
                        row[4] = exec;
                        0
                    }
                    Instr::Flag {
                        op: op @ (FlagOp::Park { .. } | FlagOp::Wake { .. }),
                        ..
                    } => {
                        let p = self.park_switch(*op);
                        row[5] = exec.saturating_add(p);
                        p
                    }
                    Instr::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    } => {
                        row[6] = exec;
                        0
                    }
                    Instr::Flag { op, .. } if op.is_io() => {
                        row[7] = exec;
                        0
                    }
                    Instr::Flag { .. } => 0,
                };
                (exec, depth, park_cost)
            }
        };
        row[TOTAL_COST] = exec
            .saturating_add(depth.saturating_mul(self.hold))
            .saturating_add(park_cost);
        row
    }
}

fn counts_of(instr: Option<&Instr>) -> [u64; COUNT_DIMS] {
    let mut row = [0u64; COUNT_DIMS];
    match instr {
        None => row[2] = 1,
        Some(Instr::Update { op, e, .. }) => {
            if !matches!(op, UpdateOp::Xor) || is_nonlinear_update(*op, e) {
                row[0] = 1;
            } else {
                row[1] = 1;
            }
        }
        Some(Instr::Swap { .. }) => row[1] = 1,
        Some(Instr::Mem { .. }) => row[3] = 1,
        Some(Instr::Call { .. }) => row[4] = 1,
        Some(Instr::Flag {
            op: FlagOp::Park { .. } | FlagOp::Wake { .. },
            ..
        }) => row[5] = 1,
        Some(Instr::Flag {
            op: FlagOp::Burn | FlagOp::Unburn,
            ..
        }) => row[6] = 1,
        Some(Instr::Flag { op, .. }) if op.is_io() => row[7] = 1,
        Some(Instr::Flag { .. }) => {}
    }
    row
}

fn price_breakdown<const N: usize>(models: &[ModelPricing<'_>], instr: Option<&Instr>) -> [u64; N] {
    let mut out = [0u64; N];
    let inv = instr.map(invert::instr);
    let fc = counts_of(instr);
    let bc = counts_of(inv.as_ref());
    for k in 0..COUNT_DIMS {
        out[k] = fc[k].max(bc[k]);
    }
    let (chunks, _) = out[COUNT_DIMS..].as_chunks_mut::<MODEL_DIMS>();
    for (slot, mp) in chunks.iter_mut().zip(models) {
        let f = mp.costs_of(instr);
        let b = mp.costs_of(inv.as_ref());
        for k in 0..MODEL_DIMS {
            slot[k] = f[k].max(b[k]);
        }
    }
    out
}

pub(super) fn infer_breakdown_rows<const N: usize>(
    checked: &Checked<'_>,
    models: &[&dyn TargetCostModel],
) -> Costs<[u64; N]> {
    assert_eq!(N, COUNT_DIMS + MODEL_DIMS * models.len());
    let m = checked.module();
    let pricing: Vec<_> = models
        .iter()
        .map(|&model| ModelPricing::new(model, m.vars.len()))
        .collect();
    let end = price_breakdown::<N>(&pricing, None);
    cost::infer_by(m, &|p, me, writes, callee| {
        let mut own = vec![end; p.blocks.len()];
        for (b, block) in p.blocks.iter().enumerate() {
            for (j, instr) in block.body.iter().enumerate() {
                let mut add = |row: [u64; N]| {
                    for (sum, val) in own[b].iter_mut().zip(row) {
                        *sum = sum.saturating_add(val);
                    }
                };
                add(price_breakdown::<N>(&pricing, Some(instr)));
                if let Instr::Call { proc, .. } = instr
                    && let Some(result) = callee(*proc)
                {
                    add(result.map_err(|_| Unbounded::Callee {
                        site: Site::Instr(b, j),
                        callee: *proc,
                    })?);
                }
            }
        }
        let me = me.map(|id| (id, Dir::Forward));
        cost::worst_dimensions(p, me, writes, &own, COUNT_DIMS)
    })
}

pub(super) fn decode_breakdown(
    counts: &[u64; COUNT_DIMS],
    costs: &[u64; MODEL_DIMS],
) -> (OpBreakdown, u64) {
    let breakdown = OpBreakdown {
        arithmetic: OpCostEntry {
            count: counts[0],
            cost: costs[0],
        },
        xor_swap: OpCostEntry {
            count: counts[1],
            cost: costs[1],
        },
        control: OpCostEntry {
            count: counts[2],
            cost: costs[2],
        },
        memory: OpCostEntry {
            count: counts[3],
            cost: costs[3],
        },
        call_uncall: OpCostEntry {
            count: counts[4],
            cost: costs[4],
        },
        park_wake: OpCostEntry {
            count: counts[5],
            cost: costs[5],
        },
        burn: OpCostEntry {
            count: counts[6],
            cost: costs[6],
        },
        io: OpCostEntry {
            count: counts[7],
            cost: costs[7],
        },
    };
    (breakdown, costs[TOTAL_COST])
}

pub(super) fn provenance_for(arch: TargetArch) -> ModelProvenance {
    match arch {
        TargetArch::PisaT => ModelProvenance {
            arch,
            model_id: "pisa-t.event-class.v1",
            provenance_class: "analytical_cost_model",
            units: "model_cost_units (analytical, unmeasured)",
            notes: "Analytical 32-bit reversible PISA-T event-class model (not measured silicon energy).",
        },
        TargetArch::Adiabatic2Lal => ModelProvenance {
            arch,
            model_id: "adiabatic-2lal.rc-ramp.v1",
            provenance_class: "analytical_cost_model",
            units: "model_cost_units (analytical, unmeasured)",
            notes: "Analytical 2LAL/S2LAL adiabatic ramp and rail-hold model (not measured silicon energy).",
        },
        TargetArch::OpticalMzi => ModelProvenance {
            arch,
            model_id: "optical-mzi.clements-mesh.v1",
            provenance_class: "analytical_cost_model",
            units: "model_cost_units (analytical, unmeasured)",
            notes: "Analytical photonic Clements MZI mesh insertion-loss and O-E-O burn model (not measured optical energy).",
        },
        TargetArch::NativeHost => ModelProvenance {
            arch,
            model_id: "native-host.scalar-latency.v1",
            provenance_class: "analytical_cost_model",
            units: "model_cost_units (analytical, unmeasured)",
            notes: "Analytical irreversible host scalar latency model (not measured CPU power or energy).",
        },
    }
}

pub(super) fn build_symbolic(
    model: &dyn TargetCostModel,
    var_slots: usize,
    projection: Projection,
    breakdown: OpBreakdown,
    total_cost: u64,
) -> SymbolicCost {
    let hold_per_slot_step = model.hold_per_slot_step();
    let pw = model.park_weights();
    let terms = vec![
        CostTerm {
            category: "arithmetic",
            count: breakdown.arithmetic.count,
            weight_formula: "model.instr_cost(arith)".to_string(),
            cost: breakdown.arithmetic.cost,
        },
        CostTerm {
            category: "xor_swap",
            count: breakdown.xor_swap.count,
            weight_formula: "model.instr_cost(xor|swap)".to_string(),
            cost: breakdown.xor_swap.cost,
        },
        CostTerm {
            category: "control",
            count: breakdown.control.count,
            weight_formula: format!("{} * block_end", model.block_end_cost()),
            cost: breakdown.control.cost,
        },
        CostTerm {
            category: "memory",
            count: breakdown.memory.count,
            weight_formula: "model.instr_cost(mem)".to_string(),
            cost: breakdown.memory.cost,
        },
        CostTerm {
            category: "call_uncall",
            count: breakdown.call_uncall.count,
            weight_formula: "model.instr_cost(call|uncall)".to_string(),
            cost: breakdown.call_uncall.cost,
        },
        CostTerm {
            category: "park_wake",
            count: breakdown.park_wake.count,
            weight_formula: format!(
                "park_weights(park={}, wake={}, parkz={}, wakez={})",
                pw.park_cost, pw.wake_cost, pw.parkz_cost, pw.wakez_cost
            ),
            cost: breakdown.park_wake.cost,
        },
        CostTerm {
            category: "burn",
            count: breakdown.burn.count,
            weight_formula: format!("{} * burned_words", model.burn_word_cost()),
            cost: breakdown.burn.cost,
        },
        CostTerm {
            category: "io",
            count: breakdown.io.count,
            weight_formula: "model.instr_cost(io)".to_string(),
            cost: breakdown.io.cost,
        },
        CostTerm {
            category: "slot_hold",
            count: projection.depth,
            weight_formula: format!("{hold_per_slot_step} * {var_slots}_slots * depth"),
            cost: projection.hold_cost,
        },
    ];
    let expression = format!(
        "exec({}) + hold({} * {}_slots * {}_depth = {}) + park_wake({}) => total({}) [analytical]",
        projection.execution_cost,
        hold_per_slot_step,
        var_slots,
        projection.depth,
        projection.hold_cost,
        breakdown.park_wake.cost,
        total_cost
    );
    SymbolicCost {
        expression,
        terms,
        var_slots,
        hold_per_slot_step,
    }
}
