//! Tie-breaking, boundary dimensions, shift/sum/exact-head parity, ONNX
//! protobuf roundtrip, and JSON/Markdown report tests for TCN classifiers.

use super::{PisaEmuTcnExecutor, baby_jev_labels, baby_jev_spec};
use crate::onnx_builder::{
    add_qdq_pair, attr_f, attr_i, attr_ints, build_model, node, tensor_f32, tensor_i8, tensor_i32,
    tensor_i64, value_info,
};
use recant_onnx::parse_tcn::parse_tcn_onnx;
use recant_onnx::tcn::{
    TcnHead, TcnHeadRequant, TcnLayer, TcnPool, TcnPoolKind, TcnPoolRequant, TcnRequant,
    TcnStreamSpec, eval_tcn_argmax,
};
use recant_onnx::tcn_proto::encode_tcn_onnx;
use recant_onnx::tcn_report::{
    TCN_REPORT_SCHEMA_VERSION, render_tcn_report_json, render_tcn_report_markdown,
};
use recant_onnx::tcn_stream::TcnStreamRunner;
use recant_onnx::tensor::{FLOAT, INT8, INT64};

#[test]
fn tcn_argmax_tie_breaking_and_max_16_classes_on_emu() {
    assert_eq!(eval_tcn_argmax(&[5, 5, 5, 5]).unwrap(), 0);
    assert_eq!(eval_tcn_argmax(&[-10, 7, 7, 4, 7]).unwrap(), 1);
    assert_eq!(eval_tcn_argmax(&[-50, -20, -10, -10]).unwrap(), 2);

    let cases = [
        (vec![0, 0, 0, 0, 0], 0usize),
        (vec![-5, 12, 12, 3, 12], 1usize),
        (vec![-80, -40, -15, -15, -20], 2usize),
        (vec![-100, -100, -100, -100, 10], 4usize),
    ];
    for (biases, expected_class) in cases {
        let spec = TcnStreamSpec {
            name: "tie_probe".to_string(),
            window_len: 4,
            in_channels: 1,
            layers: vec![TcnLayer::causal(
                1,
                1,
                2,
                1,
                vec![0, 0],
                vec![0],
                TcnRequant::Shift {
                    input_zero: 0,
                    weight_zero: 0,
                    output_zero: 0,
                    shift: 0,
                },
                false,
                false,
            )],
            pool: TcnPool {
                kind: TcnPoolKind::GlobalSum,
                requant: TcnPoolRequant::Shift {
                    input_zero: 0,
                    output_zero: 0,
                    shift: 0,
                },
            },
            head: TcnHead {
                in_channels: 1,
                num_classes: 5,
                weights: vec![0; 5],
                biases,
                requant: TcnHeadRequant::Exact {
                    input_zero: 0,
                    weight_zero: 0,
                },
            },
            class_labels: baby_jev_labels(),
        };
        let mut runner = TcnStreamRunner::new(&spec).expect("tie runner");
        let mut emu = PisaEmuTcnExecutor::new(runner.program());
        let trace = runner.step_with(&[17], &mut emu).expect("emu step");
        assert_eq!(trace.predicted_class_id, expected_class);
        assert!(trace.scratch_zero_verified);
        assert!(trace.reverse_roundtrip_verified);
    }

    let mut biases_16 = vec![-5; 16];
    biases_16[7] = 20;
    biases_16[15] = 20;
    let labels_16: Vec<String> = (0..16).map(|i| format!("CLS_{i}")).collect();
    let max_cls_spec = TcnStreamSpec {
        name: "max_16_classes_min_window".to_string(),
        window_len: 1,
        in_channels: 1,
        layers: vec![TcnLayer::causal(
            1,
            1,
            1,
            1,
            vec![1],
            vec![0],
            TcnRequant::Shift {
                input_zero: 0,
                weight_zero: 0,
                output_zero: 0,
                shift: 0,
            },
            false,
            false,
        )],
        pool: TcnPool {
            kind: TcnPoolKind::GlobalAvg,
            requant: TcnPoolRequant::Shift {
                input_zero: 0,
                output_zero: 0,
                shift: 0,
            },
        },
        head: TcnHead {
            in_channels: 1,
            num_classes: 16,
            weights: vec![0; 16],
            biases: biases_16,
            requant: TcnHeadRequant::Exact {
                input_zero: 0,
                weight_zero: 0,
            },
        },
        class_labels: labels_16,
    };
    let mut runner16 = TcnStreamRunner::new(&max_cls_spec).expect("16-class runner");
    let mut emu16 = PisaEmuTcnExecutor::new(runner16.program());
    let rep16 = runner16
        .run_stream_with(&[vec![9], vec![-3]], &mut emu16)
        .expect("16-class emu run");
    assert_eq!(rep16.output_horizon_bits, 4);
    assert_eq!(rep16.steps[0].predicted_class_id, 7);
    assert_eq!(rep16.burn_ops, 0);
    assert_eq!(rep16.residual_garbage_cells, 0);
}

#[test]
fn tcn_shift_global_sum_and_exact_head_parity_on_emu() {
    let spec = TcnStreamSpec {
        name: "shift_sum_exact".to_string(),
        window_len: 6,
        in_channels: 2,
        layers: vec![
            TcnLayer::causal(
                2,
                2,
                3,
                1,
                vec![3, -2, 4, 1, 2, -1, -2, 3, 1, 4, -1, 2],
                vec![10, -8],
                TcnRequant::Shift {
                    input_zero: -5,
                    weight_zero: 1,
                    output_zero: -5,
                    shift: 3,
                },
                true,
                true,
            ),
            TcnLayer::causal(
                2,
                3,
                2,
                2,
                vec![2, -1, 1, 3, -2, 2, 1, -3, 3, 1, -2, 2],
                vec![4, -5, 2],
                TcnRequant::Shift {
                    input_zero: -5,
                    weight_zero: 0,
                    output_zero: 3,
                    shift: 2,
                },
                false,
                false,
            ),
        ],
        pool: TcnPool {
            kind: TcnPoolKind::GlobalSum,
            requant: TcnPoolRequant::Shift {
                input_zero: 3,
                output_zero: 0,
                shift: 2,
            },
        },
        head: TcnHead {
            in_channels: 3,
            num_classes: 4,
            weights: vec![4, -2, 3, -3, 5, 1, 2, 2, -4, -1, -3, 6],
            biases: vec![12, -7, 3, -2],
            requant: TcnHeadRequant::Exact {
                input_zero: 0,
                weight_zero: 0,
            },
        },
        class_labels: vec!["A".into(), "B".into(), "C".into(), "D".into()],
    };
    let frames = vec![
        vec![-128, 127],
        vec![127, -128],
        vec![60, 45],
        vec![-40, -90],
        vec![12, -33],
        vec![99, 88],
        vec![-128, -128],
    ];
    let mut runner = TcnStreamRunner::new(&spec).expect("runner");
    let mut emu = PisaEmuTcnExecutor::new(runner.program());
    let rep = runner.run_stream_with(&frames, &mut emu).expect("emu run");
    assert_eq!(rep.steps.len(), frames.len());
    assert_eq!(rep.burn_ops, 0);
    assert_eq!(rep.residual_garbage_cells, 0);
    assert_eq!(rep.output_horizon_bits, 2);
}

fn build_trans_b_zero_onnx(explicit_trans_b: bool, reducesum_keepdims_zero: bool) -> Vec<u8> {
    let mut nodes = Vec::new();
    let mut inits = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "dq_x", ("x", "xd"), (0.5, 0), false);
    inits.push(tensor_i8("w0", &[2, 1, 2], &[2, -1, -2, 3]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_w0",
        ("w0", "w0d"),
        (0.5, 0),
        false,
    );
    nodes.push(node(
        "Conv",
        "c0",
        &["xd", "w0d"],
        &["c0_f"],
        vec![
            attr_ints("dilations", &[2]),
            attr_ints("pads", &[2, 0]),
            attr_ints("strides", &[1]),
        ],
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "q0",
        ("c0_f", "c0_q"),
        (0.5, 0),
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_p",
        ("c0_q", "pd"),
        (0.5, 0),
        false,
    );
    let head_in = if reducesum_keepdims_zero {
        inits.push(tensor_i64("rs_ax", &[1], &[2]));
        nodes.push(node(
            "ReduceSum",
            "rsum",
            &["pd", "rs_ax"],
            &["pf"],
            vec![attr_i("keepdims", 0)],
        ));
        add_qdq_pair(&mut nodes, &mut inits, "qp", ("pf", "pq"), (0.5, 0), true);
        "pq"
    } else {
        nodes.push(node("GlobalAveragePool", "gap", &["pd"], &["pf"], vec![]));
        add_qdq_pair(&mut nodes, &mut inits, "qp", ("pf", "pq"), (0.5, 0), true);
        inits.push(tensor_i64("sq_ax", &[1], &[2]));
        nodes.push(node("Squeeze", "sq", &["pq", "sq_ax"], &["flat"], vec![]));
        "flat"
    };
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_h",
        (head_in, "hd"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i8("hw", &[2, 3], &[1, -1, 2, -2, 3, 1]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_hw",
        ("hw", "hwd"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i32("hb", &[3], &[1, 0, -1]));
    inits.push(tensor_f32("hb_s", &[], &[0.25]));
    inits.push(tensor_i32("hb_z", &[], &[0]));
    nodes.push(node(
        "DequantizeLinear",
        "dq_hb",
        &["hb", "hb_s", "hb_z"],
        &["hbd"],
        vec![],
    ));
    let mut gemm_attrs = vec![attr_f("alpha", 1.0), attr_f("beta", 1.0)];
    if explicit_trans_b {
        gemm_attrs.push(attr_i("transA", 0));
        gemm_attrs.push(attr_i("transB", 0));
    }
    nodes.push(node(
        "Gemm",
        "gemm",
        &["hd", "hwd", "hbd"],
        &["lg_f"],
        gemm_attrs,
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qlg",
        ("lg_f", "lg_q"),
        (0.5, 0),
        true,
    );
    let out_info = if explicit_trans_b {
        nodes.push(node(
            "ArgMax",
            "am",
            &["lg_q"],
            &["y"],
            vec![
                attr_i("axis", 1),
                attr_i("keepdims", 0),
                attr_i("select_last_index", 0),
            ],
        ));
        value_info("y", INT64, &[1])
    } else {
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dqlg",
            ("lg_q", "y"),
            (0.5, 0),
            false,
        );
        value_info("y", FLOAT, &[1, 3])
    };
    build_model(
        vec![value_info("x", INT8, &[1, 1, 4])],
        vec![out_info],
        inits,
        nodes,
    )
}

#[test]
fn tcn_onnx_protobuf_roundtrip_and_emu_parity() {
    let avg_spec = baby_jev_spec();
    let avg_bytes = encode_tcn_onnx(&avg_spec).expect("encode avg onnx");
    let parsed_avg =
        parse_tcn_onnx(&avg_bytes, "baby_jev_dilated_tcn", baby_jev_labels()).expect("parse avg");
    assert_eq!(parsed_avg, avg_spec);

    let mut sum_spec = avg_spec.clone();
    sum_spec.name = "baby_jev_sum".to_string();
    sum_spec.pool.kind = TcnPoolKind::GlobalSum;
    let sum_bytes = encode_tcn_onnx(&sum_spec).expect("encode sum onnx");
    let parsed_sum =
        parse_tcn_onnx(&sum_bytes, "baby_jev_sum", baby_jev_labels()).expect("parse sum");
    assert_eq!(parsed_sum, sum_spec);

    let mut runner = TcnStreamRunner::new(&parsed_sum).expect("runner from parsed onnx");
    let mut emu = PisaEmuTcnExecutor::new(runner.program());
    let rep = runner
        .run_stream_with(&[vec![20, -15], vec![-45, 70], vec![90, 10]], &mut emu)
        .expect("emu run on parsed onnx");
    assert_eq!(rep.burn_ops, 0);
    assert_eq!(rep.residual_garbage_cells, 0);

    let raw_model = build_trans_b_zero_onnx(false, false);
    let alt_spec = parse_tcn_onnx(
        &raw_model,
        "alt_logit_tail",
        vec!["C0".into(), "C1".into(), "C2".into()],
    )
    .expect("parse alt logit-tail model");
    assert_eq!(alt_spec.head.weights, vec![1, -2, -1, 3, 2, 1]);
    let mut alt_runner = TcnStreamRunner::new(&alt_spec).expect("alt runner");
    let alt_rep = alt_runner
        .run_stream(&[vec![10], vec![-12], vec![25]])
        .expect("alt run");
    assert_eq!(alt_rep.burn_ops, 0);
}

#[test]
fn tcn_onnx_explicit_trans_b_zero_and_reducesum_keepdims_zero_parity() {
    let raw_model = build_trans_b_zero_onnx(true, true);
    let spec = parse_tcn_onnx(
        &raw_model,
        "explicit_trans_b_zero",
        vec!["C0".into(), "C1".into(), "C2".into()],
    )
    .expect("parse explicit transB=0 and ReduceSum keepdims=0 model");
    assert_eq!(spec.head.weights, vec![1, -2, -1, 3, 2, 1]);
    assert_eq!(spec.pool.kind, TcnPoolKind::GlobalSum);
    let frames = vec![vec![10], vec![-12], vec![25], vec![-30]];
    let mut rmir_runner = TcnStreamRunner::new(&spec).expect("rmir runner");
    let rmir_rep = rmir_runner.run_stream(&frames).expect("rmir run");
    let mut emu_runner = TcnStreamRunner::new(&spec).expect("emu runner");
    let mut emu = PisaEmuTcnExecutor::new(emu_runner.program());
    let emu_rep = emu_runner
        .run_stream_with(&frames, &mut emu)
        .expect("emu run");
    assert_eq!(rmir_rep.steps.len(), frames.len());
    assert_eq!(emu_rep.burn_ops, 0);
    assert_eq!(emu_rep.residual_garbage_cells, 0);
    for (r, e) in rmir_rep.steps.iter().zip(&emu_rep.steps) {
        assert_eq!(r.predicted_class_id, e.predicted_class_id);
        assert_eq!(r.reference_logits, e.reference_logits);
    }
}

#[test]
fn tcn_report_json_rfc8259_escaping_finiteness_and_markdown() {
    let mut spec = baby_jev_spec();
    spec.name = "baby\"jev\\tcn\n\t\u{0008}\u{000c}\u{0001}|pipe`tick".to_string();
    spec.class_labels[0] = "RUN\"N\\G\n|0`lbl".to_string();
    for lbl in spec.class_labels.iter_mut().skip(1) {
        lbl.push_str("`lbl");
    }
    let mut runner = TcnStreamRunner::new(&spec).expect("runner");
    let mut report = runner
        .run_stream(&[vec![12, -8], vec![-30, 44]])
        .expect("run");

    let json = render_tcn_report_json(&report);
    assert_eq!(json, render_tcn_report_json(&report));
    assert!(
        json.trim_end().chars().all(|ch| (ch as u32) >= 0x20),
        "compact JSON must contain no raw control characters"
    );
    assert!(json.contains(&format!(
        "\"schema_version\":\"{TCN_REPORT_SCHEMA_VERSION}\""
    )));
    assert!(json.contains("\"model_name\":\"baby\\\"jev\\\\tcn\\n\\t\\b\\f\\u0001|pipe`tick\""));
    assert!(json.contains("\"RUN\\\"N\\\\G\\n|0`lbl\""));
    assert!(json.contains("\"residual_garbage_cells\":0"));
    assert!(json.contains("\"burn_ops\":0"));
    assert!(json.contains("\"input_horizon_bits\":16"));
    assert!(json.contains("\"output_horizon_bits\":3"));
    assert!(json.contains("\"total_erasure_bits_per_step\":19"));
    assert!(json.contains("\"scratch_zero_verified\":true"));
    assert!(json.contains("\"reverse_roundtrip_verified\":true"));

    for bad_float in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        report.erasure_reduction_ratio = bad_float;
        let guarded_json = render_tcn_report_json(&report);
        assert!(guarded_json.contains("\"erasure_reduction_ratio\":null"));
        let guarded_md = render_tcn_report_markdown(&report);
        assert!(guarded_md.contains("| `erasure_reduction_ratio` | n/a |"));
    }

    let md = render_tcn_report_markdown(&report);
    assert!(md.contains("\\|pipe\\`tick"));
    assert!(md.contains("\\`lbl`"));
    assert!(md.contains("## Reversible Accounting Summary"));
    assert!(md.contains("## Streaming Trace"));
}
