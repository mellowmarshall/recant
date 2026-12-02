//! Structures that are not one sample of a well-formed QDQ chain, each
//! made by one edit of a committed model, refused by name: a fixed batch
//! of 2, an accumulator that can pass i32, model functions, training
//! info, node overloads and device configurations, a second graph, two
//! initializers, attributes or values of one name, an extra node output,
//! data in the wrong field, and a graph of 600,000 empty nodes.

use crate::import::{Msg, Raw, decode, encode, text, varint};
use crate::{DIGITS, TIE};
use recant_onnx::proto::{Dim, MAX_NODES, model};
use recant_onnx::{ImportError, import};

fn err(m: &Msg) -> ImportError {
    import(&encode(m)).expect_err("refused")
}

/// The tie model with its graph edited by `f`.
fn tie_graph(f: impl FnOnce(&mut Msg)) -> Msg {
    let mut m = decode(TIE);
    m.edit(7, |_| true, f);
    m
}

/// The tie model with its Gemm node edited by `f`.
fn tie_gemm(f: impl FnOnce(&mut Msg)) -> Msg {
    tie_graph(|g| g.edit(1, |n| n.is(4, "Gemm"), f))
}

/// The tie model with initializer `name` edited by `f`.
fn tie_init(name: &str, f: impl FnOnce(&mut Msg)) -> Msg {
    tie_graph(|g| g.edit(5, |t| t.is(8, name), f))
}

/// Set the first dim of graph value field `field` (11 input, 12 output).
fn first_dim(g: &mut Msg, field: u32, d: Raw, which: u32) {
    let dim = |d0: &mut Msg| {
        d0.0.retain(|f| f.0 != 1 && f.0 != 2);
        d0.0.push((which, d));
    };
    let shape = |s: &mut Msg| s.edit(1, |_| true, dim);
    let tt = |t: &mut Msg| t.edit(2, |_| true, shape);
    let ty = |t: &mut Msg| t.edit(1, |_| true, tt);
    g.edit(field, |_| true, |v| v.edit(2, |_| true, ty));
}

fn io_shape(e: &ImportError) -> bool {
    matches!(e, ImportError::IoShape { .. })
}

/// A fixed batch of 2 is refused; the digits model's symbolic batch
/// (`torch.onnx.export` with a dynamic axis) is one sample.
#[test]
fn a_fixed_batch_above_one_is_refused() {
    let two = tie_graph(|g| {
        first_dim(g, 11, Raw::V(2), 1);
        first_dim(g, 12, Raw::V(2), 1);
    });
    let e = err(&two);
    assert!(io_shape(&e), "{e}");
    let out_only = tie_graph(|g| first_dim(g, 12, Raw::V(2), 1));
    assert!(io_shape(&err(&out_only)));
    let sym = tie_graph(|g| {
        first_dim(g, 11, text("n"), 2);
        first_dim(g, 12, text("n"), 2);
    });
    assert!(
        import(&encode(&sym)).is_ok(),
        "a symbolic batch is one sample"
    );
    let d = model(DIGITS).expect("decodes");
    let x = &d.graph.inputs[0];
    assert!(
        matches!(x.shape.as_deref(), Some([Dim::Symbolic(_), Dim::Fixed(64)])),
        "{x:?}"
    );
    let no_shape = tie_graph(|g| g.edit(11, |_| true, |v| v.0.retain(|f| f.0 != 2)));
    assert!(io_shape(&err(&no_shape)), "a graph input of unknown shape");
    let wide = tie_graph(|g| first_dim(g, 12, text("m"), 2));
    assert!(import(&encode(&wide)).is_ok(), "a symbolic output batch");
}

/// Biases near i32::MAX take the worst-case accumulator past i32.
#[test]
fn an_accumulator_that_can_pass_i32_is_refused() {
    let big = tie_init("b_q", |t| {
        t.set(9, Raw::B(2_147_483_000i32.to_le_bytes().repeat(4)))
    });
    assert!(matches!(err(&big), ImportError::Range { layer: 0, .. }));
}

#[test]
fn functions_training_overloads_and_devices_are_refused() {
    let unsupported = |m: &Msg| match err(m) {
        ImportError::Unsupported { field } => field,
        e => panic!("{e}"),
    };
    let f = encode(&Msg(vec![(1, text("Gemm")), (10, text(""))]));
    let mut m = decode(TIE);
    m.0.push((25, Raw::B(f)));
    assert_eq!(unsupported(&m), "ModelProto.functions");
    let mut m = decode(TIE);
    m.0.push((20, Raw::B(Vec::new())));
    assert_eq!(unsupported(&m), "ModelProto.training_info");
    let m = tie_gemm(|n| n.0.push((8, text("different"))));
    assert_eq!(unsupported(&m), "NodeProto.overload");
    let m = tie_gemm(|n| n.0.push((10, Raw::B(Vec::new()))));
    assert_eq!(unsupported(&m), "NodeProto.device_configurations");
    assert!(
        import(&encode(&tie_gemm(|n| n.0.push((8, text("")))))).is_ok(),
        "an empty overload"
    );
}

#[test]
fn duplicates_are_refused() {
    let dup = |m: &Msg| match err(m) {
        ImportError::Duplicate { what, name } => (what, name),
        e => panic!("{e}"),
    };
    let mut m = decode(TIE);
    let g = m.0.iter().find(|f| f.0 == 7).cloned().expect("graph");
    m.0.push(g);
    assert_eq!(dup(&m).0, "graph");
    let m = tie_graph(|g| {
        let first = g.0.iter().find(|f| f.0 == 5).cloned().expect("initializer");
        g.0.push(first);
    });
    assert_eq!(dup(&m), ("initializer", "x_scale".to_string()));
    let trans_b = encode(&Msg(vec![
        (1, text("transB")),
        (3, Raw::V(0)),
        (20, Raw::V(2)),
    ]));
    let m = tie_gemm(|n| n.0.push((5, Raw::B(trans_b))));
    assert_eq!(dup(&m).0, "attribute");
    let m = tie_graph(|g| g.edit(1, |n| n.is(1, "w_q"), |n| n.set(2, text("xd"))));
    assert_eq!(dup(&m), ("value", "xd".to_string()));
    let mut m = decode(TIE);
    m.edit(8, |_| true, |_| {});
    let o = m.0.iter().find(|f| f.0 == 8).cloned().expect("opset");
    m.0.push(o);
    assert_eq!(dup(&m).0, "opset import");
}

#[test]
fn a_node_with_an_extra_output_is_refused() {
    let m = tie_gemm(|n| n.0.push((2, text("dangling"))));
    assert!(matches!(
        err(&m),
        ImportError::Arity {
            inputs: 3,
            outputs: 2,
            ..
        }
    ));
    let m = tie_gemm(|n| n.0.push((1, text("extra"))));
    assert!(matches!(
        err(&m),
        ImportError::Arity {
            inputs: 4,
            outputs: 1,
            ..
        }
    ));
}

#[test]
fn data_in_the_wrong_field_is_refused() {
    let why = |m: &Msg| match err(m) {
        ImportError::Tensor { tensor, why } => (tensor, why),
        e => panic!("{e}"),
    };
    let w: [i64; 16] = [1, 0, 0, 0, 0, 3, 0, -1, 2, -1, 1, 0, -3, 1, 0, 2];
    let packed = |v: &[i64]| {
        let mut out = Vec::new();
        v.iter().for_each(|x| varint(*x as u64, &mut out));
        Raw::B(out)
    };
    let int64 = tie_init("w_q", |t| {
        t.0.retain(|f| f.0 != 9);
        t.0.push((7, packed(&w)));
    });
    let (t, reason) = why(&int64);
    assert_eq!(
        (t.as_str(), reason),
        ("w_q", "data is not in the field its data type uses")
    );
    let mut wide = w;
    wide[0] = 300;
    let range = tie_init("w_q", |t| {
        t.0.retain(|f| f.0 != 9);
        t.0.push((5, packed(&wide)));
    });
    assert_eq!(why(&range).1, "a value is outside its data type's range");
    let two = tie_init("w_q", |t| t.0.push((5, packed(&w))));
    assert!(why(&two).1.starts_with("data in more than one field"));
    let doubles = tie_init("y_scale", |t| {
        t.0.push((10, Raw::B(1.0f64.to_le_bytes().to_vec())))
    });
    assert!(why(&doubles).1.starts_with("data in more than one field"));
    let int32 = tie_init("w_q", |t| {
        t.0.retain(|f| f.0 != 9);
        t.0.push((5, packed(&w)));
    });
    assert!(
        import(&encode(&int32)).is_ok(),
        "int8 in int32_data is its field"
    );
}

/// Names that are not UTF-8 are refused: read lossily, `0xFE` and `0xFF`
/// would both be U+FFFD, and an input could bind to an initializer it
/// does not name.
#[test]
fn names_that_are_not_utf8_are_refused() {
    let utf8 = |m: &Msg| match err(m) {
        ImportError::Utf8 { message, .. } => message,
        e => panic!("{e}"),
    };
    let init = tie_init("x_scale", |t| t.set(8, Raw::B(vec![0xff])));
    assert_eq!(utf8(&init), "TensorProto");
    let input = tie_graph(|g| g.edit(11, |_| true, |v| v.set(1, Raw::B(vec![0xfe]))));
    assert_eq!(utf8(&input), "ValueInfoProto");
    let node = tie_gemm(|n| n.set(1, Raw::B(vec![0xfe])));
    assert_eq!(utf8(&node), "NodeProto");
    let op = tie_gemm(|n| n.set(4, Raw::B(vec![0x47, 0xff])));
    assert_eq!(utf8(&op), "NodeProto");
}

/// 600,000 empty nodes (1.2 MB) stop at the node cap, before they are
/// stored.
#[test]
fn a_graph_past_the_node_cap_is_refused() {
    let m = tie_graph(|g| {
        g.0.extend(std::iter::repeat_n((1, Raw::B(Vec::new())), 600_000))
    });
    let bytes = encode(&m);
    assert!(bytes.len() > 1_200_000);
    let e = import(&bytes).expect_err("refused");
    assert_eq!(
        e,
        ImportError::TooMany {
            what: "nodes",
            limit: MAX_NODES
        }
    );
}

/// An initializer exposed as a graph input is overridable in ONNX; the fixed-weight
/// importer must refuse it by name instead of silently freezing the initializer.
#[test]
fn overridable_initializer_in_graph_inputs_is_refused() {
    let m = tie_graph(|g| {
        let mut init_input = Msg(Vec::new());
        init_input.0.push((1, Raw::B(b"w_q".to_vec())));
        g.0.push((11, Raw::B(encode(&init_input))));
    });
    match err(&m) {
        ImportError::Graph(why) => {
            assert!(why.contains("w_q") && why.contains("initializer"), "{why}");
        }
        e => panic!("expected ImportError::Graph naming w_q, got {e:?}"),
    }
}
