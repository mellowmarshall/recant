use crate::onnx_builder::{
    add_qdq_pair, add_qparams, attr_i, attr_ints, build_model, node, tensor_f32, tensor_i8,
    value_info, verify_rmir_and_pisa,
};
use recant_onnx::ImportError;
use recant_onnx::attention::{
    ATTN_SCALE, AttnConfig, AttnSpec, EXP_SCALE, LUT_SIZE, ScaleSpec, SelfAttnBlock, eval_qkv,
    eval_scores, eval_self_attn, eval_softmax_row, import, lower, softmax_lut,
};
use recant_onnx::linear::{LinearLayer, LinearRequant};
use recant_onnx::tensor::{FLOAT, INT8, INT32};

fn qkv_qdq_attn_model(seq: i64, dk: i64, dv: i64, zq: i8, zk: i8, zv: i8, div_c: f32) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qq",
        ("q", "qq_o"),
        (0.25, zq),
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqq",
        ("qq_o", "qf"),
        (0.25, zq),
        false,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qk",
        ("k", "qk_o"),
        (0.25, zk),
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqk",
        ("qk_o", "kf"),
        (0.25, zk),
        false,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qv",
        ("v", "qv_o"),
        (0.25, zv),
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqv",
        ("qv_o", "vf"),
        (0.25, zv),
        false,
    );
    nodes.push(node(
        "Transpose",
        "tr_k",
        &["kf"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node("MatMul", "qk_mm", &["qf", "kt"], &["scores"], vec![]));
    inits.push(tensor_f32("scale_c", &[], &[div_c]));
    nodes.push(node(
        "Div",
        "scale_div",
        &["scores", "scale_c"],
        &["scaled"],
        vec![],
    ));
    nodes.push(node(
        "Softmax",
        "sm",
        &["scaled"],
        &["attn"],
        vec![attr_i("axis", -1)],
    ));
    nodes.push(node("MatMul", "av_mm", &["attn", "vf"], &["y"], vec![]));
    build_model(
        vec![
            value_info("q", FLOAT, &[1, seq, dk]),
            value_info("k", FLOAT, &[1, seq, dk]),
            value_info("v", FLOAT, &[1, seq, dv]),
        ],
        vec![value_info("y", FLOAT, &[1, seq, dv])],
        inits,
        nodes,
    )
}

fn qkv_qlinear_attn_model(seq: i64, dk: i64, dv: i64) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qparams(&mut inits, "pq", 0.5, -2);
    add_qparams(&mut inits, "pk", 0.5, 3);
    add_qparams(&mut inits, "ps", 0.5, 0);
    add_qparams(&mut inits, "pa", 0.5, 0);
    add_qparams(&mut inits, "pv", 0.5, -1);
    add_qparams(&mut inits, "py", 0.5, -1);
    nodes.push(node(
        "Transpose",
        "tr_k",
        &["k"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node(
        "QLinearMatMul",
        "qk_ql",
        &["q", "pq_s", "pq_z", "kt", "pk_s", "pk_z", "ps_s", "ps_z"],
        &["sq"],
        vec![],
    ));
    nodes.push(node(
        "DequantizeLinear",
        "dqs",
        &["sq", "ps_s", "ps_z"],
        &["sf"],
        vec![],
    ));
    inits.push(tensor_f32("mul_c", &[], &[0.5]));
    nodes.push(node("Mul", "sc", &["sf", "mul_c"], &["scaled"], vec![]));
    nodes.push(node(
        "Softmax",
        "sm",
        &["scaled"],
        &["af"],
        vec![attr_i("axis", 2)],
    ));
    nodes.push(node(
        "QuantizeLinear",
        "qa",
        &["af", "pa_s", "pa_z"],
        &["aq"],
        vec![],
    ));
    nodes.push(node(
        "QLinearMatMul",
        "av_ql",
        &["aq", "pa_s", "pa_z", "v", "pv_s", "pv_z", "py_s", "py_z"],
        &["y"],
        vec![],
    ));
    build_model(
        vec![
            value_info("q", INT8, &[1, seq, dk]),
            value_info("k", INT8, &[1, seq, dk]),
            value_info("v", INT8, &[1, seq, dv]),
        ],
        vec![value_info("y", INT8, &[1, seq, dv])],
        inits,
        nodes,
    )
}

fn self_attn_model(with_wo: bool) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    let proj_specs: [(&str, &[i8]); 3] = [
        ("k", &[1, -2, 2, 1]),
        ("v", &[2, 1, -1, 2]),
        ("q", &[2, -1, 1, 3]),
    ];
    for (p, w) in proj_specs {
        add_qparams(&mut inits, &format!("{p}_a"), 0.5, 0);
        add_qparams(&mut inits, &format!("{p}_w"), 0.5, 0);
        add_qparams(&mut inits, &format!("{p}_y"), 0.25, 0);
        let wn = format!("{p}_wt");
        inits.push(tensor_i8(&wn, &[2, 2], w));
        nodes.push(node(
            "QLinearMatMul",
            &format!("{p}_proj"),
            &[
                "xq",
                &format!("{p}_a_s"),
                &format!("{p}_a_z"),
                &wn,
                &format!("{p}_w_s"),
                &format!("{p}_w_z"),
                &format!("{p}_y_s"),
                &format!("{p}_y_z"),
            ],
            &[&format!("{p}_q")],
            vec![],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("dq_{p}"),
            (&format!("{p}_q"), &format!("{p}_f")),
            (0.25, 0),
            false,
        );
    }
    nodes.push(node(
        "Transpose",
        "tr_k",
        &["k_f"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node("MatMul", "qk_mm", &["q_f", "kt"], &["sc"], vec![]));
    inits.push(tensor_f32("inv_d", &[], &[0.5]));
    nodes.push(node("Mul", "sc_mul", &["sc", "inv_d"], &["scaled"], vec![]));
    nodes.push(node(
        "Softmax",
        "sm",
        &["scaled"],
        &["attn"],
        vec![attr_i("axis", -1)],
    ));
    let ctx_name = if with_wo { "ctx_f" } else { "y" };
    nodes.push(node(
        "MatMul",
        "av_mm",
        &["attn", "v_f"],
        &[ctx_name],
        vec![],
    ));
    if with_wo {
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "q_ctx",
            ("ctx_f", "ctx_q"),
            (0.25, 0),
            true,
        );
        add_qparams(&mut inits, "o_a", 0.25, 0);
        add_qparams(&mut inits, "o_w", 0.5, 0);
        add_qparams(&mut inits, "o_y", 0.5, 0);
        inits.push(tensor_i8("o_wt", &[2, 2], &[2, -1, 1, 2]));
        nodes.push(node(
            "QLinearMatMul",
            "wo_proj",
            &[
                "ctx_q", "o_a_s", "o_a_z", "o_wt", "o_w_s", "o_w_z", "o_y_s", "o_y_z",
            ],
            &["y_q"],
            vec![],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_y",
            ("y_q", "y"),
            (0.5, 0),
            false,
        );
    }
    build_model(
        vec![value_info("x", FLOAT, &[1, 2, 2])],
        vec![value_info("y", FLOAT, &[1, 2, 2])],
        inits,
        nodes,
    )
}

#[test]
fn softmax_lut_satisfies_law_l9_deterministic_invariants() {
    let lut = softmax_lut(16);
    assert_eq!(lut.table.len(), LUT_SIZE);
    assert_eq!(lut.table[0], EXP_SCALE);
    assert!(lut.table.windows(2).all(|w| w[0] >= w[1] && w[1] >= 0));
    let rows = [
        vec![10, 10, 10],
        vec![50, 0, -500],
        vec![-1000, -1001, -999, -2000],
        vec![0],
    ];
    for r in rows {
        let w = eval_softmax_row(&lut, &r);
        let sum: i32 = w.iter().sum();
        assert!(sum > 0 && sum <= ATTN_SCALE, "row {r:?} weights {w:?}");
        assert!(w.iter().all(|&v| v >= 0));
    }
    let (s1, t1) = ScaleSpec::from_real(0.125 * 0.125 * 0.5).expect("scale");
    assert_eq!((s1, t1), (ScaleSpec { mul: 1, shift: 3 }, 16));
    let (s2, t2) = ScaleSpec::from_real(0.25).expect("scale");
    assert_eq!((s2, t2), (ScaleSpec { mul: 1, shift: 2 }, 1));
}

#[test]
fn qkv_scaled_dot_product_attention_matches_reference_and_reverses_on_rmir_and_pisa() {
    let bytes = qkv_qdq_attn_model(3, 2, 2, 0, 0, 0, 2.0);
    let prog = import(&bytes).expect("qkv qdq attn");
    let AttnSpec::Qkv(cfg) = &prog.spec else {
        panic!("expected Qkv");
    };
    let q = [6, -4, 3, 5, -7, 2];
    let k = [5, -3, -2, 6, 4, -5];
    let v = [12, -8, -15, 20, 7, 11];
    let scores = eval_scores(cfg, &q, &k);
    assert_eq!(scores.len(), 9);
    let want = eval_qkv(cfg, &q, &k, &v);
    assert!(want.iter().all(|&y| (-128..=127).contains(&y)));
    let flat_in: Vec<i32> = q.into_iter().chain(k).chain(v).collect();
    let start = prog.layout.store(&flat_in, &prog.rom);
    verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, false, true);

    let ql_bytes = qkv_qlinear_attn_model(2, 2, 2);
    let ql = import(&ql_bytes).expect("qkv QLinearMatMul attn");
    let AttnSpec::Qkv(qcfg) = &ql.spec else {
        panic!("expected Qkv");
    };
    assert_eq!((qcfg.zq, qcfg.zk, qcfg.zv), (-2, 3, -1));
    let q2 = [8, -5, -4, 9];
    let k2 = [7, 2, -6, 5];
    let v2 = [-128, 127, 64, -64];
    let want2 = eval_qkv(qcfg, &q2, &k2, &v2);
    assert!(want2.iter().all(|&y| (-128..=127).contains(&y)));
    let in2: Vec<i32> = q2.into_iter().chain(k2).chain(v2).collect();
    let start2 = ql.layout.store(&in2, &ql.rom);
    verify_rmir_and_pisa(&ql.source, &ql.layout, &start2, &want2, false, true);

    let one_tok = AttnConfig {
        seq_len: 1,
        d_k: 2,
        d_v: 2,
        zq: 3,
        zk: -4,
        zv: 5,
        scale: ScaleSpec { mul: 3, shift: 2 },
        lut: softmax_lut(16),
    };
    let p1 = lower(&AttnSpec::Qkv(one_tok.clone())).expect("single-token attn");
    let (q1, k1, v1) = ([10, -20], [5, 7], [-42, 99]);
    let want1 = eval_qkv(&one_tok, &q1, &k1, &v1);
    assert_eq!(want1, v1, "single-token attention is identity on V");
    let in1: Vec<i32> = q1.into_iter().chain(k1).chain(v1).collect();
    let start1 = p1.layout.store(&in1, &p1.rom);
    verify_rmir_and_pisa(&p1.source, &p1.layout, &start1, &want1, false, true);
}

#[test]
fn self_attention_with_permuted_qkv_and_wo_verifies_zero_burn_and_reverses() {
    let x = [8, -6, -4, 10];
    for with_wo in [false, true] {
        let prog = import(&self_attn_model(with_wo)).expect("self-attn import");
        let AttnSpec::SelfAttn(blk) = &prog.spec else {
            panic!("expected SelfAttn");
        };
        assert_eq!(blk.wo.is_some(), with_wo);
        let want = eval_self_attn(blk, &x);
        let start = prog.layout.store(&x, &prog.rom);
        verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, false, true);
    }
}

#[test]
fn attention_refuses_bad_transpose_perm_softmax_axis_and_scale() {
    let mut bad_tr = qkv_qdq_attn_model(2, 2, 2, 0, 0, 0, 2.0);
    let mut m = crate::import::decode(&bad_tr);
    m.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                1,
                |n| n.is(4, "Transpose"),
                |n| {
                    n.0.retain(|f| f.0 != 5);
                    n.0.push((5, attr_ints("perm", &[0, 1, 2])));
                },
            )
        },
    );
    bad_tr = crate::import::encode(&m);
    assert!(matches!(
        import(&bad_tr),
        Err(ImportError::Attribute { attribute, .. }) if attribute == "perm"
    ));

    let mut bad_sm = qkv_qdq_attn_model(2, 2, 2, 0, 0, 0, 2.0);
    let mut m2 = crate::import::decode(&bad_sm);
    m2.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                1,
                |n| n.is(4, "Softmax"),
                |n| {
                    n.0.retain(|f| f.0 != 5);
                    n.0.push((5, attr_i("axis", 0)));
                },
            )
        },
    );
    bad_sm = crate::import::encode(&m2);
    assert!(matches!(
        import(&bad_sm),
        Err(ImportError::Attribute { attribute, .. }) if attribute == "axis"
    ));

    let bad_sc = qkv_qdq_attn_model(2, 2, 2, 0, 0, 0, 0.0);
    assert!(matches!(import(&bad_sc), Err(ImportError::Graph(_))));

    assert!(matches!(
        ScaleSpec::from_real(1e12),
        Err(ImportError::Graph(_))
    ));
    assert!(matches!(
        ScaleSpec::from_real(1e-12),
        Err(ImportError::Graph(_))
    ));

    let bad_lut = AttnConfig {
        seq_len: 2,
        d_k: 2,
        d_v: 2,
        zq: 0,
        zk: 0,
        zv: 0,
        scale: ScaleSpec { mul: 1, shift: 1 },
        lut: recant_onnx::attention::SoftmaxLut {
            table: vec![-1; LUT_SIZE],
            temp: 16,
        },
    };
    assert!(matches!(
        lower(&AttnSpec::Qkv(bad_lut)),
        Err(ImportError::Graph(_))
    ));
}

#[test]
fn self_attention_with_shared_input_dequantize_and_qdq_matmul_verifies_and_reverses() {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (0.5, 0), false);
    let specs: [(&str, &[i8]); 3] = [
        ("q", &[2, -1, 1, 3]),
        ("k", &[1, -2, 2, 1]),
        ("v", &[2, 1, -1, 2]),
    ];
    for (p, w) in specs {
        let wn = format!("{p}_w");
        inits.push(tensor_i8(&wn, &[2, 2], w));
        let dqw = format!("dq_{p}_w");
        add_qdq_pair(&mut nodes, &mut inits, &dqw, (&wn, &dqw), (0.5, 0), false);
        let mm = format!("{p}_mm");
        nodes.push(node("MatMul", &mm, &["xf", &dqw], &[&mm], vec![]));
        let qn = format!("{p}_q");
        add_qdq_pair(&mut nodes, &mut inits, &qn, (&mm, &qn), (0.25, 0), true);
        let dqn = format!("{p}_f");
        add_qdq_pair(&mut nodes, &mut inits, &dqn, (&qn, &dqn), (0.25, 0), false);
    }
    nodes.push(node(
        "Transpose",
        "tr_k",
        &["k_f"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node("MatMul", "qk_mm", &["q_f", "kt"], &["sc"], vec![]));
    inits.push(tensor_f32("inv_d", &[], &[0.5]));
    nodes.push(node("Mul", "sc_mul", &["sc", "inv_d"], &["scaled"], vec![]));
    nodes.push(node(
        "Softmax",
        "sm",
        &["scaled"],
        &["attn"],
        vec![attr_i("axis", -1)],
    ));
    nodes.push(node("MatMul", "av_mm", &["attn", "v_f"], &["y"], vec![]));
    let bytes = build_model(
        vec![value_info("x", FLOAT, &[1, 2, 2])],
        vec![value_info("y", FLOAT, &[1, 2, 2])],
        inits,
        nodes,
    );
    let prog = import(&bytes).expect("shared DQ self-attn");
    let AttnSpec::SelfAttn(blk) = &prog.spec else {
        panic!("expected SelfAttn");
    };
    let x = [6, -4, -3, 8];
    let want = eval_self_attn(blk, &x);
    let start = prog.layout.store(&x, &prog.rom);
    verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, false, true);
}

#[test]
fn attention_refuses_reversed_div_qdq_mismatches_dtype_bypass_and_direct_api_limits() {
    let mut rev_div = qkv_qdq_attn_model(2, 2, 2, 0, 0, 0, 2.0);
    let mut m = crate::import::decode(&rev_div);
    m.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                1,
                |n| n.is(4, "Div"),
                |n| {
                    let ins: Vec<_> = n.0.iter().filter(|f| f.0 == 1).cloned().collect();
                    n.0.retain(|f| f.0 != 1);
                    n.0.push(ins[1].clone());
                    n.0.push(ins[0].clone());
                },
            )
        },
    );
    rev_div = crate::import::encode(&m);
    assert!(matches!(import(&rev_div), Err(ImportError::Graph(_))));

    let mut bad_py = qkv_qlinear_attn_model(2, 2, 2);
    let mut m_py = crate::import::decode(&bad_py);
    m_py.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "py_z"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(vec![5u8])));
                },
            )
        },
    );
    bad_py = crate::import::encode(&m_py);
    assert!(matches!(import(&bad_py), Err(ImportError::Graph(_))));

    let mut bad_pa = qkv_qlinear_attn_model(2, 2, 2);
    let mut m_pa = crate::import::decode(&bad_pa);
    m_pa.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                1,
                |n| n.is(4, "QLinearMatMul") && n.is(3, "av_ql"),
                |n| {
                    let mut seen = 0;
                    for f in &mut n.0 {
                        if f.0 == 1 {
                            if seen == 1 {
                                f.1 = crate::import::Raw::B(b"pq_s".to_vec());
                            } else if seen == 2 {
                                f.1 = crate::import::Raw::B(b"pq_z".to_vec());
                            }
                            seen += 1;
                        }
                    }
                },
            )
        },
    );
    bad_pa = crate::import::encode(&m_pa);
    assert!(matches!(import(&bad_pa), Err(ImportError::Graph(_))));

    let mut bad_tail = self_attn_model(true);
    let mut m_tail = crate::import::decode(&bad_tail);
    m_tail.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                5,
                |t| t.is(8, "dq_y_s"),
                |t| {
                    t.0.retain(|f| f.0 != 9);
                    t.0.push((9, crate::import::Raw::B(0.25f32.to_le_bytes().to_vec())));
                },
            )
        },
    );
    bad_tail = crate::import::encode(&m_tail);
    assert!(matches!(import(&bad_tail), Err(ImportError::Graph(_))));

    let no_dq_sm = {
        let mut inits = Vec::new();
        let mut nodes = Vec::new();
        add_qparams(&mut inits, "pq", 0.5, 0);
        add_qparams(&mut inits, "pk", 0.5, 0);
        add_qparams(&mut inits, "ps", 0.5, 0);
        add_qparams(&mut inits, "pa", 0.5, 0);
        add_qparams(&mut inits, "pv", 0.5, 0);
        nodes.push(node(
            "Transpose",
            "tr_k",
            &["k"],
            &["kt"],
            vec![attr_ints("perm", &[0, 2, 1])],
        ));
        nodes.push(node(
            "QLinearMatMul",
            "qk_ql",
            &["q", "pq_s", "pq_z", "kt", "pk_s", "pk_z", "ps_s", "ps_z"],
            &["sq"],
            vec![],
        ));
        nodes.push(node(
            "Softmax",
            "sm",
            &["sq"],
            &["af"],
            vec![attr_i("axis", 2)],
        ));
        nodes.push(node(
            "QuantizeLinear",
            "qa",
            &["af", "pa_s", "pa_z"],
            &["aq"],
            vec![],
        ));
        nodes.push(node(
            "QLinearMatMul",
            "av_ql",
            &["aq", "pa_s", "pa_z", "v", "pv_s", "pv_z", "pv_s", "pv_z"],
            &["y"],
            vec![],
        ));
        build_model(
            vec![
                value_info("q", INT8, &[1, 2, 2]),
                value_info("k", INT8, &[1, 2, 2]),
                value_info("v", INT8, &[1, 2, 2]),
            ],
            vec![value_info("y", INT8, &[1, 2, 2])],
            inits,
            nodes,
        )
    };
    assert!(matches!(import(&no_dq_sm), Err(ImportError::Graph(_))));

    let rank_mismatch = build_model(
        vec![
            value_info("q", INT8, &[1, 1, 2]),
            value_info("k", INT8, &[1, 2]),
            value_info("v", INT8, &[1, 1, 2]),
        ],
        vec![value_info("y", INT8, &[1, 1, 2])],
        vec![],
        vec![],
    );
    assert!(matches!(
        import(&rank_mismatch),
        Err(ImportError::IoShape { .. })
    ));

    let too_long = AttnConfig {
        seq_len: 65,
        d_k: 2,
        d_v: 2,
        zq: 0,
        zk: 0,
        zv: 0,
        scale: ScaleSpec { mul: 1, shift: 1 },
        lut: softmax_lut(16),
    };
    assert!(matches!(
        lower(&AttnSpec::Qkv(too_long)),
        Err(ImportError::Graph(_))
    ));

    let bad_zp = AttnConfig {
        seq_len: 2,
        d_k: 2,
        d_v: 2,
        zq: i32::MIN,
        zk: 0,
        zv: 0,
        scale: ScaleSpec { mul: 1, shift: 1 },
        lut: softmax_lut(16),
    };
    assert!(matches!(
        lower(&AttnSpec::Qkv(bad_zp)),
        Err(ImportError::Graph(_))
    ));

    let int32_out = build_model(
        vec![
            value_info("q", INT8, &[1, 2, 2]),
            value_info("k", INT8, &[1, 2, 2]),
            value_info("v", INT8, &[1, 2, 2]),
        ],
        vec![value_info("y", INT32, &[1, 2, 2])],
        vec![],
        vec![],
    );
    assert!(matches!(
        import(&int32_out),
        Err(ImportError::IoShape { .. })
    ));

    let dq_into_qlinear = {
        let mut inits = Vec::new();
        let mut nodes = Vec::new();
        add_qparams(&mut inits, "pq", 0.5, 0);
        add_qparams(&mut inits, "pk", 0.5, 0);
        add_qparams(&mut inits, "ps", 0.5, 0);
        add_qparams(&mut inits, "pa", 0.5, 0);
        add_qparams(&mut inits, "pv", 0.5, 0);
        add_qdq_pair(&mut nodes, &mut inits, "dqq", ("q", "qf"), (0.5, 0), false);
        nodes.push(node(
            "Transpose",
            "tr_k",
            &["k"],
            &["kt"],
            vec![attr_ints("perm", &[0, 2, 1])],
        ));
        nodes.push(node(
            "QLinearMatMul",
            "qk_ql",
            &["qf", "pq_s", "pq_z", "kt", "pk_s", "pk_z", "ps_s", "ps_z"],
            &["sq"],
            vec![],
        ));
        nodes.push(node(
            "DequantizeLinear",
            "dqs",
            &["sq", "ps_s", "ps_z"],
            &["sf"],
            vec![],
        ));
        nodes.push(node(
            "Softmax",
            "sm",
            &["sf"],
            &["af"],
            vec![attr_i("axis", 2)],
        ));
        nodes.push(node(
            "QuantizeLinear",
            "qa",
            &["af", "pa_s", "pa_z"],
            &["aq"],
            vec![],
        ));
        nodes.push(node(
            "QLinearMatMul",
            "av_ql",
            &["aq", "pa_s", "pa_z", "v", "pv_s", "pv_z", "pv_s", "pv_z"],
            &["y"],
            vec![],
        ));
        build_model(
            vec![
                value_info("q", INT8, &[1, 2, 2]),
                value_info("k", INT8, &[1, 2, 2]),
                value_info("v", INT8, &[1, 2, 2]),
            ],
            vec![value_info("y", INT8, &[1, 2, 2])],
            inits,
            nodes,
        )
    };
    assert!(matches!(
        import(&dq_into_qlinear),
        Err(ImportError::Graph(_))
    ));

    let zero_din = LinearLayer {
        w: vec![],
        n: 2,
        k: 0,
        tokens: 2,
        bias: vec![0, 0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::StepTable {
            s_f32: 0.5,
            relu: false,
        },
    };
    let bad_self = SelfAttnBlock {
        wq: zero_din.clone(),
        wk: zero_din.clone(),
        wv: zero_din,
        wo: None,
        attn: AttnConfig {
            seq_len: 2,
            d_k: 2,
            d_v: 2,
            zq: 0,
            zk: 0,
            zv: 0,
            scale: ScaleSpec { mul: 1, shift: 1 },
            lut: softmax_lut(16),
        },
    };
    assert!(matches!(
        lower(&AttnSpec::SelfAttn(Box::new(bad_self))),
        Err(ImportError::Graph(_))
    ));
}
