use SpatialDomain::*;
use recant_opt::spatial_opt::*;

pub(super) fn stage(id: usize, eligible: &[SpatialDomain]) -> StageNode {
    StageNode {
        id,
        name: format!("stage {id}"),
        eligible_domains: eligible.to_vec(),
        stage_energy_pj: [12.0, 10.0, 20.0, 2.0],
        stage_latency_ps: [6.0, 9.0, 3.0, 1.0],
        words_out: 8,
    }
}

pub(super) fn edge(src_stage: usize, dst_stage: usize) -> DataflowEdge {
    DataflowEdge {
        src_stage,
        dst_stage,
        words_per_batch: 4,
        allowed_links: SpatialLink::ALL.to_vec(),
    }
}

pub(super) fn prices() -> LinkCosts {
    let price = |pj_per_word, latency_ps| TransferCost {
        pj_per_word,
        latency_ps,
    };
    LinkCosts {
        links: [
            price(1.0, 15.0),
            price(2.0, 3.0),
            price(3.0, 1.0),
            price(0.5, 1.0),
        ],
        eoe: price(1.5, 2.0),
    }
}

/// Exhaust the four assignments of the two movable stages. All other
/// stages are pinned, and each crossing has exactly one legal medium.
fn reference(nodes: &[StageNode], edges: &[DataflowEdge]) -> [f64; 2] {
    let mut best = [f64::INFINITY; 2];
    for bits in 0..4 {
        let mut domains = [0; 8];
        let mut finish = [0.0_f64; 8];
        let mut energy = 0.0;
        for (i, node) in nodes.iter().enumerate() {
            let d = match i {
                0 => bits & 1,
                1 => bits >> 1,
                _ => i % 2,
            };
            domains[i] = d;
            energy += node.stage_energy_pj[d];
            finish[i] = node.stage_latency_ps[d];
        }
        for edge in edges {
            let (a, b) = (edge.src_stage, edge.dst_stage);
            let crossing = f64::from(domains[a] != domains[b]);
            energy += 4.0 * crossing;
            let end = finish[a] + 15.0 * crossing + nodes[b].stage_latency_ps[domains[b]];
            finish[b] = finish[b].max(end);
        }
        best[0] = best[0].min(energy);
        best[1] = best[1].min(energy * finish.into_iter().fold(0.0, f64::max));
    }
    best
}

/// Every DAG admits this numbering. Group vertices by longest distance
/// from a source. Within each layer sort by predecessor bit mask. Each new
/// layer has a predecessor in the preceding layer, so its masks strictly
/// exceed every mask from earlier layers. Isomorphic duplicates are fine.
fn visit(
    nodes: &[StageNode],
    edges: &mut Vec<DataflowEdge>,
    i: usize,
    lower: usize,
    counts: &mut [u64; 8],
) {
    if i > 0 {
        let (stages, costs) = (&nodes[..i], prices());
        let [energy, edp] = reference(stages, edges);
        let a = optimize(stages, edges, &costs, Objective::MinEnergy).unwrap();
        let b = optimize(stages, edges, &costs, Objective::MinEdp).unwrap();
        assert_eq!(a.energy_pj, energy);
        assert_eq!(b.energy_pj * b.latency_ps, edp);
        counts[i - 1] += 1;
    }
    if i == nodes.len() {
        return;
    }
    let start = edges.len();
    for mask in lower..(1 << i) {
        for src in 0..i {
            if mask & (1 << src) != 0 {
                let mut e = edge(src, i);
                e.allowed_links.truncate(1);
                edges.push(e);
            }
        }
        visit(nodes, edges, i + 1, mask, counts);
        edges.truncate(start);
    }
}

pub(super) fn check(n: usize) -> u64 {
    let mut nodes = Vec::new();
    for i in 0..n {
        let mut node = stage(i, &[Lal2, S2Lal]);
        if i >= 2 {
            node.eligible_domains = vec![SpatialDomain::ALL[i % 2]];
        }
        if i == 0 {
            node.stage_energy_pj.swap(0, 1);
        }
        nodes.push(node);
    }
    let mut counts = [0; 8];
    visit(&nodes, &mut Vec::new(), 0, 0, &mut counts);
    assert_eq!(
        &counts[..n],
        &[1, 2, 7, 44, 516, 11622, 512022, 44588536][..n]
    );
    counts.iter().sum()
}
