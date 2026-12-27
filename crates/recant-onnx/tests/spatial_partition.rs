//! Differential checks from quantized model kernels through PISA-T.
#[path = "../fixtures/partitions.rs"]
mod partitions;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir;
use recant_mir::spatial::{self, ChannelOp, LinkKind, SchedulePolicy, SpatialState};
use recant_onnx::spatial_partition::{
    Edge, Graph, MAX_EDGES, MAX_STAGES, Network, Plan, Policy, encode_mixer_onnx,
    report::{self, Case},
};
use recant_syntax::spatial::Operation;

const CHAIN: &[u8] = include_bytes!("../data/chain_probe_qdq.onnx");
const INPUT: [i32; 6] = [8, 73, 77, -82, -123, -24];
const MIX: [i32; 8] = [127, -128, 3, 2, 127, -128, 3, 1];

fn optimum(graph: &Graph, plan: &Plan) {
    let n = graph.stages.len();
    let k = plan.islands.len();
    let mut best = (u64::MAX, u64::MAX, usize::MAX);
    for mask in 0usize..1 << (n - 1) {
        if mask.count_ones() as usize + 1 != k {
            continue;
        }
        let owner = |stage: usize| (mask & ((1 << stage) - 1)).count_ones() as usize;
        let mut load = vec![0; k];
        for (i, s) in graph.stages.iter().enumerate() {
            load[owner(i)] += s.ops;
        }
        let cost = graph
            .edges
            .iter()
            .filter(|e| owner(e.src) != owner(e.dst))
            .map(|e| e.words as u64 * e.word_bits as u64)
            .sum::<u64>();
        best = best.min((*load.iter().max().unwrap(), cost, mask));
    }
    let mut actual = 0;
    for island in &plan.islands[1..] {
        actual |= 1 << (island.stages[0] - 1);
    }
    assert_eq!((plan.max_ops, plan.cut_bits, actual), best);
    assert_eq!(
        plan.islands
            .iter()
            .flat_map(|s| s.stages.clone())
            .collect::<Vec<_>>(),
        (0..n).collect::<Vec<_>>()
    );
    for island in &plan.islands {
        assert_eq!(
            island.ops,
            island.stages.iter().map(|&i| graph.stages[i].ops).sum()
        );
        assert_eq!(
            island.state_words,
            island
                .stages
                .iter()
                .map(|&i| graph.stages[i].state_words)
                .sum()
        );
    }
    assert_eq!(
        plan.max_ops,
        plan.islands.iter().map(|s| s.ops).max().unwrap()
    );
    let total = graph.stages.iter().map(|s| s.ops).sum::<u64>();
    assert!((plan.balance() - total as f64 / (k as u64 * plan.max_ops) as f64).abs() < 1e-12);
}

#[test]
fn every_island_count_through_pisa_t() {
    partitions::each(|name, net, x| {
        let (stages, edges, total) = match name {
            "baby_jev" => (7, 8, 79016),
            "rev_transformer" => (8, 9, 145278),
            "conv_residual" => (5, 5, 289165),
            "mlp_mixer" => (6, 7, 30355),
            _ => unreachable!(),
        };
        assert_eq!(
            (net.graph().stages.len(), net.graph().edges.len()),
            (stages, edges)
        );
        assert_eq!(net.graph().stages.iter().map(|s| s.ops).sum::<u64>(), total);
        for k in 1..=net.graph().stages.len() {
            let p = net.emit(k, Policy::default())?;
            optimum(net.graph(), p.plan());
            assert_eq!(p.plan(), &net.graph().partition(k, Policy::default())?);
            assert!(p.source().starts_with("edition \"2028\"\n"));
            let ast = recant_syntax::spatial::parse(p.source()).unwrap();
            assert_eq!(ast.regions.len(), k);
            assert_eq!(ast.channels.len(), p.plan().links.len());
            assert_eq!(p.spatial().topology.regions.len(), k);
            assert_eq!(p.spatial().topology.channels.len(), ast.channels.len());
            let run = p.verify(x)?;
            for (id, (index, l)) in p.plan().links.iter().enumerate() {
                let e = &net.graph().edges[*index];
                let ch = &p.spatial().topology.channels[id];
                assert_eq!(ch.name, e.name);
                assert_eq!((ch.src.0 as usize, ch.dst.0 as usize), (l.src, l.dst));
                assert_eq!(ch.link, l.medium);
                assert_eq!(ch.word_bits, 32);
                assert_eq!(ch.capacity, l.capacity);
                assert!((1..=32).contains(&l.capacity));
                assert!(e.words.is_multiple_of(l.capacity));
                assert!(run.transfers[id] >= e.words);
                let sites = &ast.channels[id].sites;
                assert_eq!(sites.len(), 2);
                for op in [Operation::Send, Operation::Recv] {
                    assert!(sites.iter().any(|s| s.operation == op));
                }
            }
            assert_eq!(run.forward_steps, run.backward_steps);
            assert_eq!(
                run.stage_ops,
                net.graph().stages.iter().map(|s| s.ops).collect::<Vec<_>>()
            );
            if name == "mlp_mixer" {
                assert_eq!(run.output, [118, -70, -55, 85, 117, -68, -53, 85]);
            }
            if name == "conv_residual" {
                assert_eq!(run.output, partitions::residual_row().1);
            }
            let (start, want) = p.stores(x)?;
            let checked = recant_mir::wf::check(p.module()).unwrap();
            let code = recant_backend::compile_mem(&checked, p.memory().len() as u32).unwrap();
            let execute = |s: &[u32], d| match code.run(code.load(s, d), 100_000_000) {
                Outcome::Done(words) => words,
                other => panic!("emulator stopped {other:?}"),
            };
            let end = execute(&start, Dir::Forward);
            assert_eq!(end, want);
            assert_eq!(execute(&end, Dir::Backward), start);
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn optimal_chain_and_live_ort_transport() {
    let row = include_str!("../data/conv_tie_probe_ort.tsv")
        .lines()
        .filter(|s| !s.starts_with('#'))
        .nth(1)
        .unwrap();
    let activations: Vec<Vec<i32>> = row
        .split('\t')
        .skip(4)
        .take(6)
        .map(|s| s.split(',').map(|v| v.parse().unwrap()).collect())
        .collect();
    let net = Network::qdq(
        include_bytes!("../data/conv_tie_probe.onnx"),
        &activations[0],
    )
    .unwrap();
    let graph = net.graph();
    assert_eq!(graph.stages.len(), 5);
    assert_eq!(
        graph.edges.iter().map(|e| e.words).collect::<Vec<_>>(),
        [36, 24, 12, 12]
    );
    for k in 1..=5 {
        let policy = Policy {
            max_depth: 3,
            ..Policy::default()
        };
        let p = net.emit(k, policy).unwrap();
        optimum(graph, p.plan());
        let run = p.verify(&activations[0]).unwrap();
        assert_eq!(run.output, activations[5]);
        let transport = p.spatial();
        let mut initial = SpatialState::zeroed(&transport.topology).unwrap();
        let mut expected = initial.clone();
        for body in &transport.regions {
            let mut cursor = vec![0; transport.topology.channels.len()];
            for &op in &body.ops {
                let (channel, reg, state) = match op {
                    ChannelOp::Send { channel, reg } => (channel, reg, &mut initial),
                    ChannelOp::Recv { channel, reg } => (channel, reg, &mut expected),
                    _ => panic!("wrong channel operation"),
                };
                let id = channel.0 as usize;
                let e = &graph.edges[p.plan().links[id].0];
                let word = activations[e.src + 1][cursor[id]];
                state.registers.get_mut(&body.region).unwrap()[reg] = word as u32;
                cursor[id] += 1;
            }
        }
        let end = spatial::verify_schedule_invariance(transport, &initial).unwrap();
        assert_eq!(end.state, expected);
        for c in &transport.topology.channels {
            assert_eq!(c.capacity, 2);
            let edge = &graph.edges[p.plan().links[c.id.0 as usize].0];
            assert_eq!(end.transfers[&c.id].len(), edge.words);
            assert_eq!(run.transfers[c.id.0 as usize], 2 * edge.words);
        }
        for policy in SchedulePolicy::ALL {
            assert_eq!(
                spatial::exec_backward(transport, &end.state, policy)
                    .unwrap()
                    .state,
                initial
            );
        }
    }
}

#[test]
fn mixer_skip_costs_and_hops() {
    let net = Network::qdq(&partitions::mixer(), &MIX).unwrap();
    let g = net.graph();
    let (ops, states): (Vec<_>, Vec<_>) = g.stages.iter().map(|s| (s.ops, s.state_words)).unzip();
    assert_eq!(ops, [6408, 8388, 502, 6396, 8428, 233]);
    assert_eq!(states, [50, 26, 8235, 26, 26, 8219]);
    assert_eq!(
        g.edges.iter().map(|e| (e.src, e.dst)).collect::<Vec<_>>(),
        [(0, 1), (1, 2), (0, 2), (2, 3), (3, 4), (4, 5), (2, 5)]
    );
    for k in 1..=6 {
        let plan = g.partition(k, Policy::default()).unwrap();
        optimum(g, &plan);
        assert_eq!(plan.cut_bits, plan.links.len() as u64 * 64);
    }
    let mixer = net.emit(6, Policy::default()).unwrap();
    let run = mixer.verify(&MIX).unwrap();
    assert_eq!(run.output, [118, -70, -55, 85, 117, -68, -53, 85]);
    let plan = g.partition(6, Policy::default()).unwrap();
    assert_eq!(plan.links[2].1.medium, LinkKind::SerDes);
    assert_eq!(plan.links[6].1.medium, LinkKind::OpticalWdm);
    let mut shuffled = g.clone();
    shuffled.stages.reverse();
    for e in &mut shuffled.edges {
        e.src = 5 - e.src;
        e.dst = 5 - e.dst;
    }
    let reversed = shuffled.partition(6, Policy::default()).unwrap();
    assert_eq!(reversed.links, plan.links);
    assert_eq!(
        reversed.islands.iter().map(|i| i.ops).collect::<Vec<_>>(),
        ops
    );
}

#[test]
fn threshold_boundaries_and_one_word_streams() {
    let net = Network::qdq(CHAIN, &INPUT).unwrap();
    let g = net.graph();
    assert_eq!(g.edges.len(), 1);
    assert_eq!((g.edges[0].words, g.edges[0].word_bits), (5, 8));
    for (wire_bits, bond_bits, serial_bits, kind) in [
        (40, 41, 42, LinkKind::SyncWire),
        (1, 40, 41, LinkKind::HybridBond),
        (1, 2, 40, LinkKind::SerDes),
        (1, 2, 39, LinkKind::OpticalWdm),
    ] {
        let policy = Policy {
            wire_bits,
            bond_bits,
            serial_bits,
            max_depth: 1,
        };
        let p = net.emit(2, policy).unwrap();
        assert_eq!(p.plan().links[0].1.medium, kind);
        assert_eq!(p.plan().cut_bits, 40);
        assert_eq!(p.spatial().topology.channels[0].capacity, 1);
        assert!(p.source().contains(&format!(
            "Stream<u32, 1> from Island0 to Island1 via {}",
            kind.name()
        )));
        let run = p.verify(&INPUT).unwrap();
        assert_eq!(run.output, [3, 59, -65]);
        assert_eq!(run.transfers, [10]);
    }
}

#[test]
fn stage_limit_on_connected_graphs() {
    let mut graph = Network::qdq(CHAIN, &INPUT).unwrap().graph().clone();
    graph.stages.resize(MAX_STAGES + 1, graph.stages[0].clone());
    graph.edges = (1..=MAX_STAGES)
        .map(|dst| Edge {
            src: dst - 1,
            dst,
            ..graph.edges[0].clone()
        })
        .collect();
    assert_eq!(
        graph.partition(2, Policy::default()).unwrap_err(),
        "graph exceeds stage limit"
    );
    graph.stages.pop();
    graph.edges.pop();
    graph.partition(2, Policy::default()).unwrap();
}

#[test]
fn edge_limit_on_parallel_tensors() {
    let mut graph = Network::qdq(CHAIN, &INPUT).unwrap().graph().clone();
    graph.edges.resize(MAX_EDGES, graph.edges[0].clone());
    let plan = graph.partition(2, Policy::default()).unwrap();
    assert_eq!(plan.links.len(), MAX_EDGES);
    graph.edges.push(graph.edges[0].clone());
    assert_eq!(
        graph.partition(2, Policy::default()).unwrap_err(),
        "graph exceeds edge limit"
    );
}

#[test]
fn invalid_graphs_and_policies() {
    let net = Network::qdq(CHAIN, &INPUT).unwrap();
    let graph = net.graph();
    let p = Policy::default();
    for k in [0, 3, usize::MAX] {
        assert!(net.emit(k, p).is_err());
    }
    for bad in [
        Policy { max_depth: 0, ..p },
        Policy {
            max_depth: usize::MAX,
            ..p
        },
        Policy { wire_bits: 0, ..p },
        Policy {
            wire_bits: p.bond_bits,
            ..p
        },
        Policy {
            wire_bits: p.bond_bits + 1,
            ..p
        },
        Policy {
            bond_bits: p.serial_bits,
            ..p
        },
        Policy {
            bond_bits: p.serial_bits + 1,
            ..p
        },
        Policy {
            serial_bits: 0,
            ..p
        },
    ] {
        assert!(net.emit(2, bad).is_err());
    }
    let reject = |mutation: fn(&mut Graph), reason: &str| {
        let mut g = graph.clone();
        mutation(&mut g);
        assert_eq!(g.partition(1, p).unwrap_err(), reason);
    };
    reject(|g| g.edges.clear(), "disconnected graph");
    reject(
        |g| {
            let mut e = g.edges[0].clone();
            std::mem::swap(&mut e.src, &mut e.dst);
            g.edges.push(e);
        },
        "cyclic graph",
    );
    reject(|g| g.edges[0].words = 0, "invalid activation tensor");
    reject(|g| g.edges[0].src = 2, "invalid activation tensor");
    reject(|g| g.edges[0].dst = 2, "invalid activation tensor");
    reject(|g| g.edges[0].word_bits = 0, "invalid activation tensor");
    reject(|g| g.edges[0].word_bits = 33, "invalid activation tensor");
    reject(
        |g| g.edges[0].words = usize::MAX,
        "activation bit count overflow",
    );
    reject(|g| g.stages[0].ops = 0, "empty compute stage");
    reject(|g| g.stages[0].ops = u64::MAX, "load overflow");
    reject(|g| g.stages[0].state_words = usize::MAX, "state overflow");
}

#[test]
fn invalid_inputs_and_law_l13() {
    assert!(Network::qdq(&CHAIN[..16], &INPUT).is_err());
    for (t, c) in [(0, 4), (4, 0), (usize::MAX, 2), (1, 1), (513, 1)] {
        assert!(encode_mixer_onnx(t, c, [&[]; 2], [&[]; 2]).is_err());
    }
    let net = Network::qdq(CHAIN, &INPUT).unwrap();
    let p = net.emit(2, Policy::default()).unwrap();
    for bad in [&INPUT[..5], &[-129; 6], &[128; 6]] {
        assert!(p.verify(bad).is_err());
    }
    for (old, new, code) in [
        ("edition \"2028\"", "", "R-SPT-001"),
        ("to Island1", "to Island2", "R-SPT-002"),
        ("Stream<u32, 5>", "Stream<u32, 0>", "R-SPT-003"),
        ("via wire", "via nope", "R-SPT-003"),
        (
            "from Island0 to Island1",
            "from Island1 to Island0",
            "R-SPT-004",
        ),
        ("Stream<u32, 5>", "Stream<u32, 4>", "R-SPT-007"),
    ] {
        let source = p.source().replacen(old, new, 1);
        let error = recant_syntax::parse_checked(&source).unwrap_err();
        assert_eq!(error[0].code.id(), code);
    }
}

#[test]
fn byte_identical_reports() {
    let name = "<&>mix|`\\\"\r\n\t\u{1f}λ";
    let net = Network::qdq(CHAIN, &INPUT).unwrap();
    let render = || {
        let p = net.emit(2, Policy::default()).unwrap();
        assert!(Case::run(name, &p, &[]).is_err());
        let cases = [Case::run(name, &p, &[&INPUT, &[-128; 6]]).unwrap()];
        (
            p.source().to_string(),
            report::json(&cases),
            report::markdown(&cases),
        )
    };
    let evidence = render();
    assert_eq!(evidence, render());
    let (_, json, md) = evidence;
    assert!(json.contains(r#""model":"<&>mix|`\\\"\r\n\t\u001fλ""#));
    assert!(!json.trim_end().chars().any(char::is_control));
    assert!(json.contains(r#""cut_bits":40,"forward_parity":true,"backward_parity":true"#));
    assert!(json.contains(
        r#""words":5,"word_bits":8,"medium":"wire","capacity":5,"traversals_in_words":10"#
    ));
    assert!(json.contains(r#""output":[3,59,-65]"#));
    assert!(md.contains(r#"&lt;&amp;&gt;mix\|\`\\"\r\n\u0009\u001fλ"#));
    assert!(md.contains("| 40 | 1 | 0 | 0 | 0 | true | true |"));
    assert!(md.contains("| 5 | 8 | wire | 5 |"));
}

#[test]
fn pool_and_view_probe_at_three_islands() {
    let row = include_str!("../data/pool_view_probe_ort.tsv")
        .lines()
        .filter(|s| !s.starts_with('#'))
        .nth(1)
        .unwrap();
    let cols: Vec<_> = row.split('\t').collect();
    let decode = |i: usize| {
        cols[i]
            .split(',')
            .map(|v| v.parse::<i32>().unwrap())
            .collect::<Vec<_>>()
    };
    let x = decode(4);
    let net = Network::qdq(include_bytes!("../data/pool_view_probe.onnx"), &x).unwrap();
    let p = net.emit(3, Policy::default()).unwrap();
    optimum(net.graph(), p.plan());
    assert_eq!(p.verify(&x).unwrap().output, decode(12));
}
