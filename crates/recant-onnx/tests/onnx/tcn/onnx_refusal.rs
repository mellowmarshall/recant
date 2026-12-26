//! ONNX protobuf parser refusal tests for dilated TCN stream classifiers.

use super::{baby_jev_labels, baby_jev_spec};
use crate::import::{Msg, Raw, encode, text, varint};
use crate::onnx_builder::{
    add_qdq_pair, attr_f, attr_i, attr_ints, build_model, node, tensor_i8, tensor_i32, tensor_i64,
    value_info,
};
use recant_onnx::parse_tcn::parse_tcn_onnx;
use recant_onnx::tcn::{MAX_TCN_LAYERS, TcnError, TcnRequant};
use recant_onnx::tcn_proto::encode_tcn_onnx;
use recant_onnx::tensor::{FLOAT, INT64};

fn raw_attr(fields: Vec<(u32, Raw)>) -> Raw {
    Raw::B(encode(&Msg(fields)))
}

fn packed_ints(vals: &[i64]) -> Raw {
    let mut b = Vec::new();
    for &v in vals {
        varint(v as u64, &mut b);
    }
    Raw::B(b)
}

enum PoolCfg {
    GapDirect,
    ReduceSumDirect(Vec<Raw>, Raw),
    GapSqueeze {
        axes_init: Option<Raw>,
        attrs: Vec<Raw>,
    },
    GapFlatten(Vec<Raw>),
}

fn build_tcn_variant(
    conv_attrs: Vec<Raw>,
    pool_cfg: PoolCfg,
    gemm_attrs: Vec<Raw>,
    argmax_attrs: Vec<Raw>,
    extra_orphan: bool,
) -> Vec<u8> {
    let mut nodes = Vec::new();
    let mut inits = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xd"), (0.5, 0), false);
    inits.push(tensor_i8("w", &[2, 1, 2], &[1, 1, -1, 1]));
    add_qdq_pair(&mut nodes, &mut inits, "dqw", ("w", "wd"), (0.5, 0), false);
    nodes.push(node("Conv", "conv", &["xd", "wd"], &["cf"], conv_attrs));
    add_qdq_pair(&mut nodes, &mut inits, "qc", ("cf", "cq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqp", ("cq", "pd"), (0.5, 0), false);
    let head_in = match pool_cfg {
        PoolCfg::GapDirect => {
            nodes.push(node("GlobalAveragePool", "gap", &["pd"], &["pf"], vec![]));
            add_qdq_pair(&mut nodes, &mut inits, "qp", ("pf", "pq"), (0.5, 0), true);
            "pq"
        }
        PoolCfg::ReduceSumDirect(rs_attrs, rs_ax) => {
            inits.push(rs_ax);
            nodes.push(node("ReduceSum", "rs", &["pd", "rs_ax"], &["pf"], rs_attrs));
            add_qdq_pair(&mut nodes, &mut inits, "qp", ("pf", "pq"), (0.5, 0), true);
            "pq"
        }
        PoolCfg::GapSqueeze { axes_init, attrs } => {
            nodes.push(node("GlobalAveragePool", "gap", &["pd"], &["pf"], vec![]));
            add_qdq_pair(&mut nodes, &mut inits, "qp", ("pf", "pq"), (0.5, 0), true);
            if let Some(ax) = axes_init {
                inits.push(ax);
                nodes.push(node("Squeeze", "sq", &["pq", "sq_ax"], &["flat"], attrs));
            } else {
                nodes.push(node("Squeeze", "sq", &["pq"], &["flat"], attrs));
            }
            "flat"
        }
        PoolCfg::GapFlatten(fl_attrs) => {
            nodes.push(node("GlobalAveragePool", "gap", &["pd"], &["pf"], vec![]));
            add_qdq_pair(&mut nodes, &mut inits, "qp", ("pf", "pq"), (0.5, 0), true);
            nodes.push(node("Flatten", "fl", &["pq"], &["flat"], fl_attrs));
            "flat"
        }
    };
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqh",
        (head_in, "hd"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i8("hw", &[2, 2], &[1, -1, -1, 1]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqhw",
        ("hw", "hwd"),
        (0.5, 0),
        false,
    );
    nodes.push(node("Gemm", "gemm", &["hd", "hwd"], &["gf"], gemm_attrs));
    add_qdq_pair(&mut nodes, &mut inits, "qg", ("gf", "gq"), (0.5, 0), true);
    nodes.push(node("ArgMax", "am", &["gq"], &["y"], argmax_attrs));
    if extra_orphan {
        nodes.push(node("Relu", "orphan", &["y"], &["unused_out"], vec![]));
    }
    build_model(
        vec![value_info("x", FLOAT, &[1, 1, 4])],
        vec![value_info("y", INT64, &[1])],
        inits,
        nodes,
    )
}

fn ok_conv() -> Vec<Raw> {
    vec![
        attr_ints("dilations", &[1]),
        attr_ints("pads", &[1, 0]),
        attr_ints("strides", &[1]),
        attr_i("group", 1),
    ]
}

fn ok_gemm() -> Vec<Raw> {
    vec![
        attr_i("transB", 1),
        attr_f("alpha", 1.0),
        attr_f("beta", 1.0),
    ]
}

fn ok_argmax(select_last: i64) -> Vec<Raw> {
    vec![
        attr_i("axis", 1),
        attr_i("keepdims", 0),
        attr_i("select_last_index", select_last),
    ]
}

fn ok_sq() -> PoolCfg {
    PoolCfg::GapSqueeze {
        axes_init: Some(tensor_i64("sq_ax", &[1], &[2])),
        attrs: vec![],
    }
}

#[test]
fn tcn_onnx_parser_refuses_non_causal_bad_dilation_and_select_last_index() {
    let mut bad_shift = baby_jev_spec();
    bad_shift.layers[0].requant = TcnRequant::Shift {
        input_zero: -4,
        weight_zero: 0,
        output_zero: 2,
        shift: 2,
    };
    assert!(matches!(
        encode_tcn_onnx(&bad_shift),
        Err(TcnError::UnsupportedOnnx { .. })
    ));
    assert!(parse_tcn_onnx(&[0xff, 0xff], "corrupt", baby_jev_labels()).is_err());

    let make = |dil: i64, pads: &[i64], stride: i64, group: i64, select_last: i64, extra: bool| {
        build_tcn_variant(
            vec![
                attr_ints("dilations", &[dil]),
                attr_ints("pads", pads),
                attr_ints("strides", &[stride]),
                attr_i("group", group),
            ],
            PoolCfg::GapFlatten(vec![attr_i("axis", 1)]),
            ok_gemm(),
            ok_argmax(select_last),
            extra,
        )
    };
    let labels = vec!["A".into(), "B".into()];
    assert!(parse_tcn_onnx(&make(1, &[1, 0], 1, 1, 0, false), "ok", labels.clone()).is_ok());
    assert!(matches!(
        parse_tcn_onnx(&make(1, &[0, 1], 1, 1, 0, false), "bp", labels.clone()),
        Err(TcnError::NonCausalPadding { .. })
    ));
    assert!(matches!(
        parse_tcn_onnx(&make(3, &[3, 0], 1, 1, 0, false), "bd", labels.clone()),
        Err(TcnError::InvalidDilation { .. })
    ));
    for (name, bytes) in [
        ("bad_stride", make(1, &[1, 0], 2, 1, 0, false)),
        ("bad_group", make(1, &[1, 0], 1, 2, 0, false)),
        ("bad_argmax", make(1, &[1, 0], 1, 1, 1, false)),
        ("dangling", make(1, &[1, 0], 1, 1, 0, true)),
    ] {
        assert!(matches!(
            parse_tcn_onnx(&bytes, name, labels.clone()),
            Err(TcnError::UnsupportedOnnx { .. })
        ));
    }
}

#[test]
fn tcn_onnx_parser_refuses_rank3_pool_into_gemm_squeeze_axes_and_multityped_attrs() {
    let labels = vec!["A".into(), "B".into()];
    let with_pool = |cfg| build_tcn_variant(ok_conv(), cfg, ok_gemm(), ok_argmax(0), false);
    let sq_case = |axes_init, attrs| with_pool(PoolCfg::GapSqueeze { axes_init, attrs });
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("gap_direct_gemm", with_pool(PoolCfg::GapDirect)),
        (
            "rsum_keepdims1_direct_gemm",
            with_pool(PoolCfg::ReduceSumDirect(
                vec![attr_i("keepdims", 1)],
                tensor_i64("rs_ax", &[1], &[2]),
            )),
        ),
        (
            "rsum_default_keepdims_direct_gemm",
            with_pool(PoolCfg::ReduceSumDirect(
                vec![],
                tensor_i64("rs_ax", &[1], &[2]),
            )),
        ),
        (
            "rsum_scalar_axes",
            with_pool(PoolCfg::ReduceSumDirect(
                vec![attr_i("keepdims", 0)],
                tensor_i64("rs_ax", &[], &[2]),
            )),
        ),
        (
            "squeeze_i32_axes",
            sq_case(Some(tensor_i32("sq_ax", &[1], &[2])), vec![]),
        ),
        (
            "squeeze_i8_axes",
            sq_case(Some(tensor_i8("sq_ax", &[1], &[2])), vec![]),
        ),
        (
            "squeeze_scalar_axes",
            sq_case(Some(tensor_i64("sq_ax", &[], &[2])), vec![]),
        ),
        (
            "squeeze_2d_axes",
            sq_case(Some(tensor_i64("sq_ax", &[1, 1], &[2])), vec![]),
        ),
        (
            "squeeze_conflicting_axes",
            sq_case(
                Some(tensor_i64("sq_ax", &[1], &[2])),
                vec![attr_ints("axes", &[2])],
            ),
        ),
        (
            "squeeze_unknown_attr",
            sq_case(
                Some(tensor_i64("sq_ax", &[1], &[2])),
                vec![attr_i("unknown_flag", 1)],
            ),
        ),
        (
            "squeeze_multityped_axes_attr",
            sq_case(
                None,
                vec![raw_attr(vec![
                    (1, text("axes")),
                    (3, Raw::V(2)),
                    (8, packed_ints(&[2])),
                ])],
            ),
        ),
        (
            "flatten_multityped_other",
            with_pool(PoolCfg::GapFlatten(vec![raw_attr(vec![
                (1, text("axis")),
                (3, Raw::V(1)),
                (9, text("extra")),
            ])])),
        ),
        (
            "conv_multityped_group",
            build_tcn_variant(
                vec![
                    attr_ints("dilations", &[1]),
                    attr_ints("pads", &[1, 0]),
                    attr_ints("strides", &[1]),
                    raw_attr(vec![(1, text("group")), (3, Raw::V(1)), (4, text("bad"))]),
                ],
                ok_sq(),
                ok_gemm(),
                ok_argmax(0),
                false,
            ),
        ),
        (
            "gemm_multityped_trans_b",
            build_tcn_variant(
                ok_conv(),
                ok_sq(),
                vec![
                    raw_attr(vec![
                        (1, text("transB")),
                        (3, Raw::V(1)),
                        (2, Raw::F32(1.0f32.to_bits())),
                    ]),
                    attr_f("alpha", 1.0),
                    attr_f("beta", 1.0),
                ],
                ok_argmax(0),
                false,
            ),
        ),
        (
            "gemm_bad_trans_b_val",
            build_tcn_variant(
                ok_conv(),
                ok_sq(),
                vec![
                    attr_i("transB", 2),
                    attr_f("alpha", 1.0),
                    attr_f("beta", 1.0),
                ],
                ok_argmax(0),
                false,
            ),
        ),
        (
            "argmax_multityped_axis",
            build_tcn_variant(
                ok_conv(),
                ok_sq(),
                ok_gemm(),
                vec![
                    raw_attr(vec![
                        (1, text("axis")),
                        (3, Raw::V(1)),
                        (8, packed_ints(&[1])),
                    ]),
                    attr_i("keepdims", 0),
                    attr_i("select_last_index", 0),
                ],
                false,
            ),
        ),
        (
            "rsum_multityped_keepdims",
            with_pool(PoolCfg::ReduceSumDirect(
                vec![raw_attr(vec![
                    (1, text("keepdims")),
                    (3, Raw::V(0)),
                    (4, text("bad")),
                ])],
                tensor_i64("rs_ax", &[1], &[2]),
            )),
        ),
    ];
    for (name, bytes) in cases {
        assert!(
            matches!(
                parse_tcn_onnx(&bytes, name, labels.clone()),
                Err(TcnError::UnsupportedOnnx { .. })
            ),
            "expected UnsupportedOnnx for case {name}"
        );
    }

    let mut nodes = Vec::new();
    let mut inits = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "t0"), (0.5, 0), true);
    for idx in 0..=MAX_TCN_LAYERS {
        let (cur, xd, w, wd, cf, nxt) = (
            format!("t{idx}"),
            format!("xd{idx}"),
            format!("w{idx}"),
            format!("wd{idx}"),
            format!("cf{idx}"),
            format!("t{}", idx + 1),
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("dqx{idx}"),
            (&cur, &xd),
            (0.5, 0),
            false,
        );
        inits.push(tensor_i8(&w, &[1, 1, 1], &[1]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("dqw{idx}"),
            (&w, &wd),
            (0.5, 0),
            false,
        );
        nodes.push(node(
            "Conv",
            &format!("c{idx}"),
            &[&xd, &wd],
            &[&cf],
            vec![
                attr_ints("dilations", &[1]),
                attr_ints("pads", &[0, 0]),
                attr_ints("strides", &[1]),
            ],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("qc{idx}"),
            (&cf, &nxt),
            (0.5, 0),
            true,
        );
    }
    let too_many_layers = build_model(
        vec![value_info("x", FLOAT, &[1, 1, 4])],
        vec![value_info("y", INT64, &[1])],
        inits,
        nodes,
    );
    assert!(matches!(
        parse_tcn_onnx(&too_many_layers, "too_many", labels),
        Err(TcnError::InvalidDimension {
            field: "layers",
            value: 9,
            min: 1,
            max: MAX_TCN_LAYERS,
        })
    ));
}
