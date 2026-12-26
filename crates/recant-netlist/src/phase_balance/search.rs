use super::graph::Graph;
use super::{Loads, PhysicalTargetSpec};
use crate::adiabatic::{AdiabaticNetlist, MAX_CELLS, MAX_STAGES, MAX_WIRES};

struct Placement {
    stages: Vec<usize>,
    depth: usize,
    loads: Loads,
    last: Vec<usize>,
    deadline: Vec<usize>,
}

impl Placement {
    /// Start with an optional common phase offset and slack at the outputs.
    /// Each driver feeds one shared chain to the last reader. Repeated
    /// output ports need their own final buffer.
    fn seed(g: &Graph, n: usize, depth: usize, offset: usize) -> Self {
        let mut loads = Loads::default();
        let mut born = vec![0; g.net.wires.len()];
        let mut last = born.clone();
        let mut deadline = vec![depth; born.len()];
        let mut stages = Vec::with_capacity(g.cells.len());
        for cell in &g.cells {
            let stage = cell.stage + offset;
            stages.push(stage);
            loads.devices[stage % n] += cell.kind.transistor_count(g.net.family);
            for w in &cell.outputs {
                born[w.0] = stage;
            }
            for w in &cell.inputs {
                last[w.0] = last[w.0].max(stage - 1);
            }
        }
        for w in &g.ports {
            if last[w.0] == depth && depth > 0 {
                deadline[w.0] = depth - 1;
                loads.buffers[depth % n] += 1;
            }
            last[w.0] = depth;
        }
        for (start, &end) in born.into_iter().zip(&last) {
            for s in start + 1..=end {
                loads.buffers[s % n] += 1;
            }
        }
        Self {
            stages,
            depth,
            loads,
            last,
            deadline,
        }
    }

    /// Visit readers before drivers. Moving a gate later shortens each
    /// outgoing buffer chain and can extend the incoming shared chains.
    /// Measure both deltas before accepting a move.
    fn retime(&mut self, g: &Graph, spec: &PhysicalTargetSpec, pack: bool) {
        let n = spec.phase_count;
        let mut score = self.loads.assess(spec, self.depth);
        for (i, cell) in g.cells.iter().enumerate().rev() {
            let old = self.stages[i];
            let latest = cell
                .outputs
                .iter()
                .map(|w| self.deadline[w.0])
                .min()
                .unwrap();
            let end = latest.min(old + n - 1);
            let complement = g.undo[i]
                .filter(|_| pack)
                .map(|j| (self.stages[j] + n / 2) % n);
            let mut trial = self.loads;
            let mut best = old;
            let devices = cell.kind.transistor_count(g.net.family);
            for s in old + 1..=end {
                trial.devices[(s - 1) % n] -= devices;
                trial.devices[s % n] += devices;
                for w in &cell.outputs {
                    if self.last[w.0] >= s {
                        trial.buffers[s % n] -= 1;
                    }
                }
                for (pin, w) in cell.inputs.iter().enumerate() {
                    if self.last[w.0] < s - 1 && !cell.inputs[..pin].contains(w) {
                        trial.buffers[(s - 1) % n] += 1;
                    }
                }
                let candidate = trial.assess(spec, self.depth);
                let paired = complement == Some(s % n);
                if paired || (complement != Some(old % n) && candidate.better(score)) {
                    best = s;
                    self.loads = trial;
                    score = candidate;
                    if paired {
                        break;
                    }
                }
            }
            self.stages[i] = best;
            for w in &cell.inputs {
                self.deadline[w.0] = self.deadline[w.0].min(best - 1);
                self.last[w.0] = self.last[w.0].max(best - 1);
            }
        }
    }
}

pub(super) fn choose(
    net: &AdiabaticNetlist,
    spec: &PhysicalTargetSpec,
    base: Loads,
) -> Result<(AdiabaticNetlist, Loads), String> {
    let graph = Graph::new(net);
    let n = spec.phase_count;
    let mut best = base.assess(spec, net.terminal_stage());
    let mut winner = None;
    let has_pairs = graph.undo.iter().any(Option::is_some);
    let nonbuffers = net.metrics.cell_count - net.metrics.buffer_count;
    let fixed_wires = net.metrics.wire_count as u64 - net.metrics.buffer_count;
    let mut consider = |p: &Placement| {
        let score = p.loads.assess(spec, p.depth);
        if score.feasible
            && score.better(best)
            && nonbuffers + score.buffers <= MAX_CELLS as u64
            && fixed_wires + score.buffers <= MAX_WIRES as u64
        {
            best = score;
            winner = Some((p.stages.clone(), p.loads));
        }
    };
    for extra in 0..n {
        let depth = net.terminal_stage() + extra;
        if depth >= MAX_STAGES {
            break;
        }
        let mut p = Placement::seed(&graph, n, depth, 0);
        consider(&p);
        p.retime(&graph, spec, false);
        consider(&p);
        if has_pairs {
            let mut paired = Placement::seed(&graph, n, depth, 0);
            paired.retime(&graph, spec, true);
            consider(&paired);
        }
        if extra > 0 {
            let mut shifted = Placement::seed(&graph, n, depth, extra);
            consider(&shifted);
            shifted.retime(&graph, spec, false);
            consider(&shifted);
        }
    }
    if let Some((stages, loads)) = winner {
        let net = graph
            .build(&stages, best.latency)
            .map_err(|e| e.to_string())?;
        Ok((net, loads))
    } else if best.feasible {
        Ok((net.clone(), base))
    } else {
        Err("no candidate met the skew, capacitance and modulation limits".into())
    }
}
