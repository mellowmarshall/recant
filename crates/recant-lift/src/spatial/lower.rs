use super::island::Circuit;
use super::validate::Graph;
use super::{Frontend, LiftError as Error, Pipeline};
use crate::{Lifted, target::Target};
use recant_mir::spatial::{
    ChannelId, ChannelOp, RegionId, RegionProgram, SchedulePolicy, SpatialProgram, SpatialState,
    exec_forward,
};
use std::collections::BTreeMap;

pub(super) const MAX_STEPS: usize = 1 << 20;

/// The original scalar lift and its layout inside a region. A retained
/// receive is provenance for the inverse, never an input to a later firing.
#[derive(Clone, Debug)]
pub struct Island {
    /// LLVM function name.
    pub function: String,
    /// Target read from the gated module.
    pub target: Target,
    /// Checked compute-copy-uncompute program before spatial lowering.
    pub lifted: Lifted,
    /// Number of independent executions.
    pub firings: usize,
    /// Register stride, including any word-machine temporaries.
    pub frame_words: usize,
    /// Argument channels, with None for network inputs.
    pub inputs: Vec<Option<ChannelId>>,
    /// Result channels, with None for network outputs.
    pub outputs: Vec<Option<ChannelId>>,
}

/// A closed network with its scalar provenance and a legal empty-FIFO schedule.
#[derive(Clone, Debug)]
pub struct LiftedPipeline {
    pub(super) program: SpatialProgram,
    pub(super) islands: Vec<Island>,
    pub(super) order: Vec<RegionId>,
    pub(super) schedule: Vec<RegionId>,
}

impl LiftedPipeline {
    /// The same program can be executed under any MIR scheduling policy.
    pub fn program(&self) -> &SpatialProgram {
        &self.program
    }

    /// Scalar provenance in region declaration order.
    pub fn islands(&self) -> &[Island] {
        &self.islands
    }

    /// Owner of each scheduled step in the emitted program.
    pub fn schedule(&self) -> &[RegionId] {
        &self.schedule
    }
}

/// Lift all stages through the copy lifter. Only straight-line scalar R-MIR
/// expressible with reversible spatial gates is admitted. A finite traversal
/// expands at most 2^20 steps and 2^20 local words across all regions.
pub fn lift_pipeline(spec: &Pipeline<'_>) -> Result<LiftedPipeline, Error> {
    let mut graph = Graph::new(spec)?;
    let mut islands = Vec::new();
    let mut circuits = Vec::new();
    let mut remaining = MAX_STEPS;
    for (i, stage) in spec.stages.iter().enumerate() {
        let id = graph.topology.regions[i].id;
        let name = stage.function;
        let lift = || -> Result<_, crate::Error> {
            match stage.frontend {
                Frontend::Rust => {
                    let g = crate::gate(stage.ir).map_err(|e| crate::gate_text::error(name, e))?;
                    Ok((crate::lift_copy_gated(&g, name)?, g.target()))
                }
                Frontend::Clang => Ok((crate::lift_clang_copy(stage.ir, name)?, Target::Riscv32)),
            }
        };
        let (lifted, target) = lift().map_err(|e| Error::Lift(stage.name.into(), Box::new(e)))?;
        let inputs = graph.ports(id, stage, &lifted.inputs, false)?;
        let outputs = graph.ports(id, stage, &lifted.out_widths, true)?;
        let circuit = Circuit::compile(&lifted, stage.name)?;
        remaining = remaining
            .checked_sub(circuit.ops.len())
            .ok_or(Error::Limit)?;
        islands.push(Island {
            function: name.into(),
            target,
            lifted,
            firings: stage.firings,
            frame_words: circuit.words,
            inputs,
            outputs,
        });
        circuits.push(circuit);
    }
    graph.balanced()?;
    let mut regions = Vec::new();
    let mut steps = 0;
    let mut words = 0;
    for ((region, island), circuit) in graph
        .topology
        .regions
        .iter_mut()
        .zip(&islands)
        .zip(circuits)
    {
        let mut mailboxes = BTreeMap::new();
        let frames = island
            .frame_words
            .checked_mul(island.firings)
            .ok_or(Error::Limit)?;
        if frames > MAX_STEPS - words {
            return Err(Error::Limit);
        }
        let mut transfers = 0;
        for &id in island.inputs.iter().chain(&island.outputs).flatten() {
            let next = frames + mailboxes.len();
            mailboxes.entry(id).or_insert(next);
            transfers += 1;
        }
        region.local_words = frames + mailboxes.len();
        words += region.local_words;
        let per = circuit.ops.len() + transfers * 3;
        if words > MAX_STEPS || per > (MAX_STEPS - steps) / island.firings {
            return Err(Error::Limit);
        }
        steps += per * island.firings;
        let mut ops = Vec::with_capacity(per * island.firings);
        for firing in 0..island.firings {
            let base = firing * island.frame_words;
            for (slot, input) in island.inputs.iter().enumerate() {
                if let Some(&channel) = input.as_ref() {
                    let reg = mailboxes[&channel];
                    ops.push(ChannelOp::Recv { channel, reg });
                    move_word(&mut ops, reg, base + slot);
                }
            }
            ops.extend(circuit.ops.iter().map(|&op| relocate(op, base)));
            for (&slot, output) in island.lifted.outputs.iter().zip(&island.outputs) {
                if let Some(&channel) = output.as_ref() {
                    let reg = mailboxes[&channel];
                    move_word(&mut ops, base + slot, reg);
                    ops.push(ChannelOp::Send { channel, reg });
                }
            }
        }
        regions.push(RegionProgram {
            region: region.id,
            allows_horizon: false,
            ops,
        });
    }
    graph
        .topology
        .channels
        .iter()
        .try_fold(words as u32, |total, ch| {
            total.checked_add(ch.capacity as u32).ok_or(Error::Limit)
        })?;
    let program = SpatialProgram {
        topology: graph.topology,
        regions,
    };
    let empty = SpatialState::zeroed(&program.topology)?;
    let schedule = exec_forward(&program, &empty, SchedulePolicy::RoundRobin)?.schedule;
    Ok(LiftedPipeline {
        program,
        islands,
        order: graph.order,
        schedule,
    })
}

pub(crate) fn move_word(ops: &mut Vec<ChannelOp>, src: usize, dst: usize) {
    ops.push(ChannelOp::XorReg { dst, src });
    ops.push(ChannelOp::XorReg { dst: src, src: dst });
}

pub(crate) fn relocate(op: ChannelOp, base: usize) -> ChannelOp {
    use ChannelOp::*;
    match op {
        XorReg { dst, src } => XorReg {
            dst: base + dst,
            src: base + src,
        },
        AddImm { reg, imm } => AddImm {
            reg: base + reg,
            imm,
        },
        RotlImm { reg, bits } => RotlImm {
            reg: base + reg,
            bits,
        },
        _ => unreachable!("only local gates in a compiled circuit"),
    }
}
