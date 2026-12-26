use crate::onnx_builder::{
    add_qdq_pair, add_qparams, attr_f, attr_i, build_model, node, tensor_f32, tensor_i8,
    tensor_i32, tensor_i64, value_info, verify_rmir_and_pisa,
};
use recant_onnx::ImportError;
use recant_onnx::linear::{LinearLayer, LinearRequant};
use recant_onnx::revnet::{
    CouplingFn, RevBlock, RevNet, eval_backward, eval_forward, import, lower,
};
use recant_onnx::tensor::{FLOAT, INT8, INT32};

fn revnet_qdq_model(depth: usize, d: usize, two_layer: bool) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    let total = (2 * d) as i64;
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    inits.push(tensor_i64("sp", &[2], &[d as i64, d as i64]));
    nodes.push(node(
        "Split",
        "split0",
        &["xq", "sp"],
        &["a0", "b0"],
        vec![attr_i("axis", 1)],
    ));
    let mut cur_a = "a0".to_string();
    let mut cur_b = "b0".to_string();
    for blk in 0..depth {
        for half in 0..2 {
            let tag = format!("b{blk}_{}", if half == 0 { "f" } else { "g" });
            let (dst_stream, src_stream) = if half == 0 {
                (cur_a.clone(), cur_b.clone())
            } else {
                (cur_b.clone(), cur_a.clone())
            };
            let dq_src = format!("{tag}_dqs");
            add_qdq_pair(
                &mut nodes,
                &mut inits,
                &dq_src,
                (&src_stream, &dq_src),
                (0.5, 0),
                false,
            );
            let branch_out = if two_layer {
                let h = d + 1;
                let w1: Vec<i8> = (0..h * d)
                    .map(|k| (((k + blk + half) % 5) as i8) - 2)
                    .collect();
                let w1n = format!("{tag}_w1");
                inits.push(tensor_i8(&w1n, &[h as i64, d as i64], &w1));
                let dqw1 = format!("{tag}_dqw1");
                add_qdq_pair(
                    &mut nodes,
                    &mut inits,
                    &dqw1,
                    (&w1n, &dqw1),
                    (0.5, 0),
                    false,
                );
                let g1 = format!("{tag}_g1");
                nodes.push(node(
                    "Gemm",
                    &g1,
                    &[&dq_src, &dqw1],
                    &[&g1],
                    vec![
                        attr_f("alpha", 1.0),
                        attr_f("beta", 1.0),
                        attr_i("transB", 1),
                    ],
                ));
                let r1 = format!("{tag}_r1");
                nodes.push(node("Relu", &r1, &[&g1], &[&r1], vec![]));
                let q1 = format!("{tag}_q1");
                add_qdq_pair(&mut nodes, &mut inits, &q1, (&r1, &q1), (0.5, -128), true);
                let dq1 = format!("{tag}_dq1");
                add_qdq_pair(
                    &mut nodes,
                    &mut inits,
                    &dq1,
                    (&q1, &dq1),
                    (0.5, -128),
                    false,
                );
                let w2: Vec<i8> = (0..d * h)
                    .map(|k| (((k * 3 + blk + half) % 5) as i8) - 2)
                    .collect();
                let w2n = format!("{tag}_w2");
                inits.push(tensor_i8(&w2n, &[d as i64, h as i64], &w2));
                let dqw2 = format!("{tag}_dqw2");
                add_qdq_pair(
                    &mut nodes,
                    &mut inits,
                    &dqw2,
                    (&w2n, &dqw2),
                    (0.5, 0),
                    false,
                );
                let g2 = format!("{tag}_g2");
                nodes.push(node(
                    "Gemm",
                    &g2,
                    &[&dq1, &dqw2],
                    &[&g2],
                    vec![
                        attr_f("alpha", 1.0),
                        attr_f("beta", 1.0),
                        attr_i("transB", 1),
                    ],
                ));
                let q2 = format!("{tag}_q2");
                add_qdq_pair(&mut nodes, &mut inits, &q2, (&g2, &q2), (0.5, 0), true);
                q2
            } else {
                let w: Vec<i8> = (0..d * d)
                    .map(|k| (((k * 2 + blk + half + 1) % 7) as i8) - 3)
                    .collect();
                let wn = format!("{tag}_w");
                inits.push(tensor_i8(&wn, &[d as i64, d as i64], &w));
                let dqw = format!("{tag}_dqw");
                add_qdq_pair(&mut nodes, &mut inits, &dqw, (&wn, &dqw), (0.5, 0), false);
                let bn = format!("{tag}_b");
                let bvals: Vec<i32> = (0..d).map(|j| ((j + blk + half) as i32) - 1).collect();
                inits.push(tensor_i32(&bn, &[d as i64], &bvals));
                inits.push(tensor_f32(&format!("{tag}_bs"), &[], &[0.25]));
                inits.push(tensor_i32(&format!("{tag}_bz"), &[], &[0]));
                let dqb = format!("{tag}_dqb");
                nodes.push(node(
                    "DequantizeLinear",
                    &dqb,
                    &[&bn, &format!("{tag}_bs"), &format!("{tag}_bz")],
                    &[&dqb],
                    vec![],
                ));
                let gn = format!("{tag}_g");
                nodes.push(node(
                    "Gemm",
                    &gn,
                    &[&dq_src, &dqw, &dqb],
                    &[&gn],
                    vec![
                        attr_f("alpha", 1.0),
                        attr_f("beta", 1.0),
                        attr_i("transB", 1),
                    ],
                ));
                let qn = format!("{tag}_q");
                add_qdq_pair(&mut nodes, &mut inits, &qn, (&gn, &qn), (0.5, 0), true);
                qn
            };
            let next_stream = format!("{tag}_out");
            nodes.push(node(
                "Add",
                &format!("{tag}_add"),
                &[&dst_stream, &branch_out],
                &[&next_stream],
                vec![],
            ));
            if half == 0 {
                cur_a = next_stream;
            } else {
                cur_b = next_stream;
            }
        }
    }
    nodes.push(node(
        "Concat",
        "concat0",
        &[&cur_a, &cur_b],
        &["joined"],
        vec![attr_i("axis", 1)],
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqy",
        ("joined", "y"),
        (0.5, 0),
        false,
    );
    build_model(
        vec![value_info("x", FLOAT, &[1, total])],
        vec![value_info("y", FLOAT, &[1, total])],
        inits,
        nodes,
    )
}

fn revnet_seq_qlinear_model(depth: usize) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    nodes.push(node(
        "Split",
        "split0",
        &["x"],
        &["a0", "b0"],
        vec![attr_i("axis", -1)],
    ));
    let mut cur_a = "a0".to_string();
    let mut cur_b = "b0".to_string();
    for blk in 0..depth {
        for half in 0..2 {
            let tag = format!("q{blk}_{half}");
            let (dst, src) = if half == 0 {
                (cur_a.clone(), cur_b.clone())
            } else {
                (cur_b.clone(), cur_a.clone())
            };
            add_qparams(&mut inits, &format!("{tag}_a"), 0.5, 0);
            add_qparams(&mut inits, &format!("{tag}_w"), 0.5, 0);
            add_qparams(&mut inits, &format!("{tag}_y"), 0.5, 0);
            let wvals = [(blk as i8) + 1, -2 + (half as i8), 1, 2 - (half as i8)];
            let wn = format!("{tag}_wt");
            inits.push(tensor_i8(&wn, &[2, 2], &wvals));
            let mm_out = format!("{tag}_mm");
            nodes.push(node(
                "QLinearMatMul",
                &mm_out,
                &[
                    &src,
                    &format!("{tag}_a_s"),
                    &format!("{tag}_a_z"),
                    &wn,
                    &format!("{tag}_w_s"),
                    &format!("{tag}_w_z"),
                    &format!("{tag}_y_s"),
                    &format!("{tag}_y_z"),
                ],
                &[&mm_out],
                vec![],
            ));
            let next = format!("{tag}_sum");
            nodes.push(node("Add", &next, &[&dst, &mm_out], &[&next], vec![]));
            if half == 0 {
                cur_a = next;
            } else {
                cur_b = next;
            }
        }
    }
    nodes.push(node(
        "Concat",
        "concat0",
        &[&cur_a, &cur_b],
        &["y"],
        vec![attr_i("axis", -1)],
    ));
    build_model(
        vec![value_info("x", INT8, &[1, 2, 4])],
        vec![value_info("y", INT8, &[1, 2, 4])],
        inits,
        nodes,
    )
}

#[test]
fn revnet_coupling_has_zero_activation_storage_across_arbitrary_depth_and_inverts_in_place() {
    let x = [9, -4, 7, -6, 3, 5];
    let mut var_counts = Vec::new();
    for depth in [1usize, 2, 4, 6] {
        let prog = import(&revnet_qdq_model(depth, 3, false)).expect("revnet import");
        assert_eq!(prog.net.blocks.len(), depth);
        assert_eq!(
            prog.layout.hidden.len(),
            0,
            "zero activation storage at depth {depth}"
        );
        assert_eq!(prog.layout.input, prog.layout.output, "in-place streams");
        assert_eq!(prog.layout.vars.len(), 6 + 3);
        var_counts.push(prog.layout.vars.len());
        let want = eval_forward(&prog.net, &x);
        assert_eq!(eval_backward(&prog.net, &want), x, "analytical inverse");
        let start = prog.layout.store(&x, &prog.rom);
        verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, true, true);
    }
    assert!(
        var_counts.iter().all(|&c| c == 9),
        "O(1) store across depth"
    );
}

#[test]
fn revnet_two_layer_mlp_and_sequence_qlinear_blocks_reverse_with_constant_workspace() {
    let x = [5, -7, 4, -2];
    let prog = import(&revnet_qdq_model(3, 2, true)).expect("2-layer RevNet");
    assert_eq!(prog.net.blocks.len(), 3);
    assert_eq!(prog.layout.hidden.len(), 3, "shared O(1) inner workspace");
    let want = eval_forward(&prog.net, &x);
    assert_eq!(eval_backward(&prog.net, &want), x);
    let start = prog.layout.store(&x, &prog.rom);
    verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, true, true);

    let seq_x = [3, -2, 5, -4, 1, 6, -3, 2];
    let seq = import(&revnet_seq_qlinear_model(2)).expect("seq QLinearMatMul RevNet");
    assert_eq!(seq.layout.hidden.len(), 0);
    let want_seq = eval_forward(&seq.net, &seq_x);
    assert_eq!(eval_backward(&seq.net, &want_seq), seq_x);
    let start_seq = seq.layout.store(&seq_x, &seq.rom);
    verify_rmir_and_pisa(&seq.source, &seq.layout, &start_seq, &want_seq, true, true);
}

#[test]
fn revnet_qdq_wrapped_add_parses_and_reverses_bit_exact() {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    nodes.push(node(
        "Split",
        "split0",
        &["xq"],
        &["a0", "b0"],
        vec![attr_i("axis", 1)],
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqa0",
        ("a0", "a0f"),
        (0.5, 0),
        false,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqb0_f",
        ("b0", "b0f"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i8("wf", &[2, 2], &[2, -1, 1, 3]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqwf",
        ("wf", "wff"),
        (0.5, 0),
        false,
    );
    nodes.push(node("MatMul", "mmf", &["b0f", "wff"], &["mf"], vec![]));
    add_qdq_pair(&mut nodes, &mut inits, "qf", ("mf", "fq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqf", ("fq", "ff"), (0.5, 0), false);
    nodes.push(node("Add", "addf", &["a0f", "ff"], &["a1f"], vec![]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qa1",
        ("a1f", "a1q"),
        (0.5, 0),
        true,
    );

    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqb0_g",
        ("b0", "b0g"),
        (0.5, 0),
        false,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqa1",
        ("a1q", "a1g"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i8("wg", &[2, 2], &[-2, 1, 3, -1]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqwg",
        ("wg", "wgf"),
        (0.5, 0),
        false,
    );
    nodes.push(node("MatMul", "mmg", &["a1g", "wgf"], &["mg"], vec![]));
    add_qdq_pair(&mut nodes, &mut inits, "qg", ("mg", "gq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqg", ("gq", "gf"), (0.5, 0), false);
    nodes.push(node("Add", "addg", &["b0g", "gf"], &["b1f"], vec![]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qb1",
        ("b1f", "b1q"),
        (0.5, 0),
        true,
    );

    nodes.push(node(
        "Concat",
        "concat0",
        &["a1q", "b1q"],
        &["joined"],
        vec![attr_i("axis", 1)],
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqy",
        ("joined", "y"),
        (0.5, 0),
        false,
    );
    let bytes = build_model(
        vec![value_info("x", FLOAT, &[1, 4])],
        vec![value_info("y", FLOAT, &[1, 4])],
        inits,
        nodes,
    );
    let prog = import(&bytes).expect("QDQ-wrapped Add RevNet");
    assert_eq!(prog.layout.hidden.len(), 0);
    let x = [6, -5, 4, -7];
    let want = eval_forward(&prog.net, &x);
    assert_eq!(eval_backward(&prog.net, &want), x);
    let start = prog.layout.store(&x, &prog.rom);
    verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, true, true);
}

#[test]
fn revnet_refuses_odd_width_and_bad_split_axis() {
    let bad_width = build_model(
        vec![value_info("x", INT8, &[1, 5])],
        vec![value_info("y", INT8, &[1, 5])],
        vec![],
        vec![node(
            "Split",
            "sp",
            &["x"],
            &["a", "b"],
            vec![attr_i("axis", 1)],
        )],
    );
    assert!(matches!(import(&bad_width), Err(ImportError::Graph(_))));

    let bad_axis = build_model(
        vec![value_info("x", INT8, &[1, 4])],
        vec![value_info("y", INT8, &[1, 4])],
        vec![],
        vec![node(
            "Split",
            "sp",
            &["x"],
            &["a", "b"],
            vec![attr_i("axis", 0)],
        )],
    );
    assert!(matches!(
        import(&bad_axis),
        Err(ImportError::Attribute { attribute, .. }) if attribute == "axis"
    ));
}

fn revnet_seq_qlinear_sized(tokens: i64, split_axis: i64, concat_axis: i64) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    nodes.push(node(
        "Split",
        "split0",
        &["x"],
        &["a0", "b0"],
        vec![attr_i("axis", split_axis)],
    ));
    let mut cur_a = "a0".to_string();
    let mut cur_b = "b0".to_string();
    for half in 0..2 {
        let tag = format!("q0_{half}");
        let (dst, src) = if half == 0 {
            (cur_a.clone(), cur_b.clone())
        } else {
            (cur_b.clone(), cur_a.clone())
        };
        add_qparams(&mut inits, &format!("{tag}_a"), 0.5, 0);
        add_qparams(&mut inits, &format!("{tag}_w"), 0.5, 0);
        add_qparams(&mut inits, &format!("{tag}_y"), 0.5, 0);
        let wvals = [2, -1 + (half as i8), 1, 2 - (half as i8)];
        let wn = format!("{tag}_wt");
        inits.push(tensor_i8(&wn, &[2, 2], &wvals));
        let mm_out = format!("{tag}_mm");
        nodes.push(node(
            "QLinearMatMul",
            &mm_out,
            &[
                &src,
                &format!("{tag}_a_s"),
                &format!("{tag}_a_z"),
                &wn,
                &format!("{tag}_w_s"),
                &format!("{tag}_w_z"),
                &format!("{tag}_y_s"),
                &format!("{tag}_y_z"),
            ],
            &[&mm_out],
            vec![],
        ));
        let next = format!("{tag}_sum");
        nodes.push(node("Add", &next, &[&dst, &mm_out], &[&next], vec![]));
        if half == 0 {
            cur_a = next;
        } else {
            cur_b = next;
        }
    }
    nodes.push(node(
        "Concat",
        "concat0",
        &[&cur_a, &cur_b],
        &["y"],
        vec![attr_i("axis", concat_axis)],
    ));
    build_model(
        vec![value_info("x", INT8, &[1, tokens, 4])],
        vec![value_info("y", INT8, &[1, tokens, 4])],
        inits,
        nodes,
    )
}

#[test]
fn revnet_multi_token_split_concat_axis_minus_one_matches_per_token_oracle() {
    let single = import(&revnet_seq_qlinear_sized(1, 2, 2)).expect("rank-3 single-token RevNet");
    let double = import(&revnet_seq_qlinear_sized(2, -1, -1)).expect("rank-3 two-token RevNet");
    let t0 = [7, -5, 4, -3];
    let t1 = [-9, 6, -2, 8];
    let want0 = eval_forward(&single.net, &t0);
    let want1 = eval_forward(&single.net, &t1);
    let both: Vec<i32> = t0.into_iter().chain(t1).collect();
    let want_both: Vec<i32> = want0.into_iter().chain(want1).collect();
    assert_eq!(
        eval_forward(&double.net, &both),
        want_both,
        "token-major [S, 2*d] layout must match independent per-token Split/Concat on last axis"
    );
    assert_eq!(eval_backward(&double.net, &want_both), both);
    let start = double.layout.store(&both, &double.rom);
    verify_rmir_and_pisa(
        &double.source,
        &double.layout,
        &start,
        &want_both,
        true,
        true,
    );

    let bad_axis_rank3 = revnet_seq_qlinear_sized(1, 1, 2);
    assert!(matches!(
        import(&bad_axis_rank3),
        Err(ImportError::Attribute { attribute, .. }) if attribute == "axis"
    ));
}

#[test]
fn revnet_refuses_scale_or_zero_point_mismatch_int32_input_and_oversized_direct_api() {
    let mut bad_scale = revnet_qdq_model(1, 2, false);
    let mut ms = crate::import::decode(&bad_scale);
    ms.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "b0_f_q_s"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(0.25f32.to_le_bytes().to_vec())));
                },
            )
        },
    );
    bad_scale = crate::import::encode(&ms);
    assert!(matches!(import(&bad_scale), Err(ImportError::Graph(_))));

    let mut bad_zp = revnet_qdq_model(1, 2, false);
    let mut mz = crate::import::decode(&bad_zp);
    mz.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "qx_z"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(vec![5u8])));
                },
            )
        },
    );
    bad_zp = crate::import::encode(&mz);
    assert!(matches!(import(&bad_zp), Err(ImportError::Graph(_))));

    let int32_in = build_model(
        vec![value_info("x", INT32, &[1, 4])],
        vec![value_info("y", INT32, &[1, 4])],
        vec![],
        vec![node(
            "Split",
            "sp",
            &["x"],
            &["a", "b"],
            vec![attr_i("axis", 1)],
        )],
    );
    assert!(matches!(
        import(&int32_in),
        Err(ImportError::IoShape { .. })
    ));

    let big_layer = LinearLayer {
        w: vec![1; 128 * 128],
        n: 128,
        k: 128,
        tokens: 8,
        bias: vec![0; 128],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let big_net = RevNet {
        stream_width: 128,
        tokens: 8,
        blocks: vec![RevBlock {
            f: CouplingFn {
                layers: vec![big_layer.clone()],
            },
            g: CouplingFn {
                layers: vec![big_layer],
            },
        }],
        input: None,
        output: None,
    };
    assert!(matches!(lower(&big_net), Err(ImportError::Graph(_))));
}

#[test]
fn revnet_int8_input_refuses_mismatched_scale_nonzero_zp_and_g_stream_drift() {
    let mut bad_in_scale = revnet_seq_qlinear_model(1);
    let mut m1 = crate::import::decode(&bad_in_scale);
    m1.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "q0_0_a_s"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(0.25f32.to_le_bytes().to_vec())));
                },
            )
        },
    );
    bad_in_scale = crate::import::encode(&m1);
    assert!(matches!(import(&bad_in_scale), Err(ImportError::Graph(_))));

    let mut bad_in_zp = revnet_seq_qlinear_model(1);
    let mut m2 = crate::import::decode(&bad_in_zp);
    m2.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "q0_0_a_z"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(vec![5u8])));
                },
            )
        },
    );
    bad_in_zp = crate::import::encode(&m2);
    assert!(matches!(import(&bad_in_zp), Err(ImportError::Graph(_))));

    let mut bad_g_drift = revnet_seq_qlinear_model(2);
    let mut m3 = crate::import::decode(&bad_g_drift);
    m3.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "q0_1_y_s"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(0.25f32.to_le_bytes().to_vec())));
                },
            );
            g.edit(
                5,
                |t| t.is(8, "q1_0_a_s"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(0.25f32.to_le_bytes().to_vec())));
                },
            );
        },
    );
    bad_g_drift = crate::import::encode(&m3);
    assert!(matches!(import(&bad_g_drift), Err(ImportError::Graph(_))));
}
