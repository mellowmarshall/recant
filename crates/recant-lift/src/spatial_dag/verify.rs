use super::{DagLiftError as Error, LiftedDag};
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_mir::spatial::{
    ChannelId, ChannelOp, Execution, SchedulePolicy, SpatialError, SpatialProgram, SpatialState,
    exec_backward, exec_forward,
};
use std::collections::BTreeMap;

#[doc = "Differential evidence for a batch, including all scheduling combinations."]
#[derive(Debug, PartialEq, Eq)]
pub struct DagWitness {
    #[doc = "External arguments loaded into zeroed frames."]
    pub initial: SpatialState,
    #[doc = "Round-robin trace, equal to each other policy in state and FIFO logs."]
    pub forward: Execution,
    #[doc = "Unconnected results in node, firing, then ABI order."]
    pub outputs: Vec<u32>,
    #[doc = "Number of complete forward comparisons."]
    pub forwards: usize,
    #[doc = "Policy pairs that restored the full initial image."]
    pub restored: usize,
    #[doc = "Policy pairs that returned the precise irreversible channel."]
    pub refused: usize,
    #[doc = "Policy pairs restored with horizon words retained instead of committed."]
    pub prefix_restored: usize,
}

type Log = BTreeMap<ChannelId, Vec<u32>>;

struct Reference {
    initial: SpatialState,
    terminal: SpatialState,
    transfers: Log,
    committed: Log,
    outputs: Vec<u32>,
}

fn reference(dag: &LiftedDag<'_>, args: &[u32]) -> Result<Reference, Error> {
    let topology = &dag.program.topology;
    let mut initial = SpatialState::zeroed(topology)?;
    let mut args = args.iter();
    let edges = || topology.channels.iter().zip(&dag.spec.edges);
    let mut results = Vec::new();
    for region in &topology.regions {
        let id = region.id;
        let i = id.0 as usize;
        let Some(k) = dag.kernel(id) else { continue };
        let mut external = vec![true; k.inputs.len()];
        for (_, e) in edges().filter(|(ch, _)| ch.dst == id) {
            external[e.sink_port..e.sink_port + e.consume_rate].fill(false);
        }
        let regs = initial.registers.get_mut(&id).ok_or(Error::Mismatch)?;
        for f in 0..dag.spec.nodes[i].firings {
            let base = f * dag.strides[i];
            for (port, &bits) in k.inputs.iter().enumerate() {
                if external[port] {
                    let &word = args.next().ok_or(Error::Inputs)?;
                    if word & !crate::ops::mask(bits) != 0 {
                        return Err(Error::Inputs);
                    }
                    regs[base + port] = word;
                }
            }
            for (port, &slot) in k.outputs.iter().enumerate() {
                if !edges().any(|(ch, e)| {
                    ch.src == id && (e.source_port..e.source_port + e.produce_rate).contains(&port)
                }) {
                    results.push((id, base + slot));
                }
            }
        }
    }
    if args.next().is_some() {
        return Err(Error::Inputs);
    }
    let mut terminal = initial.clone();
    let mut transfers = Log::new();
    let mut committed = Log::new();
    for &id in &dag.order {
        let i = id.0 as usize;
        let Some(k) = dag.kernel(id) else {
            for (ch, _) in edges().filter(|(ch, _)| ch.dst == id) {
                let log = transfers.get(&ch.id).ok_or(Error::Mismatch)?;
                committed.insert(ch.id, log.clone());
            }
            continue;
        };
        let fail = || Error::Reference(topology.regions[i].name.clone());
        let checked = k.checked().map_err(|_| fail())?;
        let run = |dir, store: &[u32]| {
            interp::run(&checked, dir, crate::FUEL, 0, store).map_err(|_| fail())
        };
        let regs = terminal.registers.get_mut(&id).ok_or(Error::Mismatch)?;
        for f in 0..dag.spec.nodes[i].firings {
            let base = f * dag.strides[i];
            let frame = &mut regs[base..base + k.module.vars.len()];
            for (ch, e) in edges().filter(|(ch, _)| ch.dst == id) {
                let start = f * e.consume_rate;
                let words = transfers
                    .get(&ch.id)
                    .and_then(|stream| stream.get(start..start + e.consume_rate))
                    .ok_or(Error::Mismatch)?;
                frame[e.sink_port..e.sink_port + e.consume_rate].copy_from_slice(words);
            }
            let end = run(Dir::Forward, frame)?;
            if run(Dir::Backward, &end)? != frame {
                return Err(fail());
            }
            frame.copy_from_slice(&end);
            for (ch, e) in edges().filter(|(ch, _)| ch.src == id) {
                let slots = &k.outputs[e.source_port..e.source_port + e.produce_rate];
                transfers
                    .entry(ch.id)
                    .or_default()
                    .extend(slots.iter().map(|&slot| end[slot]));
            }
        }
    }
    let outputs = results
        .into_iter()
        .map(|(id, slot)| terminal.registers[&id][slot])
        .collect();
    Ok(Reference {
        initial,
        terminal,
        transfers,
        committed,
        outputs,
    })
}

#[derive(Default)]
struct Counts {
    forwards: usize,
    restored: usize,
    refused: usize,
}

fn matrix(program: &SpatialProgram, expected: &Reference) -> Result<(Execution, Counts), Error> {
    let mut witness = None;
    let mut counts = Counts::default();
    let horizon = program.topology.regions.iter().find_map(|r| {
        program
            .topology
            .channels
            .iter()
            .find(|ch| ch.dst == r.id && expected.committed.contains_key(&ch.id))
            .map(|ch| ch.id)
    });
    for forward in SchedulePolicy::ALL {
        let run = exec_forward(program, &expected.initial, forward)?;
        if run.state != expected.terminal
            || run.transfers != expected.transfers
            || run.committed != expected.committed
        {
            return Err(Error::Mismatch);
        }
        counts.forwards += 1;
        for backward in SchedulePolicy::ALL {
            let inverse = exec_backward(program, &run.state, backward);
            if let Some(channel) = horizon {
                if inverse != Err(SpatialError::IrreversibleCommit(channel)) {
                    return Err(Error::Mismatch);
                }
                counts.refused += 1;
            } else {
                let back = inverse?;
                if back.state != expected.initial
                    || !back.committed.is_empty()
                    || back.transfers.len() != expected.transfers.len()
                    || expected.transfers.iter().any(|(id, words)| {
                        back.transfers
                            .get(id)
                            .is_none_or(|log| log.iter().ne(words.iter().rev()))
                    })
                {
                    return Err(Error::Mismatch);
                }
                counts.restored += 1;
            }
        }
        if forward == SchedulePolicy::RoundRobin {
            witness = Some(run);
        }
    }
    Ok((witness.ok_or(Error::Mismatch)?, counts))
}

#[doc = "Compare all policies to scalar R-MIR replay in dependency order. For an irreversible graph, also check the entire reversible computation by capturing the outgoing words in fresh sink registers."]
pub fn verify_dag_pipeline(dag: &LiftedDag<'_>, args: &[u32]) -> Result<DagWitness, Error> {
    let mut expected = reference(dag, args)?;
    let (forward, counts) = matrix(&dag.program, &expected)?;
    let mut witness = DagWitness {
        initial: expected.initial.clone(),
        forward,
        outputs: std::mem::take(&mut expected.outputs),
        forwards: counts.forwards,
        restored: counts.restored,
        refused: counts.refused,
        prefix_restored: 0,
    };
    if !expected.committed.is_empty() {
        let mut prefix = dag.program.clone();
        for (channel, words) in std::mem::take(&mut expected.committed) {
            let id = prefix.topology.channels[channel.0 as usize].dst;
            let i = id.0 as usize;
            prefix.topology.regions[i].local_words = words.len();
            let sink = &mut prefix.regions[i];
            sink.allows_horizon = false;
            sink.ops = (0..words.len())
                .map(|reg| ChannelOp::Recv { channel, reg })
                .collect();
            expected.initial.registers.insert(id, vec![0; words.len()]);
            expected.terminal.registers.insert(id, words);
        }
        witness.prefix_restored = matrix(&prefix, &expected)?.1.restored;
    }
    Ok(witness)
}
