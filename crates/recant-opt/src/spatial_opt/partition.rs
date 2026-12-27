use super::{
    Cut, DataflowEdge, FusionAdvice, LinkCosts, Objective, Partition, SpatialDomain, SpatialLink,
    StageNode,
};
use std::collections::{BTreeMap, VecDeque};

/// Minimize the batch objective by exact branch and bound. Decisions
/// alternate between a stage and all its incoming links in topological
/// order. Nonnegative costs make every prefix a lower bound, even for EDP.
/// Equal scores retain the first complete plan in canonical search order.
pub fn optimize(
    stages: &[StageNode],
    edges: &[DataflowEdge],
    costs: &LinkCosts,
    objective: Objective,
) -> Result<Partition, &'static str> {
    Graph::new(stages, edges, Fabric::Fusible(costs))?.solve(objective, None)
}

/// Reoptimize under both choices for the indexed edge. Refuse the
/// comparison if either constraint makes the graph infeasible.
pub fn advise_fusion(
    stages: &[StageNode],
    edges: &[DataflowEdge],
    costs: &LinkCosts,
    objective: Objective,
    edge: usize,
) -> Result<FusionAdvice, &'static str> {
    if edge >= edges.len() {
        return Err("unknown edge");
    }
    let graph = Graph::new(stages, edges, Fabric::Fusible(costs))?;
    let fused = graph.solve(objective, Some((edge, false)))?;
    let split = graph.solve(objective, Some((edge, true)))?;
    let savings = |price: fn(&Cut) -> f64| {
        split.cuts.iter().map(price).sum::<f64>() - fused.cuts.iter().map(price).sum::<f64>()
    };
    Ok(FusionAdvice {
        eoe_saved_pj: savings(|c| c.eoe_pj),
        link_saved_pj: savings(|c| c.link_pj),
        fused,
        split,
    })
}

/// MIR retains every FIFO, even between regions of the same domain.
/// The caller supplies width, clock and endpoint dependent physical prices.
pub(crate) type PhysicalPrice<'a> =
    dyn Fn(usize, SpatialDomain, SpatialDomain, SpatialLink) -> Option<(Cut, f64)> + 'a;

pub(crate) fn optimize_physical(
    stages: &[StageNode],
    edges: &[DataflowEdge],
    price: &PhysicalPrice<'_>,
    objective: Objective,
) -> Result<(Partition, Vec<usize>), &'static str> {
    if stages.is_empty() && edges.is_empty() {
        return Ok((
            Partition {
                domains: Vec::new(),
                cuts: Vec::new(),
                energy_pj: 0.0,
                latency_ps: 0.0,
            },
            Vec::new(),
        ));
    }
    let graph = Graph::new(stages, edges, Fabric::Physical(price))?;
    let order = graph
        .order
        .iter()
        .filter(|d| d.incoming.is_none())
        .map(|d| d.stage)
        .collect();
    Ok((graph.solve(objective, None)?, order))
}

enum Fabric<'a> {
    Fusible(&'a LinkCosts),
    Physical(&'a PhysicalPrice<'a>),
}

struct Graph<'a> {
    stages: &'a [StageNode],
    edges: &'a [DataflowEdge],
    fabric: Fabric<'a>,
    order: Vec<Decision>,
}

#[derive(Clone, Copy)]
struct Decision {
    stage: usize,
    incoming: Option<(usize, usize)>,
}

fn valid(x: f64) -> bool {
    x.is_finite() && x >= 0.0
}

impl<'a> Graph<'a> {
    fn new(
        stages: &'a [StageNode],
        edges: &'a [DataflowEdge],
        fabric: Fabric<'a>,
    ) -> Result<Self, &'static str> {
        let n = stages.len();
        if n == 0 {
            return Err("empty graph");
        }
        if let Fabric::Fusible(costs) = fabric {
            for price in costs.links.into_iter().chain([costs.eoe]) {
                if !valid(price.pj_per_word) || !valid(price.latency_ps) {
                    return Err("invalid transmission cost");
                }
            }
        }
        let mut ids = BTreeMap::new();
        for (i, stage) in stages.iter().enumerate() {
            if stage.eligible_domains.is_empty()
                || stage.words_out == 0
                || ids.insert(stage.id, i).is_some()
                || !stage.stage_energy_pj.into_iter().all(valid)
                || !stage.stage_latency_ps.into_iter().all(valid)
            {
                return Err("invalid stage");
            }
        }
        let mut incoming = vec![Vec::new(); n];
        let mut outgoing = vec![Vec::new(); n];
        let mut degree = vec![0; n];
        for (i, edge) in edges.iter().enumerate() {
            let src = *ids.get(&edge.src_stage).ok_or("unknown source")?;
            let dst = *ids.get(&edge.dst_stage).ok_or("unknown destination")?;
            if src == dst
                || (edge.words_per_batch == 0 && matches!(fabric, Fabric::Fusible(_)))
                || edge.words_per_batch > stages[src].words_out
                || edge.allowed_links.is_empty()
            {
                return Err("invalid edge");
            }
            incoming[dst].push((i, src));
            outgoing[src].push(dst);
            degree[dst] += 1;
        }
        let mut ready: VecDeque<_> = (0..n).filter(|&i| degree[i] == 0).collect();
        let mut order = Vec::with_capacity(n + edges.len());
        while let Some(stage) = ready.pop_front() {
            order.push(Decision {
                stage,
                incoming: None,
            });
            for &edge in &incoming[stage] {
                order.push(Decision {
                    stage,
                    incoming: Some(edge),
                });
            }
            for &dst in &outgoing[stage] {
                degree[dst] -= 1;
                if degree[dst] == 0 {
                    ready.push_back(dst);
                }
            }
        }
        if order.len() != n + edges.len() {
            return Err("cyclic placement graph");
        }
        Ok(Self {
            stages,
            edges,
            fabric,
            order,
        })
    }

    /// The stack has one frame per decision. Only the current destination's
    /// finish time changes, and each step appends at most one physical cut.
    fn solve(
        &self,
        objective: Objective,
        constraint: Option<(usize, bool)>,
    ) -> Result<Partition, &'static str> {
        let mut path = Path {
            domains: vec![SpatialDomain::Lal2; self.stages.len()],
            finish: vec![0.0; self.stages.len()],
            cuts: Vec::new(),
        };
        let mut stack = vec![Prefix::default()];
        let mut bound = f64::INFINITY;
        let mut best = None;
        while !stack.is_empty() {
            let depth = stack.len() - 1;
            let step = self.order[depth];
            let frame = &mut stack[depth];
            if frame.next == 4 {
                stack.pop();
                continue;
            }
            let choice = frame.next;
            frame.next += 1;
            path.cuts.truncate(frame.cuts);
            path.finish[step.stage] = frame.finish;
            let Some(energy) = self.extend(&mut path, step, choice, constraint) else {
                continue;
            };
            let energy = frame.energy + energy;
            let latency = frame.latency.max(path.finish[step.stage]);
            let score = match objective {
                Objective::MinEnergy => energy,
                Objective::MinEdp => energy * latency,
            };
            if !latency.is_finite() || !score.is_finite() || score >= bound {
                continue;
            }
            if depth + 1 == self.order.len() {
                bound = score;
                best = Some(Partition {
                    domains: path.domains.clone(),
                    cuts: path.cuts.clone(),
                    energy_pj: energy,
                    latency_ps: latency,
                });
            } else {
                stack.push(Prefix {
                    energy,
                    latency,
                    cuts: path.cuts.len(),
                    finish: path.finish[self.order[depth + 1].stage],
                    next: 0,
                });
            }
        }
        let mut plan = best.ok_or("no finite legal placement")?;
        plan.cuts.sort_unstable_by_key(|cut| cut.edge);
        Ok(plan)
    }

    fn extend(
        &self,
        path: &mut Path,
        step: Decision,
        choice: usize,
        constraint: Option<(usize, bool)>,
    ) -> Option<f64> {
        let dst = step.stage;
        let stage = &self.stages[dst];
        let Some((index, src)) = step.incoming else {
            let domain = SpatialDomain::ALL[choice];
            if !stage.eligible_domains.contains(&domain) {
                return None;
            }
            path.domains[dst] = domain;
            path.finish[dst] = stage.stage_latency_ps[choice];
            return Some(stage.stage_energy_pj[choice]);
        };
        let (from, to) = (path.domains[src], path.domains[dst]);
        let split = from != to;
        if constraint == Some((index, !split)) {
            return None;
        }
        let edge = &self.edges[index];
        let (delay, energy) = match self.fabric {
            Fabric::Physical(price) => {
                let link = SpatialLink::ALL[choice];
                if !edge.allowed_links.contains(&link) {
                    return None;
                }
                let checked_price = |link| {
                    price(index, from, to, link).filter(|(cut, delay)| {
                        valid(cut.link_pj) && valid(cut.eoe_pj) && valid(*delay)
                    })
                };
                let (cut, delay) = checked_price(link)?;
                let energy = cut.link_pj + cut.eoe_pj;
                if edge.allowed_links.iter().any(|&other| {
                    if other == link {
                        return false;
                    }
                    let Some((alt, time)) = checked_price(other) else {
                        return false;
                    };
                    let cost = alt.link_pj + alt.eoe_pj;
                    cost <= energy
                        && time <= delay
                        && (cost < energy || time < delay || (other as usize) < choice)
                }) {
                    return None;
                }
                path.cuts.push(cut);
                (delay, energy)
            }
            Fabric::Fusible(costs) if split => {
                let link = SpatialLink::ALL[choice];
                let eoe = (from == SpatialDomain::Optical) != (to == SpatialDomain::Optical);
                if !edge.allowed_links.contains(&link) || (link == SpatialLink::OpticalWdm) != eoe {
                    return None;
                }
                let price = costs.links[choice];
                let words = f64::from(edge.words_per_batch);
                let mut delay = price.latency_ps;
                let mut eoe_pj = 0.0;
                if eoe {
                    delay += costs.eoe.latency_ps;
                    eoe_pj = costs.eoe.pj_per_word * words;
                }
                let link_pj = price.pj_per_word * words;
                path.cuts.push(Cut {
                    edge: index,
                    link,
                    link_pj,
                    eoe_pj,
                    eoe,
                });
                (delay, link_pj + eoe_pj)
            }
            Fabric::Fusible(_) if choice == 0 => (0.0, 0.0),
            Fabric::Fusible(_) => return None,
        };
        if edge.words_per_batch == 0 {
            return Some(energy);
        }
        let end = path.finish[src] + delay + stage.stage_latency_ps[to as usize];
        path.finish[dst] = path.finish[dst].max(end);
        Some(energy)
    }
}

struct Path {
    domains: Vec<SpatialDomain>,
    finish: Vec<f64>,
    cuts: Vec<Cut>,
}

#[derive(Default)]
struct Prefix {
    next: usize,
    cuts: usize,
    finish: f64,
    energy: f64,
    latency: f64,
}
