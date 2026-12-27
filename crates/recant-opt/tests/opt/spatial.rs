use Objective::*;
use SpatialDomain::*;
use SpatialLink::*;
use audit::{edge, prices, stage};
use recant_opt::spatial_opt::*;

#[path = "../../examples/spatial_opt/audit.rs"]
mod audit;
mod fifo;
mod reports;

#[test]
fn all_dag_shapes_through_six_stages() {
    assert_eq!(audit::check(6), 12192);
}

/// Enumerate complete assignments and then the Cartesian product of
/// legal links. Test inputs use dense topological IDs and ordered edges.
fn brute_force(nodes: &[StageNode], edges: &[DataflowEdge], costs: &LinkCosts) -> [f64; 2] {
    let mut best = [f64::INFINITY; 2];
    let mut domains = [Lal2; 8];
    let mut choices = vec![Vec::new(); edges.len()];
    let count: usize = nodes.iter().map(|n| n.eligible_domains.len()).product();
    for mut assignment in 0..count {
        let mut compute = 0.0;
        let mut latency = [0.0_f64; 8];
        for s in nodes {
            let options = &s.eligible_domains;
            let d = options[assignment % options.len()];
            assignment /= options.len();
            domains[s.id] = d;
            compute += s.stage_energy_pj[d as usize];
            latency[s.id] = s.stage_latency_ps[d as usize];
        }
        for (e, options) in edges.iter().zip(&mut choices) {
            options.clear();
            let (src, dst) = (domains[e.src_stage], domains[e.dst_stage]);
            if src == dst {
                options.push((0.0, 0.0));
            } else {
                let optical = src == Optical || dst == Optical;
                for &link in &e.allowed_links {
                    let p = costs.links[link as usize];
                    let (word, delay) = match (link, optical) {
                        (OpticalWdm, true) => (
                            p.pj_per_word + costs.eoe.pj_per_word,
                            p.latency_ps + costs.eoe.latency_ps,
                        ),
                        (SyncWire | HybridBond | SerDes, false) => (p.pj_per_word, p.latency_ps),
                        _ => continue,
                    };
                    options.push((word * f64::from(e.words_per_batch), delay));
                }
            }
        }
        let plans: usize = choices.iter().map(Vec::len).product();
        for mut plan in 0..plans {
            let mut energy = compute;
            let mut finish = latency;
            for (e, links) in edges.iter().zip(&choices) {
                let (extra, delay) = links[plan % links.len()];
                plan /= links.len();
                energy += extra;
                let end = finish[e.src_stage] + delay + latency[e.dst_stage];
                finish[e.dst_stage] = finish[e.dst_stage].max(end);
            }
            best[0] = best[0].min(energy);
            best[1] = best[1].min(energy * finish.into_iter().fold(0.0, f64::max));
        }
    }
    best
}

fn compare(nodes: &[StageNode], edges: &[DataflowEdge]) {
    let costs = prices();
    let [energy, edp] = brute_force(nodes, edges, &costs);
    let a = optimize(nodes, edges, &costs, MinEnergy).unwrap();
    let b = optimize(nodes, edges, &costs, MinEdp).unwrap();
    assert_eq!(a.energy_pj, energy);
    assert_eq!(b.energy_pj * b.latency_ps, edp);
    for plan in [a, b] {
        for (node, d) in nodes.iter().zip(&plan.domains) {
            assert!(node.eligible_domains.contains(d));
        }
        let mut cuts = plan.cuts.iter();
        for (i, e) in edges.iter().enumerate() {
            if plan.domains[e.src_stage] != plan.domains[e.dst_stage] {
                let cut = cuts.next().unwrap();
                assert_eq!(cut.edge, i);
                assert!(e.allowed_links.contains(&cut.link));
            }
        }
        assert!(cuts.next().is_none());
    }
}

#[test]
fn four_domain_search_matches_every_assignment_and_link_combination() {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for i in 0..8 {
        let mut s = stage(i, &SpatialDomain::ALL);
        s.stage_energy_pj = [2.0, 9.0, 16.0, 32.0];
        s.stage_energy_pj.rotate_left(i % 4);
        s.stage_latency_ps.rotate_right(i % 4);
        nodes.push(s);
        if i > 0 {
            let mut e = edge(i - 1, i);
            e.words_per_batch = (i % 3 + 1) as u32;
            e.allowed_links = vec![HybridBond, OpticalWdm];
            edges.push(e);
        }
        compare(&nodes, &edges);
    }
    for (i, node) in nodes.iter_mut().enumerate() {
        node.eligible_domains = vec![Lal2, if i % 2 == 0 { Optical } else { Rtwo }];
    }
    for e in &mut edges {
        e.allowed_links = SpatialLink::ALL.to_vec();
    }
    edges.extend([edge(0, 2), edge(1, 4), edge(0, 7)]);
    edges.sort_by_key(|e| e.dst_stage);
    compare(&nodes, &edges);
}

#[test]
fn cost_volume_and_critical_path_change_link_choice() {
    let mut nodes = [stage(90, &[Rtwo]), stage(33, &[S2Lal]), stage(7, &[Lal2])];
    let mut edges = [edge(33, 90), edge(7, 90)];
    edges[1].allowed_links = vec![HybridBond, SerDes];
    let solve = |stages: &[StageNode], edges: &[DataflowEdge], objective| {
        optimize(stages, edges, &prices(), objective).unwrap()
    };
    let a = solve(&nodes, &edges, MinEnergy);
    assert_eq!(a.domains, [Rtwo, S2Lal, Lal2]);
    assert_eq!(a.eoe_count(), 0);
    assert_eq!((a.energy_pj, a.latency_ps), (54.0, 27.0));
    assert_eq!((a.cuts[0].link, a.cuts[1].link), (SyncWire, HybridBond));
    nodes[1].stage_energy_pj[1] = 200.0;
    let b = solve(&nodes, &edges, MinEdp);
    assert_eq!((b.cuts[0].link, b.cuts[1].link), (SerDes, HybridBond));
    assert_eq!(b.latency_ps, 13.0);
    edges[0].words_per_batch = 8;
    assert_eq!(solve(&nodes, &edges, MinEnergy).energy_pj, 248.0);
}

#[test]
fn conversion_charged_in_both_directions_even_when_link_is_free() {
    let nodes = [
        stage(0, &[S2Lal]),
        stage(1, &[Optical]),
        stage(2, &[Optical]),
        stage(3, &[Lal2]),
    ];
    let edges = [edge(0, 1), edge(1, 2), edge(2, 3)];
    let mut costs = prices();
    costs.links[OpticalWdm as usize].pj_per_word = 0.0;
    let p = optimize(&nodes, &edges, &costs, MinEnergy).unwrap();
    assert_eq!(p.eoe_count(), 2);
    assert_eq!(p.cuts.len(), 2);
    assert!(
        p.cuts
            .iter()
            .all(|c| c.link == OpticalWdm && c.eoe_pj == 6.0)
    );
    assert_eq!((p.energy_pj, p.latency_ps), (38.0, 23.0));
    costs.eoe.pj_per_word = 0.0;
    assert_eq!(
        optimize(&nodes, &edges, &costs, MinEnergy)
            .unwrap()
            .eoe_count(),
        2
    );
}

#[test]
fn fusion_reprices_neighboring_cuts_and_refuses_incompatible_stages() {
    let mut nodes = [
        stage(0, &[Lal2]),
        stage(1, &[Lal2, Optical]),
        stage(2, &[Optical]),
    ];
    let mut edges = [edge(0, 1), edge(1, 2)];
    edges[1].words_per_batch = 1;
    let advice = advise_fusion(&nodes, &edges, &prices(), MinEnergy, 0).unwrap();
    assert_eq!(advice.fused.domains, [Lal2, Lal2, Optical]);
    assert_eq!(advice.split.domains, [Lal2, Optical, Optical]);
    assert_eq!((advice.link_saved_pj, advice.eoe_saved_pj), (1.5, 4.5));
    assert_eq!(
        (advice.fused.energy_pj, advice.split.energy_pj),
        (28.0, 24.0)
    );
    assert!(advise_fusion(&nodes, &edges, &prices(), MinEnergy, 2).is_err());
    nodes[1].eligible_domains = vec![Optical];
    for i in 0..2 {
        assert!(advise_fusion(&nodes, &edges, &prices(), MinEnergy, i).is_err());
    }
}

#[test]
fn electrical_eligibility_and_global_conversion_penalty_are_binding() {
    let mut nodes = [
        stage(0, &SpatialDomain::ELECTRICAL),
        stage(1, &[Lal2, Optical]),
    ];
    nodes[0].stage_energy_pj[3] = 0.0;
    let edges = [edge(0, 1)];
    let place = |costs: &LinkCosts| optimize(&nodes, &edges, costs, MinEnergy).unwrap().domains;
    let mut costs = prices();
    assert_eq!(place(&costs), [S2Lal, Optical]);
    costs.eoe.pj_per_word = 10.0;
    assert_eq!(place(&costs), [Lal2, Lal2]);
}

#[test]
fn malformed_dags_infeasible_cuts_and_unrepresentable_costs_fail_closed() {
    let bad = |s: &[StageNode], e: &[DataflowEdge], c: &LinkCosts| {
        assert!(optimize(s, e, c, MinEnergy).is_err())
    };
    let stages = [stage(0, &[Lal2]), stage(1, &[Optical])];
    let edges = [edge(0, 1)];
    let c = prices();
    bad(&[], &[], &c);
    bad(&[stages[0].clone(), stages[0].clone()], &[], &c);
    bad(&[stage(1, &[])], &[], &c);
    bad(&stages, &[edge(0, 0)], &c);
    bad(&stages, &[edge(0, 1), edge(1, 0)], &c);
    bad(&stages, &[edge(0, 2)], &c);
    bad(&stages, &[edge(7, 1)], &c);
    let mut invalid = stages.clone();
    invalid[0].words_out = 0;
    bad(&invalid, &[], &c);
    for words in [0, 9] {
        let mut e = edges.clone();
        e[0].words_per_batch = words;
        bad(&stages, &e, &c);
    }
    for links in [vec![], vec![SerDes, SyncWire]] {
        let mut e = edges.clone();
        e[0].allowed_links = links;
        bad(&stages, &e, &c);
    }
    for x in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut nodes = stages.clone();
        nodes[0].stage_energy_pj[2] = x;
        bad(&nodes, &edges, &c);
        nodes = stages.clone();
        nodes[0].stage_latency_ps[0] = x;
        bad(&nodes, &edges, &c);
        let mut costs = c;
        costs.links[1].latency_ps = x;
        bad(&stages, &edges, &costs);
        costs = c;
        costs.eoe.pj_per_word = x;
        bad(&stages, &edges, &costs);
    }
    let mut costs = c;
    costs.eoe.pj_per_word = f64::MAX;
    bad(&stages, &edges, &costs);
    let mut huge = stage(1, &[Lal2]);
    huge.stage_energy_pj[0] = f64::MAX;
    assert!(optimize(&[huge], &[], &c, MinEdp).is_err());
}
