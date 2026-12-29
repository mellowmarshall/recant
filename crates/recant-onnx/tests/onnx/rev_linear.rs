use crate::onnx_builder::{
    add_qdq_pair, add_qparams, attr_f, attr_i, build_model, node, tensor_f32, tensor_i8,
    tensor_i32, value_info, verify_rmir_and_pisa,
};
use recant_onnx::ImportError;
use recant_onnx::linear::{LinearLayer, LinearRequant, emit_layers, eval, import, import_residual};
use recant_onnx::tensor::{FLOAT, INT8};

fn qdq_gemm_model(trans_b: bool, bias_2d: bool, with_bias: bool, beta: f32) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, -2), true);
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqx",
        ("xq", "xf"),
        (0.5, -2),
        false,
    );
    let (w_dims, w_vals): (&[i64], &[i8]) = match trans_b {
        true => (&[3, 4], &[2, -1, 3, 0, -2, 4, 1, -3, 1, 2, -2, 3]),
        false => (&[4, 3], &[2, -2, 1, -1, 4, 2, 3, 1, -2, 0, -3, 3]),
    };
    inits.push(tensor_i8("wq", w_dims, w_vals));
    add_qdq_pair(&mut nodes, &mut inits, "dqw", ("wq", "wf"), (0.5, 1), false);
    let mut gemm_ins = vec!["xf", "wf"];
    if with_bias {
        let b_dims: &[i64] = if bias_2d { &[1, 3] } else { &[3] };
        inits.push(tensor_i32("bq", b_dims, &[4, -6, 3]));
        inits.push(tensor_f32("dqb_s", &[], &[0.25]));
        inits.push(tensor_i32("dqb_z", &[], &[0]));
        nodes.push(node(
            "DequantizeLinear",
            "dqb",
            &["bq", "dqb_s", "dqb_z"],
            &["bf"],
            vec![],
        ));
        gemm_ins.push("bf");
    }
    let mut attrs = vec![
        attr_f("alpha", 1.0),
        attr_f("beta", beta),
        attr_i("transA", 0),
    ];
    if trans_b {
        attrs.push(attr_i("transB", 1));
    }
    nodes.push(node("Gemm", "gemm0", &gemm_ins, &["gf"], attrs));
    add_qdq_pair(&mut nodes, &mut inits, "qy", ("gf", "yq"), (0.5, 5), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (0.5, 5), false);
    build_model(
        vec![value_info("x", FLOAT, &[1, 4])],
        vec![value_info("y", FLOAT, &[1, 3])],
        inits,
        nodes,
    )
}

fn seq_qlinear_matmul_model() -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qparams(&mut inits, "qa", 0.5, -1);
    add_qparams(&mut inits, "qw1", 0.5, 0);
    add_qparams(&mut inits, "qh", 0.5, 2);
    add_qparams(&mut inits, "qw2", 0.5, -1);
    add_qparams(&mut inits, "qy", 0.5, 0);
    inits.push(tensor_i8("w1", &[3, 2], &[2, -1, 1, 3, -2, 2]));
    inits.push(tensor_i8("w2", &[2, 2], &[3, -2, 1, 2]));
    nodes.push(node(
        "QLinearMatMul",
        "qlmm0",
        &["x", "qa_s", "qa_z", "w1", "qw1_s", "qw1_z", "qh_s", "qh_z"],
        &["h"],
        vec![],
    ));
    nodes.push(node(
        "QLinearMatMul",
        "qlmm1",
        &["h", "qh_s", "qh_z", "w2", "qw2_s", "qw2_z", "qy_s", "qy_z"],
        &["y"],
        vec![],
    ));
    build_model(
        vec![value_info("x", INT8, &[1, 2, 3])],
        vec![value_info("y", INT8, &[1, 2, 2])],
        inits,
        nodes,
    )
}

fn qdq_matmul_add_relu_model() -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (0.5, 0), false);
    inits.push(tensor_i8("wq", &[3, 2], &[3, -2, -1, 4, 2, -1]));
    add_qdq_pair(&mut nodes, &mut inits, "dqw", ("wq", "wf"), (0.5, 0), false);
    nodes.push(node("MatMul", "mm0", &["xf", "wf"], &["mf"], vec![]));
    inits.push(tensor_i32("bq", &[1, 2], &[5, -4]));
    inits.push(tensor_f32("dqb_s", &[], &[0.25]));
    inits.push(tensor_i32("dqb_z", &[], &[0]));
    nodes.push(node(
        "DequantizeLinear",
        "dqb",
        &["bq", "dqb_s", "dqb_z"],
        &["bf"],
        vec![],
    ));
    nodes.push(node("Add", "add0", &["mf", "bf"], &["af"], vec![]));
    nodes.push(node("Relu", "relu0", &["af"], &["rf"], vec![]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qy",
        ("rf", "yq"),
        (0.5, -128),
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqy",
        ("yq", "y"),
        (0.5, -128),
        false,
    );
    build_model(
        vec![value_info("x", FLOAT, &[1, 2, 3])],
        vec![value_info("y", FLOAT, &[1, 2, 2])],
        inits,
        nodes,
    )
}

#[test]
fn qdq_gemm_variants_and_broadcast_bias_verify_on_rmir_and_pisa() {
    let sample = [7, -5, 11, -3];
    for (tb, b2d, wb, beta) in [
        (true, false, true, 1.0),
        (false, true, true, 1.0),
        (true, false, false, 0.0),
    ] {
        let bytes = qdq_gemm_model(tb, b2d, wb, beta);
        let legacy = recant_onnx::import(&bytes).expect("legacy import accepts Gemm variant");
        assert_eq!(legacy.net.stages.len(), 1);
        let prog = import(&bytes).expect("linear import");
        let want = eval(&prog.layers, &sample);
        let start = prog.layout.store(&sample, &prog.rom);
        verify_rmir_and_pisa(&prog.source, &prog.layout, &start, &want, false, true);

        let res = import_residual(&bytes).expect("residual linear import");
        assert!(res.residual);
        let y_init = [15, -22, 9];
        let want_res: Vec<i32> = y_init.iter().zip(&want).map(|(a, b)| a + b).collect();
        let start_res = res.store_with_output(&sample, &y_init);
        verify_rmir_and_pisa(&res.source, &res.layout, &start_res, &want_res, false, true);
    }
}

#[test]
fn sequence_qlinear_matmul_and_qdq_matmul_add_relu_reverse_cleanly() {
    let seq_x = [4, -3, 2, -6, 5, 1];
    let ql = import(&seq_qlinear_matmul_model()).expect("seq QLinearMatMul");
    assert_eq!(ql.layers.len(), 2);
    assert_eq!(ql.layers[0].tokens, 2);
    let want_ql = eval(&ql.layers, &seq_x);
    let start_ql = ql.layout.store(&seq_x, &ql.rom);
    verify_rmir_and_pisa(&ql.source, &ql.layout, &start_ql, &want_ql, false, true);

    let mm = import(&qdq_matmul_add_relu_model()).expect("seq MatMul+Add+Relu");
    assert_eq!(mm.layers[0].tokens, 2);
    let want_mm = eval(&mm.layers, &seq_x);
    assert!(want_mm.iter().all(|&v| v >= -128));
    let start_mm = mm.layout.store(&seq_x, &mm.rom);
    verify_rmir_and_pisa(&mm.source, &mm.layout, &start_mm, &want_mm, false, true);
}

#[test]
fn exact_and_shift_requant_linear_modes_preserve_zero_burn_and_parity() {
    let exact_layer = LinearLayer {
        w: vec![3, -2, 1, -4, 2, 5],
        n: 2,
        k: 3,
        tokens: 1,
        bias: vec![7, -9],
        za: -1,
        zw: 2,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let prog_exact = emit_layers(&[exact_layer], true).expect("exact linear");
    let x = [6, -4, 3];
    let y0 = [100, -50];
    let delta = eval(&prog_exact.layers, &x);
    let want: Vec<i32> = y0.iter().zip(&delta).map(|(a, b)| a + b).collect();
    let start = prog_exact.store_with_output(&x, &y0);
    verify_rmir_and_pisa(
        &prog_exact.source,
        &prog_exact.layout,
        &start,
        &want,
        false,
        true,
    );

    let shift_layer = LinearLayer {
        w: vec![5, -3, 4, 2, -6, 3],
        n: 2,
        k: 3,
        tokens: 1,
        bias: vec![3, -5],
        za: 1,
        zw: -1,
        zy: -4,
        requant: LinearRequant::Shift {
            shift: 2,
            relu: false,
        },
    };
    let prog_shift = emit_layers(&[shift_layer], false).expect("shift linear");
    let want_s = eval(&prog_shift.layers, &x);
    let start_s = prog_shift.layout.store(&x, &prog_shift.rom);
    verify_rmir_and_pisa(
        &prog_shift.source,
        &prog_shift.layout,
        &start_s,
        &want_s,
        false,
        true,
    );

    let bad_shift = LinearLayer {
        w: vec![1, 1],
        n: 1,
        k: 2,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Shift {
            shift: 31,
            relu: false,
        },
    };
    assert!(matches!(
        emit_layers(&[bad_shift], false),
        Err(ImportError::Range { .. })
    ));
}

#[test]
fn linear_refuses_rank3_gemm_rank_mismatch_conv_2d_bias_and_direct_api_limits() {
    let mut gemm_rank3 = qdq_gemm_model(true, false, true, 1.0);
    let mut mg = crate::import::decode(&gemm_rank3);
    mg.edit(
        7,
        |_| true,
        |g| {
            g.edit(
                11,
                |_| true,
                |vi| {
                    vi.edit(
                        2,
                        |_| true,
                        |tp| {
                            tp.edit(
                                1,
                                |_| true,
                                |tt| {
                                    tt.edit(
                                        2,
                                        |_| true,
                                        |sh| {
                                            sh.0.insert(1, sh.0[0].clone());
                                        },
                                    )
                                },
                            )
                        },
                    )
                },
            );
            g.edit(
                12,
                |_| true,
                |vi| {
                    vi.edit(
                        2,
                        |_| true,
                        |tp| {
                            tp.edit(
                                1,
                                |_| true,
                                |tt| {
                                    tt.edit(
                                        2,
                                        |_| true,
                                        |sh| {
                                            sh.0.insert(1, sh.0[0].clone());
                                        },
                                    )
                                },
                            )
                        },
                    )
                },
            );
        },
    );
    gemm_rank3 = crate::import::encode(&mg);
    assert!(matches!(import(&gemm_rank3), Err(ImportError::Graph(_))));

    let mixed_rank = build_model(
        vec![value_info("x", INT8, &[1, 1, 3])],
        vec![value_info("y", INT8, &[1, 2])],
        vec![],
        vec![],
    );
    assert!(matches!(
        import(&mixed_rank),
        Err(ImportError::IoShape { .. })
    ));

    let conv_2d_bias = {
        let mut inits = Vec::new();
        let mut nodes = Vec::new();
        add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
        add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (0.5, 0), false);
        inits.push(tensor_i8("wc", &[1, 1, 1, 1], &[1]));
        add_qdq_pair(&mut nodes, &mut inits, "dqw", ("wc", "wf"), (0.5, 0), false);
        inits.push(tensor_i32("bc", &[1, 1], &[0]));
        inits.push(tensor_f32("dqb_s", &[], &[0.25]));
        inits.push(tensor_i32("dqb_z", &[], &[0]));
        nodes.push(node(
            "DequantizeLinear",
            "dqb",
            &["bc", "dqb_s", "dqb_z"],
            &["bf"],
            vec![],
        ));
        nodes.push(node("Conv", "conv0", &["xf", "wf", "bf"], &["cf"], vec![]));
        add_qdq_pair(&mut nodes, &mut inits, "qy", ("cf", "yq"), (0.5, 0), true);
        add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (0.5, 0), false);
        build_model(
            vec![value_info("x", FLOAT, &[1, 1, 2, 2])],
            vec![value_info("y", FLOAT, &[1, 1, 2, 2])],
            inits,
            nodes,
        )
    };
    assert!(matches!(
        recant_onnx::import(&conv_2d_bias),
        Err(ImportError::Shape { .. })
    ));

    let bad_scale = LinearLayer {
        w: vec![1, 2],
        n: 1,
        k: 2,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::StepTable {
            s_f32: -1.0,
            relu: false,
        },
    };
    assert!(matches!(
        emit_layers(&[bad_scale], false),
        Err(ImportError::Graph(_))
    ));

    let nan_scale = LinearLayer {
        w: vec![1, 2],
        n: 1,
        k: 2,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::StepTable {
            s_f32: f32::NAN,
            relu: false,
        },
    };
    assert!(matches!(
        emit_layers(&[nan_scale], false),
        Err(ImportError::Graph(_))
    ));

    let bad_weight = LinearLayer {
        w: vec![200, 0],
        n: 1,
        k: 2,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(matches!(
        emit_layers(&[bad_weight], false),
        Err(ImportError::Graph(_))
    ));

    let oversized = LinearLayer {
        w: vec![1; 64 * 64],
        n: 64,
        k: 64,
        tokens: 32,
        bias: vec![0; 64],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(matches!(
        emit_layers(&[oversized], false),
        Err(ImportError::Graph(_))
    ));
}

#[test]
fn folded_units_skip_weight_reads_even_with_nonzero_zero_points() {
    use recant_mir::ir::{BinOp, Expr, Instr, MemOp, ShiftOp, UpdateOp};
    let layer = LinearLayer {
        w: vec![3, 4, 5, 6, 7, 8, 9],
        n: 1,
        k: 7,
        tokens: 1,
        bias: vec![-9],
        za: -7,
        zw: 6,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let p = emit_layers(&[layer], false).unwrap();
    let m = crate::onnx_builder::check_zero_burn_module(&p.source, &p.layout);
    let mac = m.procs.iter().find(|p| p.name == "mac0_0_0").unwrap();
    let body = &mac.blocks[0].body;
    let reads = body
        .iter()
        .filter_map(|i| match i {
            Instr::Mem {
                op: MemOp::Xor,
                addr: Expr::Lit(a),
                ..
            } => Some(*a),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(reads, [7, 0, 0, 6, 6]);
    let operations = body
        .iter()
        .filter_map(|i| match i {
            Instr::Update { op, e, .. } => {
                let shift = match e {
                    Expr::Shift(ShiftOp::Left, inner, k) if matches!(&**inner, Expr::Val(_)) => {
                        Some(*k)
                    }
                    _ => None,
                };
                Some((*op, e.any_bin(|op| op == BinOp::Mul), shift))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        operations,
        [
            (UpdateOp::Add, true, None),
            (UpdateOp::Sub, false, Some(1)),
            (UpdateOp::Sub, false, None),
            (UpdateOp::Add, false, None),
            (UpdateOp::Add, false, Some(1)),
            (UpdateOp::Add, true, None),
        ]
    );
    let x = [-128, -4, -1, 0, 1, 4, 127];
    let y = eval(&p.layers, &x);
    verify_rmir_and_pisa(
        &p.source,
        &p.layout,
        &p.layout.store(&x, &p.rom),
        &y,
        false,
        true,
    );
}

#[test]
fn signed_power_of_two_edge_matrix_matches_eval_and_reverses_cleanly() {
    use recant_mir::ir::{BinOp, Expr, Instr, MemOp, ShiftOp, UpdateOp};
    let weights = vec![-128, -64, -4, -3, -2, -1, 0, 1, 2, 3, 4, 64, 127];
    let layer = LinearLayer {
        w: weights.clone(),
        n: weights.len(),
        k: 1,
        tokens: 1,
        bias: vec![0; weights.len()],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let p = emit_layers(std::slice::from_ref(&layer), false).unwrap();
    let m = crate::onnx_builder::check_zero_burn_module(&p.source, &p.layout);
    for (idx, &w) in weights.iter().enumerate() {
        let mac = m
            .procs
            .iter()
            .find(|pr| pr.name == format!("mac0_0_{idx}"))
            .unwrap();
        let body = &mac.blocks[0].body;
        let mxors = body
            .iter()
            .filter(|i| matches!(i, Instr::Mem { op: MemOp::Xor, .. }))
            .count();
        let muls = body
            .iter()
            .filter(|i| matches!(i, Instr::Update { e, .. } if e.any_bin(|op| op == BinOp::Mul)))
            .count();
        let abs = w.unsigned_abs();
        if w == 0 {
            assert_eq!((mxors, muls, body.len()), (1, 0, 1));
        } else if abs == 1 {
            let want_op = if w < 0 { UpdateOp::Sub } else { UpdateOp::Add };
            assert_eq!((mxors, muls, body.len()), (1, 0, 2));
            assert!(matches!(
                &body[1],
                Instr::Update {
                    op,
                    e: Expr::Val(_),
                    ..
                } if *op == want_op
            ));
        } else if abs.is_power_of_two() {
            let want_op = if w < 0 { UpdateOp::Sub } else { UpdateOp::Add };
            let want_sh = abs.trailing_zeros();
            assert_eq!((mxors, muls, body.len()), (1, 0, 2));
            assert!(matches!(
                &body[1],
                Instr::Update {
                    op,
                    e: Expr::Shift(ShiftOp::Left, inner, sh),
                    ..
                } if *op == want_op && matches!(&**inner, Expr::Val(_)) && *sh == want_sh
            ));
        } else {
            assert_eq!((mxors, muls), (3, 1));
        }
    }
    for x in [i32::MIN, -128, -1, 0, 1, 127, i32::MAX] {
        let y = recant_onnx::linear::eval_layer(&layer, &[x]);
        verify_rmir_and_pisa(
            &p.source,
            &p.layout,
            &p.layout.store(&[x], &p.rom),
            &y,
            false,
            true,
        );
    }
}
