use super::{DagKernel, DagLiftError as Error, DagPipelineSpec, MAX_DAG_OPS, validate};
use crate::Lifted;
use crate::spatial::LiftError;
use crate::spatial::island::Circuit;
use crate::spatial::lower::{move_word, relocate};
use recant_mir::spatial::{
    ChannelId, ChannelOp, RegionId, RegionProgram, SchedulePolicy, SpatialProgram, SpatialState,
    exec_forward, wf,
};
use std::collections::BTreeMap;

#[doc = "Checked spatial traces and the scalar programs used for independent replay."]
#[derive(Debug)]
pub struct LiftedDag<'a> {
    pub(super) spec: DagPipelineSpec<'a>,
    pub(super) kernels: Vec<Option<Lifted>>,
    pub(super) strides: Vec<usize>,
    pub(super) order: Vec<RegionId>,
    pub(super) program: SpatialProgram,
    schedule: Vec<RegionId>,
}

impl LiftedDag<'_> {
    #[doc = "The verified Law L13 program in declaration order."]
    pub fn program(&self) -> &SpatialProgram {
        &self.program
    }

    #[doc = "The original scalar lift of a compute region."]
    pub fn kernel(&self, id: RegionId) -> Option<&Lifted> {
        self.kernels.get(id.0 as usize)?.as_ref()
    }

    #[doc = "Canonical source with one procedure per FIFO endpoint."]
    pub fn source(&self) -> String {
        crate::spatial::source::emit(&self.program, &self.schedule)
    }
}

struct Budget {
    steps: usize,
    words: usize,
}

impl Budget {
    fn charge(&mut self, steps: usize, words: usize) -> Result<(), Error> {
        self.steps = self.steps.checked_sub(steps).ok_or(Error::Limit)?;
        self.words = self.words.checked_sub(words).ok_or(Error::Limit)?;
        Ok(())
    }
}

fn compute(
    circuit: &Circuit,
    lifted: &Lifted,
    ports: &validate::Ports,
    count: usize,
    budget: &mut Budget,
) -> Result<(Vec<ChannelOp>, usize), Error> {
    let frames = circuit.words.checked_mul(count).ok_or(Error::Limit)?;
    let mut mail = BTreeMap::<ChannelId, usize>::new();
    let mut per = circuit.ops.len();
    for (channel, cost) in ports
        .inputs
        .iter()
        .flatten()
        .map(|id| (id, 3))
        .chain(ports.outputs.iter().flatten().map(|id| (id, 2)))
    {
        let slot = frames.checked_add(mail.len()).ok_or(Error::Limit)?;
        mail.entry(*channel).or_insert(slot);
        per = per.checked_add(cost).ok_or(Error::Limit)?;
    }
    let words = frames.checked_add(mail.len()).ok_or(Error::Limit)?;
    let steps = per.checked_mul(count).ok_or(Error::Limit)?;
    budget.charge(steps, words)?;
    let mut ops = Vec::with_capacity(steps);
    for f in 0..count {
        let base = f * circuit.words;
        for (i, port) in ports.inputs.iter().enumerate() {
            if let Some(channel) = *port {
                let reg = mail[&channel];
                ops.push(ChannelOp::Recv { channel, reg });
                move_word(&mut ops, reg, base + i);
            }
        }
        ops.extend(circuit.ops.iter().map(|&gate| relocate(gate, base)));
        for (&slot, channels) in lifted.outputs.iter().zip(&ports.outputs) {
            for &channel in channels {
                let reg = mail[&channel];
                ops.push(ChannelOp::XorReg {
                    dst: reg,
                    src: base + slot,
                });
                ops.push(ChannelOp::Send { channel, reg });
            }
        }
    }
    Ok((ops, words))
}

#[doc = "Lift each real LLVM module once. Expand finite frames only after graph, ABI and size checks."]
pub fn lift_dag_pipeline<'a>(spec: &DagPipelineSpec<'a>) -> Result<LiftedDag<'a>, Error> {
    let validate::Graph {
        mut topology,
        order,
        register_budget,
    } = validate::graph(spec)?;
    let mut kernels = Vec::new();
    for node in &spec.nodes {
        kernels.push(match node.kernel {
            DagKernel::Llvm { ir, function } => {
                let lifted = crate::lift(ir, function).map_err(|err| {
                    Error::Kernel(LiftError::Lift(node.name.into(), Box::new(err)))
                })?;
                Some(lifted)
            }
            DagKernel::Commit => None,
        });
    }
    let ports = validate::bind(spec, &mut topology, &kernels)?;
    let mut budget = Budget {
        steps: MAX_DAG_OPS,
        words: register_budget,
    };
    let mut regions = Vec::new();
    let mut strides = Vec::new();
    for (i, region) in topology.regions.iter_mut().enumerate() {
        let node = &spec.nodes[i];
        let (ops, size) = if let Some(lifted) = &kernels[i] {
            let circuit = Circuit::compile(lifted, node.name).map_err(Error::Kernel)?;
            strides.push(circuit.words);
            compute(&circuit, lifted, &ports[i], node.firings, &mut budget)?
        } else {
            let channel = ports[i]
                .horizon
                .ok_or_else(|| Error::Horizon(node.name.into()))?;
            let rate = spec.edges[channel.0 as usize].consume_rate;
            let tokens = node.firings.checked_mul(rate).ok_or(Error::Limit)?;
            budget.charge(tokens, tokens)?;
            strides.push(0);
            (vec![ChannelOp::Commit { channel }; tokens], 0)
        };
        region.local_words = size;
        regions.push(RegionProgram {
            region: region.id,
            allows_horizon: ports[i].horizon.is_some(),
            ops,
        });
    }
    let program = SpatialProgram { topology, regions };
    wf::check(&program)?;
    let empty = SpatialState::zeroed(&program.topology)?;
    let schedule = exec_forward(&program, &empty, SchedulePolicy::RoundRobin)?.schedule;
    Ok(LiftedDag {
        spec: spec.clone(),
        kernels,
        strides,
        order,
        program,
        schedule,
    })
}
