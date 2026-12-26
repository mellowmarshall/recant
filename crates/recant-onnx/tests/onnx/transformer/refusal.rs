use super::{Graph, mha, stack, verify};
use crate::import::{Raw, decode, encode};
use recant_onnx::attention::{self, AttnSpec};
use recant_onnx::proto::{self, Attr, Dim, Model, Node};
use recant_onnx::tensor::{Data, FLOAT, INT8};
use recant_onnx::{ImportError, norm, rev_transformer};

fn node<'a>(m: &'a mut Model, name: &str) -> &'a mut Node {
    m.graph.nodes.iter_mut().find(|n| n.name == name).unwrap()
}

fn shape(m: &mut Model, dims: [i64; 4]) {
    m.graph
        .initializers
        .iter_mut()
        .find(|t| t.name == "shape")
        .unwrap()
        .data = Data::Int64(dims.to_vec());
}

#[test]
fn single_and_four_head_reshape() {
    let x = [8, -6, 3, 1, -4, 10, 5, -12];
    for (heads, want) in [
        (1, [-8, 0, -6, -9, 1, -2, 1, -2]),
        (4, [2, 3, -7, -2, -8, -6, 0, -9]),
    ] {
        let mut m = proto::model(&mha(false)).unwrap();
        shape(&mut m, [0, 0, heads, -1]);
        let spec = attention::parse(&m).unwrap();
        let AttnSpec::MultiHead(ref block) = spec else {
            panic!()
        };
        assert_eq!(attention::eval_multi_head(block, &x), want);
        let p = attention::lower(&spec).unwrap();
        verify(&p.source, &p.layout, &p.rom, &x, &want);
    }
}

#[test]
fn rejects_invalid_heads_dimensions_and_permutations() {
    let base = proto::model(&mha(false)).unwrap();
    for dims in [
        [1, 2, 3, 2],
        [1, 2, -1, -1],
        [1, 2, 2, 0],
        [1, 1, 2, 4],
        [1, 2, i64::MAX, 1],
    ] {
        let mut m = base.clone();
        shape(&mut m, dims);
        assert!(attention::parse(&m).is_err());
    }
    for name in ["mkt", "mqt", "mvt", "mtr"] {
        let mut m = base.clone();
        node(&mut m, name).attrs[0].ints = vec![0, 1, 2, 3];
        assert!(matches!(
            attention::parse(&m),
            Err(ImportError::Attribute { .. })
        ));
    }
    let mut m = proto::model(&mha(true)).unwrap();
    node(&mut m, "mjoined").inputs.swap(0, 1);
    assert!(attention::parse(&m).is_err());
    let mut m = base.clone();
    m.graph.outputs[0].shape = Some(vec![Dim::Fixed(1), Dim::Fixed(8)]);
    assert!(attention::parse(&m).is_err());
    for (s, d) in [(65, 4), (2, 129), (i64::MAX, 4)] {
        let mut m = base.clone();
        let dims = Some(vec![Dim::Fixed(1), Dim::Fixed(s), Dim::Fixed(d)]);
        m.graph.inputs[0].shape = dims.clone();
        m.graph.outputs[0].shape = dims;
        assert!(attention::parse(&m).is_err());
    }
}

#[test]
fn rejects_score_operand_reversal_and_quantization_drift() {
    for split in [false, true] {
        let mut m = proto::model(&mha(split)).unwrap();
        node(&mut m, "mscaled0").inputs.swap(0, 1);
        assert!(matches!(attention::parse(&m),Err(ImportError::Graph(e)) if e.contains("Div")));
    }
    for (name, index, bad) in [
        ("mqf", 1, "w_s"),
        ("mk", 1, "r_s"),
        ("mv", 1, "missing"),
        ("mcq", 1, "r_s"),
        ("mout", 2, "r_z"),
        ("mscaled0", 1, "a_z"),
    ] {
        let mut m = proto::model(&mha(false)).unwrap();
        node(&mut m, name).inputs[index] = bad.into();
        assert!(attention::parse(&m).is_err(), "{name}");
    }
    let mut m = proto::model(&mha(false)).unwrap();
    node(&mut m, "msm0").attrs[0].i = Some(2);
    assert!(attention::parse(&m).is_err());
}

#[test]
fn external_projection_data_is_refused() {
    let mut m = decode(&mha(false));
    m.edit(
        7,
        |_| true,
        |g| g.edit(5, |t| t.is(8, "mk_wt"), |t| t.set(14, Raw::V(1))),
    );
    assert!(matches!(
        attention::import(&encode(&m)),
        Err(ImportError::ExternalData { .. })
    ));
}

#[test]
fn refuses_invalid_specs_before_emission() {
    let AttnSpec::MultiHead(base) = attention::parse(&proto::model(&mha(false)).unwrap()).unwrap()
    else {
        panic!()
    };
    for h in [0, 3, usize::MAX] {
        let mut block = base.clone();
        block.num_heads = h;
        assert!(attention::lower(&AttnSpec::MultiHead(block)).is_err());
    }
    let mut block = base.clone();
    block.attn.scale.mul = i32::MAX;
    assert!(matches!(
        attention::lower(&AttnSpec::MultiHead(block)),
        Err(ImportError::Range { .. })
    ));
    let mut block = base.clone();
    block.wo.bias[0] = i32::MAX;
    assert!(matches!(
        attention::lower(&AttnSpec::MultiHead(block)),
        Err(ImportError::Range { .. })
    ));
    let mut block = base;
    block.qkv[2].w.clear();
    assert!(attention::lower(&AttnSpec::MultiHead(block)).is_err());
}

#[test]
fn refuses_invalid_normalization() {
    let mut g = Graph::new();
    g.norm("RMSNormalization", "x", "y");
    let base = proto::model(&g.finish("y", 4, INT8)).unwrap();
    for v in [f32::NAN, f32::INFINITY, -1.0, f32::MAX] {
        let mut m = base.clone();
        node(&mut m, "yn").attrs[0].f = Some(v);
        assert!(norm::parse(&m).is_err());
    }
    let mut m = base.clone();
    node(&mut m, "yn").attrs.push(Attr {
        name: "axis".into(),
        i: Some(1),
        ..Attr::default()
    });
    assert!(norm::parse(&m).is_err());
    let mut m = base.clone();
    m.graph
        .initializers
        .iter_mut()
        .find(|t| t.name == "gamma")
        .unwrap()
        .dims = vec![2, 2];
    assert!(matches!(norm::parse(&m), Err(ImportError::Shape { .. })));
    let mut n = norm::parse(&base).unwrap();
    n.tokens = usize::MAX;
    assert!(norm::lower(&n).is_err());
    n.tokens = 1;
    n.gain = (1..=128).map(|j| j as f32).collect();
    n.bias = vec![0.0; 128];
    assert!(matches!(
        norm::lower(&n),
        Err(ImportError::TooMany {
            what: "ROM and frame words",
            ..
        })
    ));
}

#[test]
fn refuses_cross_stream_reads_skips_and_changed_encodings() {
    let base = proto::model(&stack(2, FLOAT)).unwrap();
    for (name, i, bad) in [
        ("f0f", 0, "a"),
        ("g0f", 0, "b"),
        ("f1f", 0, "b"),
        ("m0k", 0, "a"),
        ("in1", 0, "b1"),
        ("a0", 0, "b"),
        ("b0", 1, "a0"),
        ("joined", 1, "a0"),
        ("f0f", 1, "w_s"),
        ("g1f", 2, "r_z"),
        ("m1out", 6, "w_s"),
        ("delta0", 7, "r_z"),
        ("y", 1, "w_s"),
        ("head", 2, "r_z"),
    ] {
        let mut m = base.clone();
        node(&mut m, name).inputs[i] = bad.into();
        assert!(rev_transformer::parse(&m).is_err(), "{name} {i}");
    }
    let mut m = base.clone();
    m.graph.outputs[0].elem = INT8;
    assert!(rev_transformer::parse(&m).is_err());
    let mut m = base.clone();
    m.graph.inputs[0].elem = INT8;
    assert!(rev_transformer::parse(&m).is_err());
    let mut m = base.clone();
    node(&mut m, "split").attrs[0].i = Some(1);
    assert!(rev_transformer::parse(&m).is_err());
    let mut m = base;
    node(&mut m, "joined").attrs[0].i = Some(0);
    assert!(rev_transformer::parse(&m).is_err());
    assert!(rev_transformer::import(&stack(0, INT8)).is_err());
}

#[test]
fn second_block_range_and_stack_limits() {
    let base = rev_transformer::parse(&proto::model(&stack(2, INT8)).unwrap()).unwrap();
    let mut net = base.clone();
    net.blocks[1].ffn[1].bias[1] = i32::MIN;
    assert!(matches!(
        rev_transformer::lower(&net),
        Err(ImportError::Range { layer: 1, .. })
    ));
    let mut net = base.clone();
    net.blocks[1].attention.qkv[1].bias[0] = i32::MAX;
    assert!(matches!(
        rev_transformer::lower(&net),
        Err(ImportError::Range { .. })
    ));
    let mut net = base;
    net.blocks.resize(33, net.blocks[0].clone());
    assert!(rev_transformer::lower(&net).is_err());
}
