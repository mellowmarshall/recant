#![doc = "Real RV32IM DAGs checked against native kernels, the scalar lift and every MIR policy."]

#[path = "../src/spatial_dag/kernels.rs"]
mod kernels;

use recant_lift::spatial_dag::{
    DagCase, DagKernel, DagLiftError as Error, DagPipelineSpec, MAX_DAG_EDGES, MAX_DAG_NODES,
    MAX_DAG_OPS, MAX_FIRINGS, MAX_RATE, canonical_cases, kernel_ir, lift_dag_pipeline, run_suite,
    verify_dag_pipeline,
};
use recant_mir::spatial::{
    ChannelId, ChannelOp, RegionId, SchedulePolicy, SpatialError, exec_backward, exec_forward, wf,
};

fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| kernel_ir().unwrap())
}

fn cases() -> [DagCase<'static>; 5] {
    canonical_cases(ir())
}

fn native(case: &DagCase<'_>) -> (Vec<Vec<u32>>, Vec<u32>) {
    use kernels::*;
    let mut streams = vec![vec![]; case.spec.edges.len()];
    let mut out = Vec::new();
    for &x in &case.args {
        match case.name {
            "diamond_split_join" | "diamond_commit_horizon" => {
                let input = advance(x);
                let (a, b) = (fold(input), center(input));
                let words = [input, input, a, b, join(a, b)];
                for (stream, word) in streams.iter_mut().zip(words) {
                    stream.push(word);
                }
                if streams.len() == 4 {
                    out.push(words[4]);
                }
            }
            "wide_fanout_fanin" => {
                let y = center(x);
                let (a, b, c) = (advance(y), fold(y), center(y));
                for (stream, word) in streams.iter_mut().zip([y, y, y, a, b, c]) {
                    stream.push(word);
                }
                out.push(merge(a, b, c));
            }
            "multirate_decimate_4to1" => {
                let (a, b, c, d) = burst(x);
                let samples = [a, b, c, d];
                streams[0].extend(samples);
                let [a, b, c, d] = samples.map(advance);
                streams[1].extend([a, b, c, d]);
                streams[2].push(decimate(a, b, c, d));
            }
            "multirate_expand_1to3" => {
                let (a, b, c) = expand(x);
                let words = [a, b, c];
                streams[0].extend(words);
                streams[1].extend(words);
                let [a, b, c] = words.map(advance);
                let [d, e, f] = words.map(fold);
                streams[2].extend([a, b, c]);
                streams[3].extend([d, e, f]);
                let (u, v, w) = collect(a, b, c, d, e, f);
                out.extend([u, v, w]);
            }
            _ => panic!("unknown DAG"),
        }
    }
    if case.name == "multirate_decimate_4to1" {
        out.push(accumulate(streams[2][0], streams[2][1]));
    }
    (streams, out)
}

#[test]
fn native_and_lifted_streams_match_every_schedule() {
    for case in cases() {
        let dag = lift_dag_pipeline(&case.spec).unwrap();
        let p = dag.program();
        wf::check(p).unwrap();
        let w = verify_dag_pipeline(&dag, &case.args).unwrap();
        let (streams, outputs) = native(&case);
        assert_eq!(w.outputs, outputs);
        assert_eq!(w.forwards, 4);
        assert!(w.forward.state.channels.values().all(|q| q.is_empty()));
        assert_eq!(w.forward.transfers.len(), streams.len());
        for (ch, e) in p.topology.channels.iter().zip(&case.spec.edges) {
            assert_eq!(
                (ch.name.as_str(), ch.link, ch.capacity),
                (e.id, e.link, e.capacity)
            );
            assert_eq!(w.forward.transfers[&ch.id], streams[ch.id.0 as usize]);
            assert_eq!(
                w.forward.transfers[&ch.id].len(),
                case.spec.nodes[ch.src.0 as usize].firings * e.produce_rate
            );
        }
        for region in &p.regions {
            if region.allows_horizon {
                assert!(dag.kernel(region.region).is_none());
            } else {
                assert!(dag.kernel(region.region).unwrap().stats.llvm_instructions > 0);
            }
        }
        let committed = case.name == "diamond_commit_horizon";
        assert_eq!(
            (w.restored, w.refused, w.prefix_restored),
            if committed { (0, 16, 16) } else { (16, 0, 0) }
        );
        for f in SchedulePolicy::ALL {
            let run = exec_forward(p, &w.initial, f).unwrap();
            assert_eq!(run.state, w.forward.state);
            assert_eq!(run.transfers, w.forward.transfers);
            assert_eq!(run.committed, w.forward.committed);
            for b in SchedulePolicy::ALL {
                let back = exec_backward(p, &run.state, b);
                if committed {
                    assert_eq!(back, Err(SpatialError::IrreversibleCommit(ChannelId(4))));
                } else {
                    assert!(run.committed.is_empty());
                    let inverse = back.unwrap();
                    assert_eq!(inverse.state, w.initial);
                    assert!(inverse.committed.is_empty());
                    for (id, log) in &run.transfers {
                        assert!(inverse.transfers[id].iter().eq(log.iter().rev()));
                    }
                }
            }
        }
    }
}

#[test]
fn only_the_horizon_loses_the_inverse() {
    let [prefix, _, _, _, case] = cases();
    let dag = lift_dag_pipeline(&case.spec).unwrap();
    let w = verify_dag_pipeline(&dag, &case.args).unwrap();
    let reversible = lift_dag_pipeline(&prefix.spec).unwrap();
    let before = verify_dag_pipeline(&reversible, &prefix.args).unwrap();
    assert_eq!(w.forward.committed.len(), 1);
    assert_eq!(w.forward.committed[&ChannelId(4)], before.outputs);
    assert_eq!(before.restored, 16);
    for (id, words) in before.forward.transfers {
        assert_eq!(w.forward.transfers[&id], words);
    }
    assert_eq!(
        dag.program().regions[4].ops,
        vec![
            ChannelOp::Commit {
                channel: ChannelId(4)
            };
            2
        ]
    );
    assert!(dag.program().regions[..4].iter().all(|r| !r.allows_horizon));
    assert_eq!(dag.source().matches("needs(Horizon)").count(), 2);
    assert!(dag.source().contains("commit result;"));
    assert!(!reversible.source().contains("Horizon"));
}

#[test]
fn declaration_order_does_not_define_execution_order() {
    for mut case in cases() {
        let (streams, outputs) = native(&case);
        case.spec.nodes.reverse();
        case.spec.edges.reverse();
        let dag = lift_dag_pipeline(&case.spec).unwrap();
        let w = verify_dag_pipeline(&dag, &case.args).unwrap();
        assert_eq!(w.outputs, outputs);
        assert!(w.forward.transfers.values().eq(streams.iter().rev()));
    }
}

fn rejected(edit: impl FnOnce(&mut DagPipelineSpec<'static>)) -> Error {
    let [mut case, ..] = cases();
    edit(&mut case.spec);
    lift_dag_pipeline(&case.spec).unwrap_err()
}

#[test]
fn cycles_including_feedback_and_self_loops_are_refused() {
    assert_eq!(
        rejected(|p| {
            let mut feedback = p.edges[0];
            feedback.id = "feedback";
            std::mem::swap(&mut feedback.from, &mut feedback.to);
            p.edges.push(feedback);
        }),
        Error::Cycle
    );
    assert_eq!(rejected(|p| p.edges[0].to = "Split"), Error::Cycle);
    assert_eq!(
        rejected(|p| {
            p.nodes.truncate(1);
            p.edges.truncate(1);
            p.edges[0].to = "Split";
        }),
        Error::Cycle
    );
    assert_eq!(rejected(|p| p.edges.clear()), Error::Disconnected);
    assert_eq!(rejected(|p| p.nodes.clear()), Error::Disconnected);
}

#[test]
fn names_ownership_and_abi_ranges_fail_closed() {
    assert_eq!(
        rejected(|p| p.edges[1].id = "left"),
        Error::Name("left".into())
    );
    assert_eq!(
        rejected(|p| p.nodes[1].name = "Split"),
        Error::Name("Split".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].id = "Split"),
        Error::Name("Split".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].id = "commit"),
        Error::Name("commit".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].to = "Ghost"),
        Error::MissingIsland("Ghost".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].from = "Ghost"),
        Error::MissingIsland("Ghost".into())
    );
    assert_eq!(
        rejected(|p| p.edges[3].sink_port = 0),
        Error::Port("centered".into())
    );
    assert_eq!(
        rejected(|p| p.nodes[1].kernel = DagKernel::Llvm {
            ir: include_str!("../../recant-lift-kernels/ir32/kernels.ll"),
            function: "kernels::ops_narrow"
        }),
        Error::Port("left".into())
    );
    for port in [1, usize::MAX] {
        assert_eq!(
            rejected(|p| p.edges[0].source_port = port),
            Error::Port("left".into())
        );
        assert_eq!(
            rejected(|p| p.edges[0].sink_port = port),
            Error::Port("left".into())
        );
    }
}

#[test]
fn token_counts_and_rates_are_strict() {
    assert_eq!(
        rejected(|p| p.nodes[0].firings = 3),
        Error::Balance("left".into())
    );
    assert_eq!(
        rejected(|p| {
            p.edges[0].produce_rate = 3;
            p.edges[0].consume_rate = 2;
        }),
        Error::Balance("left".into())
    );
    assert_eq!(
        rejected(|p| p.nodes[0].firings = 0),
        Error::Rate("Split".into())
    );
    for rate in [0, MAX_RATE + 1, usize::MAX] {
        assert_eq!(
            rejected(|p| p.edges[0].produce_rate = rate),
            Error::Rate("left".into())
        );
        assert_eq!(
            rejected(|p| p.edges[0].consume_rate = rate),
            Error::Rate("left".into())
        );
    }
}

#[test]
fn whole_burst_fifo_bound_is_tight_for_coprime_rates() {
    assert_eq!(
        rejected(|p| p.edges[0].capacity = 0),
        Error::Capacity("left".into())
    );
    let [_, _, _, mut case, _] = cases();
    let p = &mut case.spec;
    p.nodes.truncate(2);
    p.edges.truncate(1);
    p.nodes[1].kernel = DagKernel::Llvm {
        ir: ir(),
        function: "streams::join",
    };
    p.nodes[1].firings = 3;
    p.edges[0].consume_rate = 2;
    assert_eq!(
        lift_dag_pipeline(p).unwrap_err(),
        Error::Capacity("fast".into())
    );
    p.edges[0].capacity = 4;
    let dag = lift_dag_pipeline(p).unwrap();
    let w = verify_dag_pipeline(&dag, &case.args).unwrap();
    assert_eq!(w.outputs.len(), 3);
    assert_eq!(w.forward.transfers[&ChannelId(0)].len(), 6);
    assert_eq!(w.restored, 16);
}

#[test]
fn commit_requires_one_authorized_terminal_input() {
    assert_eq!(
        rejected(|p| p.edges[1].commit_horizon = true),
        Error::Horizon("right".into())
    );
    assert_eq!(
        rejected(|p| p.nodes[0].kernel = DagKernel::Commit),
        Error::Horizon("left".into())
    );
    let [_, _, _, _, mut c] = cases();
    let p = &mut c.spec;
    p.edges[4].commit_horizon = false;
    assert_eq!(
        lift_dag_pipeline(p).unwrap_err(),
        Error::Horizon("result".into())
    );
    p.edges[4].commit_horizon = true;
    p.edges[4].sink_port = 1;
    assert_eq!(
        lift_dag_pipeline(p).unwrap_err(),
        Error::Horizon("result".into())
    );
    p.edges[4].sink_port = 0;
    let mut extra = p.edges[4];
    extra.id = "second";
    p.edges.push(extra);
    assert_eq!(
        lift_dag_pipeline(p).unwrap_err(),
        Error::Horizon("second".into())
    );
}

#[test]
fn resource_bounds_apply_before_expansion() {
    assert_eq!(
        rejected(|p| p.nodes.resize(MAX_DAG_NODES + 1, p.nodes[0])),
        Error::Limit
    );
    assert_eq!(
        rejected(|p| p.edges.resize(MAX_DAG_EDGES + 1, p.edges[0])),
        Error::Limit
    );
    for count in [MAX_FIRINGS + 1, usize::MAX] {
        assert_eq!(rejected(|p| p.nodes[0].firings = count), Error::Limit);
    }
    assert_eq!(rejected(|p| p.edges[0].capacity = usize::MAX), Error::Limit);
    assert_eq!(
        rejected(|p| p.edges[0].capacity = MAX_DAG_OPS - 3),
        Error::Limit
    );
    let [mut c, ..] = cases();
    for n in &mut c.spec.nodes {
        n.firings = MAX_FIRINGS;
    }
    c.spec.nodes[3].kernel = DagKernel::Llvm {
        ir: ir(),
        function: "streams::accumulate",
    };
    assert!(matches!(lift_dag_pipeline(&c.spec), Err(Error::Limit)));
}

#[test]
fn missing_llvm_and_wrong_external_words_are_refused() {
    assert!(matches!(
        rejected(|p| p.nodes[0].kernel = DagKernel::Llvm {
            ir: ir(),
            function: "streams::missing"
        }),
        Error::Kernel(_)
    ));
    let [case, ..] = cases();
    let dag = lift_dag_pipeline(&case.spec).unwrap();
    assert!(dag.kernel(RegionId(100)).is_none());
    assert_eq!(verify_dag_pipeline(&dag, &[1]), Err(Error::Inputs));
    assert_eq!(verify_dag_pipeline(&dag, &[1, 2, 3]), Err(Error::Inputs));
}

#[test]
fn nonzero_ports_preserve_unconnected_abi_words() {
    let [_, _, mut case, _, _] = cases();
    let p = &mut case.spec;
    p.nodes.truncate(2);
    p.edges.truncate(1);
    p.nodes[0].firings = 1;
    p.nodes[1].firings = 1;
    p.nodes[1].kernel = DagKernel::Llvm {
        ir: ir(),
        function: "streams::join",
    };
    let e = &mut p.edges[0];
    e.source_port = 2;
    e.sink_port = 1;
    e.produce_rate = 1;
    let dag = lift_dag_pipeline(p).unwrap();
    let w = verify_dag_pipeline(&dag, &[19, 29]).unwrap();
    let (a, b, c, d) = kernels::burst(19);
    assert_eq!(w.forward.transfers[&ChannelId(0)], [c]);
    assert_eq!(w.outputs, [a, b, d, kernels::join(29, c)]);
    assert_eq!(w.restored, 16);
}

#[test]
fn independent_reports_and_sources_are_byte_identical() {
    let first = run_suite().unwrap();
    let second = run_suite().unwrap();
    let json = first.json();
    let md = first.markdown();
    assert_eq!(json, second.json());
    assert_eq!(md, second.markdown());
    assert!(first.sources().eq(second.sources()));
    assert_eq!(first.sources().count(), 5);
    assert!(json.starts_with(r#"{"schema":"recant.lift.spatial_dag.v1","edition":"2028","policies":["RoundRobin","ProducerFirst","ConsumerFirst","ClockDriven"]"#));
    assert_eq!(
        json.matches(r#""restored":16,"refused":0,"prefix_restored":0"#)
            .count(),
        4
    );
    assert!(json.contains(r#""restored":0,"refused":16,"prefix_restored":16,"outputs":[]"#));
    assert!(json.contains(r#""commits":[1844897951, 554810158]"#));
    assert!(json.contains(r#""capacity":4,"produce_rate":4,"consume_rate":1"#));
    assert!(json.contains(r#""capacity":3,"produce_rate":1,"consume_rate":3"#));
    assert!(md.contains("| 72 | 4 | 16 | 0 | 0 | [1844897951, 554810158] |"));
    assert!(md.contains("| 78 | 4 | 0 | 16 | 16 | [] |"));
    assert!(md.contains("| burst | Burst → Sample | serdes | 4 | 4 | 1 | 8 | [] |"));
    assert!(
        md.contains("| result | Join → Port | serdes | 1 | 1 | 1 | 2 | [1844897951, 554810158] |")
    );
    for ((name, src), case) in first.sources().zip(cases()) {
        assert_eq!(name, case.name);
        assert!(src.starts_with("edition \"2028\";\n"));
        assert!(src.ends_with("}\n"));
        assert!(src.lines().all(|line| line.trim_end() == line));
        for e in &case.spec.edges {
            assert_eq!(src.matches(&format!("send {}, r", e.id)).count(), 1);
            let transfer = if e.commit_horizon {
                format!("commit {};", e.id)
            } else {
                format!("recv {}, r", e.id)
            };
            assert_eq!(src.matches(&transfer).count(), 1);
        }
    }
}
