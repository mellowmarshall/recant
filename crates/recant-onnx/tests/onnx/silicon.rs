use std::collections::BTreeSet;

use crate::onnx_builder::{
    add_qdq_pair, add_qparams, attr_f, attr_i, attr_ints, build_model_opset, node, tensor_f32,
    tensor_i8, tensor_i32, tensor_i64, value_info,
};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_mir::interp;
use recant_mir::ir::{BinOp, Dir, Instr};
use recant_onnx::ImportError;
use recant_onnx::linear::{self, LinearLayer, LinearRequant};
use recant_onnx::proto;
use recant_onnx::revnet;
use recant_onnx::silicon::{
    self, MAX_SILICON_LAYERS, MAX_SILICON_TAPS, MAX_SILICON_VARS, SiliconLowering, SiliconOptions,
    SiliconOverflow, SiliconProgram, SiliconTarget, TransformerPart, WeightRegime,
};
use recant_onnx::tensor::{FLOAT, INT8};

fn to_signed(v: u32, width: usize) -> i32 {
    if width >= 32 {
        return v as i32;
    }
    let shift = 32 - width;
    ((v << shift) as i32) >> shift
}

fn qlinear_matmul_onnx(
    k: usize,
    n: usize,
    weights_col_major: &[i8],
    sa: f32,
    sw: f32,
    sy: f32,
) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qparams(&mut inits, "qa", sa, 0);
    add_qparams(&mut inits, "qw", sw, 0);
    add_qparams(&mut inits, "qy", sy, 0);
    inits.push(tensor_i8("w", &[k as i64, n as i64], weights_col_major));
    nodes.push(node(
        "QLinearMatMul",
        "qlmm",
        &["x", "qa_s", "qa_z", "w", "qw_s", "qw_z", "qy_s", "qy_z"],
        &["y"],
        vec![],
    ));
    build_model_opset(
        vec![value_info("x", INT8, &[1, k as i64])],
        vec![value_info("y", INT8, &[1, n as i64])],
        inits,
        nodes,
        14,
    )
}

#[allow(clippy::too_many_arguments)]
fn qdq_gemm_onnx(
    k: usize,
    n: usize,
    weights_row_major: &[i8],
    bias: Option<&[i32]>,
    za: i8,
    zw: i8,
    zy: i8,
    relu: bool,
) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, za), true);
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqx",
        ("xq", "xf"),
        (0.5, za),
        false,
    );
    inits.push(tensor_i8("wq", &[n as i64, k as i64], weights_row_major));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqw",
        ("wq", "wf"),
        (1.0, zw),
        false,
    );
    let mut ins = vec!["xf", "wf"];
    if let Some(b) = bias {
        inits.push(tensor_i32("bq", &[n as i64], b));
        inits.push(tensor_f32("dqb_s", &[], &[0.5]));
        inits.push(tensor_i32("dqb_z", &[], &[0]));
        nodes.push(node(
            "DequantizeLinear",
            "dqb",
            &["bq", "dqb_s", "dqb_z"],
            &["bf"],
            vec![],
        ));
        ins.push("bf");
    }
    nodes.push(node(
        "Gemm",
        "gemm0",
        &ins,
        &["gf"],
        vec![
            attr_f("alpha", 1.0),
            attr_f("beta", 1.0),
            attr_i("transB", 1),
        ],
    ));
    let q_in = if relu {
        nodes.push(node("Relu", "relu0", &["gf"], &["rf"], vec![]));
        "rf"
    } else {
        "gf"
    };
    add_qdq_pair(&mut nodes, &mut inits, "qy", (q_in, "yq"), (0.5, zy), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (0.5, zy), false);
    build_model_opset(
        vec![value_info("x", FLOAT, &[1, k as i64])],
        vec![value_info("y", FLOAT, &[1, n as i64])],
        inits,
        nodes,
        14,
    )
}

fn revnet_onnx_with_opset(
    d: usize,
    wf: &[i8],
    wg: &[i8],
    two_layer_g: bool,
    opset: u64,
) -> Vec<u8> {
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

    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_b0",
        ("b0", "b0f"),
        (0.5, 0),
        false,
    );
    inits.push(tensor_i8("wf", &[d as i64, d as i64], wf));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_wf",
        ("wf", "wff"),
        (1.0, 0),
        false,
    );
    nodes.push(node(
        "Gemm",
        "gemm_f",
        &["b0f", "wff"],
        &["ff"],
        vec![
            attr_f("alpha", 1.0),
            attr_f("beta", 1.0),
            attr_i("transB", 1),
        ],
    ));
    add_qdq_pair(&mut nodes, &mut inits, "q_f", ("ff", "fq"), (0.5, 0), true);
    nodes.push(node("Add", "add_f", &["a0", "fq"], &["a1"], vec![]));

    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_a1",
        ("a1", "a1f"),
        (0.5, 0),
        false,
    );
    let g_out = if two_layer_g {
        inits.push(tensor_i8("wg1", &[d as i64, d as i64], wg));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_wg1",
            ("wg1", "wg1f"),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "Gemm",
            "gemm_g1",
            &["a1f", "wg1f"],
            &["g1f"],
            vec![
                attr_f("alpha", 1.0),
                attr_f("beta", 1.0),
                attr_i("transB", 1),
            ],
        ));
        nodes.push(node("Relu", "relu_g1", &["g1f"], &["r1f"], vec![]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "q_g1",
            ("r1f", "h1q"),
            (0.5, -128),
            true,
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_g1",
            ("h1q", "h1f"),
            (0.5, -128),
            false,
        );
        inits.push(tensor_i8("wg2", &[d as i64, d as i64], wf));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_wg2",
            ("wg2", "wg2f"),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "Gemm",
            "gemm_g2",
            &["h1f", "wg2f"],
            &["g2f"],
            vec![
                attr_f("alpha", 1.0),
                attr_f("beta", 1.0),
                attr_i("transB", 1),
            ],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "q_g2",
            ("g2f", "gq"),
            (0.5, 0),
            true,
        );
        "gq"
    } else {
        inits.push(tensor_i8("wg", &[d as i64, d as i64], wg));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_wg",
            ("wg", "wgf"),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "Gemm",
            "gemm_g",
            &["a1f", "wgf"],
            &["gf"],
            vec![
                attr_f("alpha", 1.0),
                attr_f("beta", 1.0),
                attr_i("transB", 1),
            ],
        ));
        add_qdq_pair(&mut nodes, &mut inits, "q_g", ("gf", "gq"), (0.5, 0), true);
        "gq"
    };
    nodes.push(node("Add", "add_g", &["b0", g_out], &["b1"], vec![]));
    nodes.push(node(
        "Concat",
        "concat0",
        &["a1", "b1"],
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
    build_model_opset(
        vec![value_info("x", FLOAT, &[1, total])],
        vec![value_info("y", FLOAT, &[1, total])],
        inits,
        nodes,
        opset,
    )
}

fn revnet_onnx(d: usize, wf: &[i8], wg: &[i8], two_layer_g: bool) -> Vec<u8> {
    revnet_onnx_with_opset(d, wf, wg, two_layer_g, 14)
}

fn rev_transformer_unit_scale_onnx(
    wq: &[i8],
    wk: &[i8],
    wv: &[i8],
    wwo: &[i8],
    wup: &[i8],
    wdn: &[i8],
) -> Vec<u8> {
    let mut init = vec![
        tensor_f32("div", &[], &[2.0]),
        tensor_f32("gamma", &[2], &[1.0, 1.0]),
        tensor_i64("shape", &[4], &[1, 1, 1, 2]),
        tensor_i64("merged", &[3], &[1, 1, 2]),
    ];
    add_qparams(&mut init, "a", 0.5, 0);
    add_qparams(&mut init, "w", 1.0, 0);
    add_qparams(&mut init, "r", 0.5, -128);
    let mut nodes = vec![node(
        "Split",
        "split",
        &["x"],
        &["a0", "b0"],
        vec![attr_i("axis", -1), attr_i("num_outputs", 2)],
    )];
    let mut op = |op: &str, ins: &[&str], dst: &str, attrs| {
        nodes.push(node(op, dst, ins, &[dst], attrs));
        dst.to_string()
    };

    let b0f = op("DequantizeLinear", &["b0", "a_s", "a_z"], "n1f", vec![]);
    let n1n = op(
        "RMSNormalization",
        &[&b0f, "gamma"],
        "n1n",
        vec![attr_f("epsilon", 0.0)],
    );
    let n1 = op("QuantizeLinear", &[&n1n, "a_s", "a_z"], "n1", vec![]);

    let mut qkv = Vec::new();
    for (tag, dst, w) in [("q", "q", wq), ("k", "k", wk), ("v", "v", wv)] {
        let wt = format!("{tag}_wt");
        init.push(tensor_i8(&wt, &[2, 2], w));
        qkv.push(op(
            "QLinearMatMul",
            &[&n1, "a_s", "a_z", &wt, "w_s", "w_z", "a_s", "a_z"],
            dst,
            vec![],
        ));
    }
    let mut heads = Vec::new();
    for (idx, p) in qkv.iter().enumerate() {
        let r = op("Reshape", &[p, "shape"], &format!("r{idx}"), vec![]);
        heads.push(op(
            "Transpose",
            &[&r],
            &format!("h{idx}"),
            vec![attr_ints("perm", &[0, 2, 1, 3])],
        ));
    }
    let kt = op(
        "Transpose",
        &[&heads[1]],
        "kt",
        vec![attr_ints("perm", &[0, 1, 3, 2])],
    );
    let mut dq = Vec::new();
    for (idx, s) in [&heads[0], &kt, &heads[2]].into_iter().enumerate() {
        dq.push(op(
            "DequantizeLinear",
            &[s, "a_s", "a_z"],
            &format!("dqa{idx}"),
            vec![],
        ));
    }
    let scores = op("MatMul", &[&dq[0], &dq[1]], "scores", vec![]);
    let scaled = op("Div", &[&scores, "div"], "scaled", vec![]);
    let probs = op("Softmax", &[&scaled], "probs", vec![attr_i("axis", -1)]);
    let ctx_f = op("MatMul", &[&probs, &dq[2]], "ctxf", vec![]);
    let ctx_q = op("QuantizeLinear", &[&ctx_f, "a_s", "a_z"], "ctxq", vec![]);
    let tr = op(
        "Transpose",
        &[&ctx_q],
        "tr",
        vec![attr_ints("perm", &[0, 2, 1, 3])],
    );
    let merged = op("Reshape", &[&tr, "merged"], "mrg", vec![]);
    init.push(tensor_i8("wo_wt", &[2, 2], wwo));
    let wo = op(
        "QLinearMatMul",
        &[&merged, "a_s", "a_z", "wo_wt", "w_s", "w_z", "a_s", "a_z"],
        "wo",
        vec![],
    );
    let a1 = op("Add", &["a0", &wo], "a1", vec![]);

    let a1f = op("DequantizeLinear", &[&a1, "a_s", "a_z"], "n2f", vec![]);
    let n2n = op(
        "RMSNormalization",
        &[&a1f, "gamma"],
        "n2n",
        vec![attr_f("epsilon", 0.0)],
    );
    let n2 = op("QuantizeLinear", &[&n2n, "a_s", "a_z"], "n2", vec![]);
    let up_x = op("DequantizeLinear", &[&n2, "a_s", "a_z"], "up_x", vec![]);
    init.push(tensor_i8("up_wt", &[2, 2], wup));
    let up_w = op("DequantizeLinear", &["up_wt", "w_s", "w_z"], "up_w", vec![]);
    let up_mm = op("MatMul", &[&up_x, &up_w], "up_mm", vec![]);
    let up_relu = op("Relu", &[&up_mm], "up_relu", vec![]);
    let up_q = op("QuantizeLinear", &[&up_relu, "r_s", "r_z"], "up_q", vec![]);
    init.push(tensor_i8("dn_wt", &[2, 2], wdn));
    let dn = op(
        "QLinearMatMul",
        &[&up_q, "r_s", "r_z", "dn_wt", "w_s", "w_z", "a_s", "a_z"],
        "dn",
        vec![],
    );
    let b1 = op("Add", &["b0", &dn], "b1", vec![]);
    let _ = op("Concat", &[&a1, &b1], "y", vec![attr_i("axis", -1)]);
    build_model_opset(
        vec![value_info("x", INT8, &[1, 1, 2 * 2])],
        vec![value_info("y", INT8, &[1, 1, 2 * 2])],
        init,
        nodes,
        23,
    )
}

fn verify_rmir_roundtrip(prog: &SiliconProgram, stores: &[Vec<u32>]) {
    let ast = recant_syntax::parse_checked(&prog.source).expect("parse silicon .rc");
    let m = recant_mir::lower::lower(&ast).expect("lower silicon .rc");
    let c = recant_mir::wf::check(&m).expect("wf silicon .rc");
    assert_eq!(audit(&m).classification, ChargeClassification::ZeroBurn);
    let erased = recant_mir::cost::class("erased_bits").unwrap();
    assert_eq!(recant_mir::cost::infer(&m).main.unwrap().0[erased], 0);
    let mut muls = 0usize;
    for instr in m
        .procs
        .iter()
        .chain(std::iter::once(&m.main))
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
    {
        assert!(!matches!(instr, Instr::Mem { .. } | Instr::Flag { .. }));
        if let Instr::Update { e, .. } = instr
            && e.any_bin(|op| op == BinOp::Mul)
        {
            muls += 1;
        }
    }
    assert_eq!(muls, prog.stats.mul_taps);

    let mask = prog.mask();
    for start in stores {
        let want = prog.eval_forward(start).expect("eval_forward");
        assert_eq!(
            prog.eval_backward(&want).expect("eval_backward"),
            start.iter().map(|w| w & mask).collect::<Vec<_>>()
        );
        let end =
            interp::run(&c, Dir::Forward, DEFAULT_FUEL, DEFAULT_BUDGET, start).expect("rmir fwd");
        let got_masked: Vec<u32> = end.iter().map(|w| w & mask).collect();
        assert_eq!(got_masked, want, "rmir forward mismatch on {start:?}");
        let back =
            interp::run(&c, Dir::Backward, DEFAULT_FUEL, DEFAULT_BUDGET, &end).expect("rmir bwd");
        assert_eq!(back, *start, "rmir backward mismatch");
    }
}

#[test]
fn silicon_linear_w158_shift_add_csd_and_mul_specialize_and_match_onnx_reference() {
    let w158 = [1i8, -1, 0, 1, -1, 1];
    let w2 = [2i8, -1, 0, -2, 1, 2];
    let w4 = [3i8, -5, 6, -7, 3, -5];
    for (weights, lowering, want_regime, want_muls, want_csd) in [
        (
            &w158[..],
            SiliconLowering::Csd,
            WeightRegime::TernaryW158,
            0usize,
            0usize,
        ),
        (
            &w2[..],
            SiliconLowering::Csd,
            WeightRegime::ShiftAddPow2,
            0usize,
            0usize,
        ),
        (
            &w4[..],
            SiliconLowering::Csd,
            WeightRegime::GeneralCsd,
            0usize,
            6usize,
        ),
        (
            &w4[..],
            SiliconLowering::GeneralMul,
            WeightRegime::GeneralMul,
            6usize,
            0usize,
        ),
    ] {
        let bytes = qlinear_matmul_onnx(3, 2, weights, 0.5, 1.0, 0.5);
        let layers = linear::parse(&proto::model(&bytes).unwrap()).unwrap();
        let opts4 = SiliconOptions::new(4)
            .with_lowering(lowering)
            .with_overflow(SiliconOverflow::ModularWrap);
        let p4 = silicon::import(&bytes, opts4).unwrap();
        assert_eq!(p4.stats.classify_regime(), want_regime);
        assert_eq!(p4.stats.mul_taps, want_muls);
        assert_eq!(p4.stats.csd_taps, want_csd);
        assert!(p4.zero_vars.is_empty());

        let mut stores4 = Vec::new();
        for x0 in 0..16u32 {
            for x1 in [0u32, 1, 7, 8, 15] {
                let x2 = (x0 ^ x1) & 0xf;
                stores4.push(vec![x0, x1, x2, (x0 + 3) & 0xf, (x1 + 5) & 0xf]);
            }
        }
        verify_rmir_roundtrip(&p4, &stores4);

        let opts8 = SiliconOptions::new(8)
            .with_lowering(lowering)
            .with_overflow(SiliconOverflow::ModularWrap);
        let p8 = silicon::import(&bytes, opts8).unwrap();
        assert_eq!(p8.stats.classify_regime(), want_regime);
        assert_eq!(p8.stats.mul_taps, want_muls);
        assert_eq!(p8.stats.csd_taps, want_csd);
        let int8_inputs = [
            [0i32, 0, 0],
            [1, -1, 2],
            [-3, 4, -2],
            [5, -4, 3],
            [-6, -5, 4],
            [7, 6, -5],
        ];
        let mut stores8 = Vec::new();
        for x in int8_inputs {
            let want_onnx = linear::eval(&layers, &x);
            let st: Vec<u32> = x
                .iter()
                .map(|&v| (v as u8) as u32)
                .chain([0u32, 0u32])
                .collect();
            let got = p8.eval_forward(&st).unwrap();
            let got_i8: Vec<i32> = got[p8.output_vars.clone()]
                .iter()
                .map(|&v| i32::from(v as u8 as i8))
                .collect();
            assert_eq!(got_i8, want_onnx, "w=8 ONNX reference mismatch for {x:?}");
            stores8.push(st);
        }
        verify_rmir_roundtrip(&p8, &stores8);
    }
}

#[test]
fn silicon_modular_zero_weight_is_classified_zero_and_omitted() {
    let bytes = qlinear_matmul_onnx(1, 1, &[12], 0.5, 1.0, 0.5);
    let opts = SiliconOptions::new(2).with_overflow(SiliconOverflow::ModularWrap);
    let prog = silicon::import(&bytes, opts).unwrap();
    assert_eq!(prog.stats.classify_regime(), WeightRegime::Zero);
    assert_eq!(prog.stats.zero_taps, 1);
    assert_eq!(prog.stats.unit_taps, 0);
    assert_eq!(prog.stats.shift_taps, 0);
    assert_eq!(prog.stats.csd_taps, 0);
    assert_eq!(prog.stats.mul_taps, 0);
    let mut stores = Vec::new();
    for x in 0..4u32 {
        for y in 0..4u32 {
            stores.push(vec![x, y]);
        }
    }
    verify_rmir_roundtrip(&prog, &stores);
}

#[test]
fn silicon_exact_overflow_contract_checks_acc_range_and_allows_modular_wrap_opt_in() {
    let bytes = qdq_gemm_onnx(1, 1, &[2], Some(&[0]), 0, 0, -128, true);
    let layers = linear::parse(&proto::model(&bytes).unwrap()).unwrap();

    let err = silicon::import(&bytes, SiliconOptions::new(8)).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("width >= 9"), "{msg}");

    let exact9 = silicon::import(&bytes, SiliconOptions::new(9)).unwrap();
    assert_eq!(exact9.overflow, SiliconOverflow::Exact);
    assert_eq!(exact9.stats.classify_regime(), WeightRegime::ShiftAddPow2);
    assert_eq!(exact9.stats.mul_taps, 0);

    let st_100 = vec![100u32, 0u32, 0u32];
    let got_100 = exact9.eval_forward(&st_100).unwrap();
    assert_eq!(to_signed(got_100[1], 9), 72);
    assert_eq!(linear::eval(&layers, &[100]), vec![72]);
    verify_rmir_roundtrip(&exact9, &[st_100]);

    for x in -128i32..=127 {
        let want = linear::eval(&layers, &[x])[0];
        let st = vec![(x as u32) & exact9.mask(), 0, 0];
        let got = exact9.eval_forward(&st).unwrap();
        assert_eq!(to_signed(got[1], 9), want, "width=9 exact x={x}");
    }

    let wrap8 = silicon::import(
        &bytes,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap();
    assert_eq!(wrap8.overflow, SiliconOverflow::ModularWrap);
    let got_wrap = wrap8.eval_forward(&[100, 0, 0]).unwrap();
    assert_eq!(i32::from(got_wrap[1] as u8 as i8), -128);
    verify_rmir_roundtrip(&wrap8, &[vec![100, 0, 0]]);
}

#[test]
fn silicon_qdq_gemm_with_bias_and_zero_points_matches_onnx_reference() {
    let bytes = qdq_gemm_onnx(2, 2, &[2, 0, 1, 3], Some(&[3, -2]), -1, 1, 2, false);
    let layers = linear::parse(&proto::model(&bytes).unwrap()).unwrap();
    let p8 = silicon::import(
        &bytes,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap();
    assert_eq!(p8.stats.classify_regime(), WeightRegime::ShiftAddPow2);
    assert_eq!(p8.stats.mul_taps, 0);
    assert_eq!(p8.stats.unit_taps, 2);
    assert_eq!(p8.stats.shift_taps, 1);
    assert_eq!(p8.stats.zero_taps, 1);

    let mut stores = Vec::new();
    for x0 in [-10i32, -1, 0, 1, 7, 15] {
        for x1 in [-8i32, -2, 0, 3, 12] {
            let want = linear::eval(&layers, &[x0, x1]);
            let st = vec![(x0 as u8) as u32, (x1 as u8) as u32, 0, 0];
            let got = p8.eval_forward(&st).unwrap();
            let got_i8: Vec<i32> = got[2..4]
                .iter()
                .map(|&v| i32::from(v as u8 as i8))
                .collect();
            assert_eq!(got_i8, want, "x=({x0},{x1})");
            stores.push(st);
        }
    }
    verify_rmir_roundtrip(&p8, &stores);
}

#[test]
fn silicon_revnet_one_layer_and_two_layer_relu_match_onnx_forward_and_backward() {
    let wf = [1i8, -1, 0, 1];
    let wg = [-2i8, 1, 1, 2];
    for two_layer in [false, true] {
        let bytes = revnet_onnx(2, &wf, &wg, two_layer);
        let net = revnet::parse(&proto::model(&bytes).unwrap()).unwrap();
        let p4 = silicon::import(
            &bytes,
            SiliconOptions::new(4).with_overflow(SiliconOverflow::ModularWrap),
        )
        .unwrap();
        assert_eq!(p4.stats.mul_taps, 0);
        assert_eq!(p4.zero_vars.is_empty(), !two_layer);

        let mut stores4 = Vec::new();
        for a0 in [0u32, 1, 3, 7, 8, 12, 15] {
            for b0 in [0u32, 2, 5, 9, 14] {
                let mut st = vec![a0, (a0 + 5) & 0xf, b0, (b0 ^ 3) & 0xf];
                st.resize(p4.vars.len(), 0);
                stores4.push(st);
            }
        }
        verify_rmir_roundtrip(&p4, &stores4);

        let p8 = silicon::import(
            &bytes,
            SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
        )
        .unwrap();
        let mut stores8 = Vec::new();
        for sample in [
            [0i32, 0, 0, 0],
            [3, -2, 4, -1],
            [-5, 6, -3, 2],
            [7, -4, 5, -6],
        ] {
            let want = revnet::eval_forward(&net, &sample);
            assert_eq!(revnet::eval_backward(&net, &want), sample);
            let mut st: Vec<u32> = sample.iter().map(|&v| (v as u8) as u32).collect();
            st.resize(p8.vars.len(), 0);
            let got = p8.eval_forward(&st).unwrap();
            let got_i8: Vec<i32> = got[0..4]
                .iter()
                .map(|&v| i32::from(v as u8 as i8))
                .collect();
            assert_eq!(got_i8, want, "two_layer={two_layer} sample={sample:?}");
            stores8.push(st);
        }
        verify_rmir_roundtrip(&p8, &stores8);
    }
}

#[test]
fn silicon_transformer_target_extracts_distinct_projections_and_ffn_while_auto_fails_closed() {
    let wq = [1i8, 0, 0, 1];
    let wk = [0i8, 1, -1, 0];
    let wv = [1i8, -1, 0, 1];
    let wwo = [-1i8, 1, 1, 0];
    let wup = [1i8, 1, -1, 0];
    let wdn = [0i8, -1, 1, 1];
    let bytes = rev_transformer_unit_scale_onnx(&wq, &wk, &wv, &wwo, &wup, &wdn);
    let auto_err = silicon::import(
        &bytes,
        SiliconOptions::new(4).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap_err();
    assert!(
        auto_err.to_string().contains("RevTransformer"),
        "{auto_err}"
    );

    let x0 = 5i32;
    let x1 = -3i32;
    let expected: [(TransformerPart, [i32; 2]); 6] = [
        (TransformerPart::Q, [x0, x1]),
        (TransformerPart::K, [-x1, x0]),
        (TransformerPart::V, [x0, -x0 + x1]),
        (TransformerPart::Wo, [-x0 + x1, x0]),
        (TransformerPart::FfnUp, [-120, -123]),
        (TransformerPart::FfnDown, [125, -8]),
    ];
    let mut single_outputs = BTreeSet::new();
    for (part, want_pair) in expected {
        let opts = SiliconOptions::new(8)
            .with_target(SiliconTarget::Transformer { block: 0, part })
            .with_overflow(SiliconOverflow::ModularWrap);
        let prog = silicon::import(&bytes, opts).unwrap();
        assert_eq!(prog.stats.mul_taps, 0, "{part:?}");
        assert_eq!(prog.stats.classify_regime(), WeightRegime::TernaryW158);
        let mut st = vec![(x0 as u8) as u32, (x1 as u8) as u32, 0, 0];
        st.resize(prog.vars.len(), 0);
        let out = prog.eval_forward(&st).unwrap();
        let pair = [out[prog.output_vars.start], out[prog.output_vars.start + 1]];
        let got_i8 = [
            i32::from(pair[0] as u8 as i8),
            i32::from(pair[1] as u8 as i8),
        ];
        assert_eq!(got_i8, want_pair, "{part:?}");
        assert!(
            single_outputs.insert(pair),
            "duplicate output {pair:?} for {part:?}"
        );
        verify_rmir_roundtrip(&prog, &[st]);
    }

    let ffn_prog = silicon::import(
        &bytes,
        SiliconOptions::new(8)
            .with_target(SiliconTarget::Transformer {
                block: 0,
                part: TransformerPart::Ffn,
            })
            .with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap();
    assert_eq!(ffn_prog.stats.mul_taps, 0);
    let mut ffn_st = vec![(x0 as u8) as u32, (x1 as u8) as u32, 0, 0];
    ffn_st.resize(ffn_prog.vars.len(), 0);
    verify_rmir_roundtrip(&ffn_prog, &[ffn_st]);
}

#[test]
fn silicon_rejects_non_topological_nodes_opset13_int8_add_and_preserves_revnet_error() {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (0.5, 0), false);
    inits.push(tensor_i8("wq", &[1, 1], &[1]));
    add_qdq_pair(&mut nodes, &mut inits, "dqw", ("wq", "wf"), (1.0, 0), false);
    nodes.push(node(
        "Gemm",
        "gemm0",
        &["xf", "wf"],
        &["gf"],
        vec![
            attr_f("alpha", 1.0),
            attr_f("beta", 1.0),
            attr_i("transB", 1),
        ],
    ));
    add_qdq_pair(&mut nodes, &mut inits, "qy", ("gf", "yq"), (0.5, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (0.5, 0), false);
    nodes.reverse();
    let reversed = build_model_opset(
        vec![value_info("x", FLOAT, &[1, 1])],
        vec![value_info("y", FLOAT, &[1, 1])],
        inits,
        nodes,
        14,
    );
    let topo_err = silicon::import(&reversed, SiliconOptions::new(8)).unwrap_err();
    assert!(
        topo_err.to_string().contains("not topologically ordered"),
        "{topo_err}"
    );

    let opset13_revnet = revnet_onnx_with_opset(2, &[1, 0, 0, 1], &[1, 0, 0, 1], false, 13);
    let opset_err = silicon::import(
        &opset13_revnet,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap_err();
    assert!(opset_err.to_string().contains("opset >= 14"), "{opset_err}");

    let mut bad_inits = Vec::new();
    let mut bad_nodes = Vec::new();
    add_qdq_pair(
        &mut bad_nodes,
        &mut bad_inits,
        "qx",
        ("x", "xq"),
        (0.5, 0),
        true,
    );
    bad_inits.push(tensor_i64("sp", &[2], &[2, 2]));
    bad_nodes.push(node(
        "Split",
        "split0",
        &["xq", "sp"],
        &["a0", "b0"],
        vec![attr_i("axis", 1)],
    ));
    bad_nodes.push(node("Add", "bad_add", &["a0", "b0"], &["y_q"], vec![]));
    add_qdq_pair(
        &mut bad_nodes,
        &mut bad_inits,
        "dqy",
        ("y_q", "y"),
        (0.5, 0),
        false,
    );
    let broken_revnet = build_model_opset(
        vec![value_info("x", FLOAT, &[1, 4])],
        vec![value_info("y", FLOAT, &[1, 2])],
        bad_inits,
        bad_nodes,
        14,
    );
    let auto_err = silicon::import(
        &broken_revnet,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap_err();
    assert!(
        !auto_err.to_string().contains("Split is not supported"),
        "Auto mode must preserve RevNet parse error, got: {auto_err}"
    );
}

#[test]
fn silicon_eval_and_emit_reject_malformed_chains_and_cap_bounds() {
    let good = qlinear_matmul_onnx(2, 2, &[1, 0, 0, 1], 0.5, 1.0, 0.5);
    assert!(silicon::import(&good, SiliconOptions::new(0)).is_err());
    assert!(silicon::import(&good, SiliconOptions::new(33)).is_err());
    assert!(silicon::import(&[0xff, 0xff, 0xff], SiliconOptions::new(4)).is_err());

    let bad_scale = qlinear_matmul_onnx(2, 2, &[1, 0, 0, 1], 0.5, 0.5, 0.5);
    let err = silicon::import(&bad_scale, SiliconOptions::new(8)).unwrap_err();
    assert!(
        err.to_string().contains("unit requantization scale"),
        "{err}"
    );

    let relu_w1 = LinearLayer {
        w: vec![1],
        n: 1,
        k: 1,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Shift {
            shift: 0,
            relu: true,
        },
    };
    assert!(silicon::emit_linear(&[relu_w1], 1).is_err());

    let bad_w = LinearLayer {
        w: vec![1],
        n: 2,
        k: 2,
        tokens: 1,
        bias: vec![0, 0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(silicon::eval_chain_modular(&[bad_w], &[1, 2], 4).is_err());

    let bad_bias = LinearLayer {
        w: vec![1, 0, 0, 1],
        n: 2,
        k: 2,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(silicon::eval_chain_modular(&[bad_bias], &[1, 2], 4).is_err());

    let l0 = LinearLayer {
        w: vec![1, 0, 0, 1],
        n: 2,
        k: 2,
        tokens: 1,
        bias: vec![0, 0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let l1_mismatch = LinearLayer {
        w: vec![1, 0, 0],
        n: 1,
        k: 3,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(silicon::eval_chain_modular(&[l0, l1_mismatch], &[1, 2], 4).is_err());

    let unit_layer = LinearLayer {
        w: vec![1],
        n: 1,
        k: 1,
        tokens: 1,
        bias: vec![0],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let too_many_layers = vec![unit_layer; MAX_SILICON_LAYERS + 1];
    assert!(matches!(
        silicon::eval_chain_modular(&too_many_layers, &[1], 4),
        Err(ImportError::TooMany { .. })
    ));

    let too_many_vars = LinearLayer {
        w: vec![0; MAX_SILICON_VARS + 1],
        n: MAX_SILICON_VARS + 1,
        k: 1,
        tokens: 1,
        bias: vec![0; MAX_SILICON_VARS + 1],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(matches!(
        silicon::emit_linear(std::slice::from_ref(&too_many_vars), 4),
        Err(ImportError::TooMany { .. })
    ));
    assert!(matches!(
        silicon::eval_chain_modular(&[too_many_vars], &[1], 4),
        Err(ImportError::TooMany { .. })
    ));

    let too_many_taps = LinearLayer {
        w: vec![1; MAX_SILICON_TAPS + 64],
        n: 64,
        k: (MAX_SILICON_TAPS / 64) + 1,
        tokens: 1,
        bias: vec![0; 64],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    assert!(matches!(
        silicon::emit_linear(std::slice::from_ref(&too_many_taps), 4),
        Err(ImportError::TooMany { .. })
    ));
    assert!(matches!(
        silicon::eval_chain_modular(
            &[too_many_taps],
            &vec![0u32; (MAX_SILICON_TAPS / 64) + 1],
            4
        ),
        Err(ImportError::TooMany { .. })
    ));

    let prog = silicon::import(
        &revnet_onnx(2, &[1, 0, 0, 1], &[1, 0, 0, 1], true),
        SiliconOptions::new(4).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap();
    assert!(prog.eval_forward(&[0, 0]).is_err());
    let mut dirty = vec![0u32; prog.vars.len()];
    let z = prog.zero_indices()[0];
    dirty[z] = 1;
    assert!(prog.eval_forward(&dirty).is_err());
}

#[test]
fn silicon_exact_revnet_rejects_int8_residual_overflow() {
    let f_active = revnet_onnx(1, &[1], &[0], false);
    let err_f = silicon::import(&f_active, SiliconOptions::new(9)).unwrap_err();
    assert!(
        err_f.to_string().contains("exceeds ONNX int8 [-128, 127]"),
        "expected ONNX int8 residual refusal for s1, got: {err_f}"
    );
    assert!(
        silicon::import(
            &f_active,
            SiliconOptions::new(9).with_overflow(SiliconOverflow::ModularWrap),
        )
        .is_ok()
    );

    let g_active = revnet_onnx(1, &[0], &[1], false);
    let err_g = silicon::import(&g_active, SiliconOptions::new(9)).unwrap_err();
    assert!(
        err_g.to_string().contains("exceeds ONNX int8 [-128, 127]"),
        "expected ONNX int8 residual refusal for s2, got: {err_g}"
    );

    let zero_block = revnet_onnx(1, &[0], &[0], false);
    let exact = silicon::import(&zero_block, SiliconOptions::new(8)).unwrap();
    assert_eq!(exact.overflow, SiliconOverflow::Exact);
}

#[test]
fn silicon_validation_rejects_empty_graph_name_and_rmsnorm_opset14() {
    let named = qlinear_matmul_onnx(2, 2, &[1, 0, 0, 1], 0.5, 1.0, 0.5);
    let mut unnamed = named.clone();
    let needle = b"recant_graph";
    let pos = unnamed
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("fixture contains graph name");
    unnamed[pos..pos + needle.len()].fill(b' ');
    let name_err = silicon::import(
        &unnamed,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap_err();
    assert!(
        name_err
            .to_string()
            .contains("graph name must be non-empty"),
        "expected empty graph name refusal, got: {name_err}"
    );

    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qparams(&mut inits, "a", 0.5, 0);
    inits.push(tensor_f32("gamma", &[2], &[1.0, 1.0]));
    nodes.push(node(
        "DequantizeLinear",
        "dq",
        &["x", "a_s", "a_z"],
        &["xf"],
        vec![],
    ));
    nodes.push(node(
        "RMSNormalization",
        "rms",
        &["xf", "gamma"],
        &["yf"],
        vec![attr_f("epsilon", 0.0)],
    ));
    nodes.push(node(
        "QuantizeLinear",
        "q",
        &["yf", "a_s", "a_z"],
        &["y"],
        vec![],
    ));
    let rms_op14 = build_model_opset(
        vec![value_info("x", INT8, &[1, 2])],
        vec![value_info("y", INT8, &[1, 2])],
        inits,
        nodes,
        14,
    );
    let rms_err = silicon::import(
        &rms_op14,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap_err();
    assert!(
        rms_err.to_string().contains("RMSNormalization")
            && rms_err.to_string().contains("opset >= 23"),
        "expected RMSNormalization opset refusal, got: {rms_err}"
    );
}
