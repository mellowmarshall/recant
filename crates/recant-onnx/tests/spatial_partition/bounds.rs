use super::{MAX_STAGES, Network, Policy};
use crate::emit::MAX_ROM_WORDS;
use crate::graph::QParams;
use crate::tcn_proto::{GraphBuilder, attr_ints, encode_value_info};
use crate::tensor::FLOAT;

fn max_pool_chain(stages: usize) -> Vec<u8> {
    let mut graph = GraphBuilder::new();
    let q = QParams {
        scale: 1.0,
        zero: 0,
    };
    graph.qdq("input", "x", "p0", q, true);
    let attrs = [attr_ints("kernel_shape", &[1])];
    let mut input = "p0".to_string();
    for i in 1..=stages {
        let output = format!("p{i}");
        graph.node("MaxPool", &output, &[&input], &[&output], &attrs);
        input = output;
    }
    graph.node("Flatten", "flatten", &[&input], &["flat"], &[]);
    graph.qdq("output", "flat", "y", q, false);
    graph.finish(
        encode_value_info("x", FLOAT, &[1, 1, 1]),
        encode_value_info("y", FLOAT, &[1, 1]),
    )
}

#[test]
fn qdq_refuses_excess_stages_before_building_kernels() {
    let net = Network::qdq(&max_pool_chain(MAX_STAGES), &[1]).unwrap();
    assert_eq!(net.graph().stages.len(), MAX_STAGES);
    let model = max_pool_chain(MAX_STAGES + 1);
    let error = Network::qdq(&model, &[1]).err().unwrap();
    assert_eq!(error, "QDQ network exceeds stage limit");
}

#[test]
fn emission_refuses_excess_aggregate_channel_storage() {
    let mut net = Network::qdq(&max_pool_chain(3), &[1]).unwrap();
    let policy = Policy {
        max_depth: MAX_ROM_WORDS,
        ..Policy::default()
    };
    net.emit(3, policy).unwrap();
    net.graph.edges[0].words = MAX_ROM_WORDS / 2;
    net.graph.edges[1].words = MAX_ROM_WORDS / 2 + 1;
    let error = net.emit(3, policy).err().unwrap();
    assert_eq!(error, "excessive channel storage");
}
