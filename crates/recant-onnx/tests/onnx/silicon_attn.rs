use crate::onnx_builder::{
    add_qdq_pair, add_qparams, attr_i, attr_ints, build_model_opset, node, tensor_bool, tensor_f32,
    tensor_i8, tensor_i64, value_info,
};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_mir::interp;
use recant_mir::ir::{BinOp, Dir, Instr};
use recant_onnx::silicon::{
    self, SiliconKind, SiliconLowering, SiliconOptions, SiliconOverflow, SiliconProgram,
    SiliconTarget, WeightRegime,
};
use recant_onnx::tensor::{FLOAT, INT8};

#[derive(Clone, Copy)]
enum MaskStyle {
    None,
    WhereBeforeRelu,
    WhereAfterRelu,
    WhereInverted,
    MulBinaryFloat,
}

#[derive(Clone, Copy)]
struct AttnFixture<'a> {
    rank: usize,
    seq_len: usize,
    d: usize,
    wq: &'a [i8],
    wk: &'a [i8],
    wv: &'a [i8],
    wo: Option<&'a [i8]>,
    mask: MaskStyle,
    score_shift: u8,
    score_floor: bool,
    ctx_shift: u8,
    out_shift: u8,
    scale_x: f32,
}

#[allow(clippy::too_many_arguments)]
fn add_qdq_matmul(
    nodes: &mut Vec<crate::import::Raw>,
    inits: &mut Vec<crate::import::Raw>,
    tag: &str,
    src_f: &str,
    dst_q: &str,
    k: usize,
    n: usize,
    w_col_major: &[i8],
    s_in: f32,
    s_out: f32,
    zp_out: i8,
    relu: bool,
) {
    let w_name = format!("{tag}_wq");
    let wf_name = format!("{tag}_wf");
    let mm_name = format!("{tag}_mm");
    inits.push(tensor_i8(&w_name, &[k as i64, n as i64], w_col_major));
    add_qdq_pair(
        nodes,
        inits,
        &format!("{tag}_dqw"),
        (&w_name, &wf_name),
        (1.0, 0),
        false,
    );
    nodes.push(node(
        "MatMul",
        &format!("{tag}_matmul"),
        &[src_f, &wf_name],
        &[&mm_name],
        vec![],
    ));
    let q_in = if relu {
        let r_name = format!("{tag}_relu");
        nodes.push(node(
            "Relu",
            &format!("{tag}_relu_n"),
            &[&mm_name],
            &[&r_name],
            vec![],
        ));
        r_name
    } else {
        mm_name
    };
    let _ = s_in;
    add_qdq_pair(
        nodes,
        inits,
        &format!("{tag}_qy"),
        (&q_in, dst_q),
        (s_out, zp_out),
        true,
    );
}

fn emit_attn_nodes(
    nodes: &mut Vec<crate::import::Raw>,
    inits: &mut Vec<crate::import::Raw>,
    prefix: &str,
    src_q: &str,
    out_q: &str,
    fx: &AttnFixture<'_>,
) {
    let s = fx.seq_len;
    let d = fx.d;
    let sx = fx.scale_x;
    let xf = format!("{prefix}_xf");
    add_qdq_pair(
        nodes,
        inits,
        &format!("{prefix}_dqx"),
        (src_q, &xf),
        (sx, 0),
        false,
    );

    let qq = format!("{prefix}_qq");
    let kq = format!("{prefix}_kq");
    let vq = format!("{prefix}_vq");
    add_qdq_matmul(
        nodes,
        inits,
        &format!("{prefix}_q"),
        &xf,
        &qq,
        d,
        d,
        fx.wq,
        sx,
        sx,
        0,
        false,
    );
    add_qdq_matmul(
        nodes,
        inits,
        &format!("{prefix}_k"),
        &xf,
        &kq,
        d,
        d,
        fx.wk,
        sx,
        sx,
        0,
        false,
    );
    add_qdq_matmul(
        nodes,
        inits,
        &format!("{prefix}_v"),
        &xf,
        &vq,
        d,
        d,
        fx.wv,
        sx,
        sx,
        0,
        false,
    );

    let qf = format!("{prefix}_qf");
    let kf = format!("{prefix}_kf");
    let vf = format!("{prefix}_vf");
    add_qdq_pair(
        nodes,
        inits,
        &format!("{prefix}_dqq"),
        (&qq, &qf),
        (sx, 0),
        false,
    );
    add_qdq_pair(
        nodes,
        inits,
        &format!("{prefix}_dqk"),
        (&kq, &kf),
        (sx, 0),
        false,
    );
    add_qdq_pair(
        nodes,
        inits,
        &format!("{prefix}_dqv"),
        (&vq, &vf),
        (sx, 0),
        false,
    );

    let kt = format!("{prefix}_kt");
    let perm: &[i64] = if fx.rank == 3 { &[0, 2, 1] } else { &[1, 0] };
    nodes.push(node(
        "Transpose",
        &format!("{prefix}_tr"),
        &[&kf],
        &[&kt],
        vec![attr_ints("perm", perm)],
    ));

    let mut cur = format!("{prefix}_sc");
    nodes.push(node(
        "MatMul",
        &format!("{prefix}_qk"),
        &[&qf, &kt],
        &[&cur],
        vec![],
    ));

    let add_mask =
        |nodes: &mut Vec<_>, inits: &mut Vec<_>, cur_in: &str, style: MaskStyle| -> String {
            let masked = format!("{prefix}_masked");
            match style {
                MaskStyle::WhereBeforeRelu | MaskStyle::WhereAfterRelu => {
                    let mut m = Vec::with_capacity(s * s);
                    for i in 0..s {
                        for j in 0..s {
                            m.push(j <= i);
                        }
                    }
                    let mn = format!("{prefix}_cmask");
                    let zn = format!("{prefix}_czero");
                    inits.push(tensor_bool(&mn, &[s as i64, s as i64], &m));
                    inits.push(tensor_f32(&zn, &[], &[0.0]));
                    nodes.push(node(
                        "Where",
                        &format!("{prefix}_where"),
                        &[&mn, cur_in, &zn],
                        &[&masked],
                        vec![],
                    ));
                }
                MaskStyle::WhereInverted => {
                    let mut m = Vec::with_capacity(s * s);
                    for i in 0..s {
                        for j in 0..s {
                            m.push(j > i);
                        }
                    }
                    let mn = format!("{prefix}_cmask");
                    let zn = format!("{prefix}_czero");
                    inits.push(tensor_bool(&mn, &[s as i64, s as i64], &m));
                    inits.push(tensor_f32(&zn, &[], &[0.0]));
                    nodes.push(node(
                        "Where",
                        &format!("{prefix}_where"),
                        &[&mn, &zn, cur_in],
                        &[&masked],
                        vec![],
                    ));
                }
                MaskStyle::MulBinaryFloat => {
                    let mut m = Vec::with_capacity(s * s);
                    for i in 0..s {
                        for j in 0..s {
                            m.push(if j <= i { 1.0 } else { 0.0 });
                        }
                    }
                    let mn = format!("{prefix}_fmask");
                    inits.push(tensor_f32(&mn, &[s as i64, s as i64], &m));
                    nodes.push(node(
                        "Mul",
                        &format!("{prefix}_mulm"),
                        &[cur_in, &mn],
                        &[&masked],
                        vec![],
                    ));
                }
                MaskStyle::None => return cur_in.to_string(),
            }
            masked
        };

    if matches!(
        fx.mask,
        MaskStyle::WhereBeforeRelu | MaskStyle::WhereInverted | MaskStyle::MulBinaryFloat
    ) {
        cur = add_mask(nodes, inits, &cur, fx.mask);
    }
    let rel = format!("{prefix}_rel");
    nodes.push(node(
        "Relu",
        &format!("{prefix}_relu"),
        &[&cur],
        &[&rel],
        vec![],
    ));
    cur = rel;
    if matches!(fx.mask, MaskStyle::WhereAfterRelu) {
        cur = add_mask(nodes, inits, &cur, fx.mask);
    }

    let raw_s = sx * sx;
    let s_a = if fx.score_shift > 0 && fx.score_floor {
        let div_c = raw_s * ((1u32 << fx.score_shift) as f32);
        let dn = format!("{prefix}_sdiv_c");
        let dout = format!("{prefix}_sdiv");
        let fout = format!("{prefix}_sfloor");
        inits.push(tensor_f32(&dn, &[], &[div_c]));
        nodes.push(node(
            "Div",
            &format!("{prefix}_sdiv_n"),
            &[&cur, &dn],
            &[&dout],
            vec![],
        ));
        nodes.push(node(
            "Floor",
            &format!("{prefix}_sfloor_n"),
            &[&dout],
            &[&fout],
            vec![],
        ));
        let aq = format!("{prefix}_aq");
        let af = format!("{prefix}_af");
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_qa"),
            (&fout, &aq),
            (1.0, 0),
            true,
        );
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_dqa"),
            (&aq, &af),
            (1.0, 0),
            false,
        );
        cur = af;
        1.0
    } else if fx.score_shift > 0 {
        let sa = raw_s * ((1u32 << fx.score_shift) as f32);
        let aq = format!("{prefix}_aq");
        let af = format!("{prefix}_af");
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_qa"),
            (&cur, &aq),
            (sa, 0),
            true,
        );
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_dqa"),
            (&aq, &af),
            (sa, 0),
            false,
        );
        cur = af;
        sa
    } else {
        raw_s
    };

    let ctx_raw = format!("{prefix}_ctx_raw");
    nodes.push(node(
        "MatMul",
        &format!("{prefix}_av"),
        &[&cur, &vf],
        &[&ctx_raw],
        vec![],
    ));
    let mut ctx_cur = ctx_raw;
    let s_ctx_raw = s_a * sx;
    let s_ctx = if fx.ctx_shift > 0 {
        let div_c = s_ctx_raw * ((1u32 << fx.ctx_shift) as f32);
        let dn = format!("{prefix}_cdiv_c");
        let dout = format!("{prefix}_cdiv");
        let fout = format!("{prefix}_cfloor");
        inits.push(tensor_f32(&dn, &[], &[div_c]));
        nodes.push(node(
            "Div",
            &format!("{prefix}_cdiv_n"),
            &[&ctx_cur, &dn],
            &[&dout],
            vec![],
        ));
        nodes.push(node(
            "Floor",
            &format!("{prefix}_cfloor_n"),
            &[&dout],
            &[&fout],
            vec![],
        ));
        ctx_cur = fout;
        1.0
    } else {
        s_ctx_raw
    };

    if let Some(wo) = fx.wo {
        let ctx_q = format!("{prefix}_ctx_q");
        let ctx_f = format!("{prefix}_ctx_f");
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_qctx"),
            (&ctx_cur, &ctx_q),
            (s_ctx, 0),
            true,
        );
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_dqctx"),
            (&ctx_q, &ctx_f),
            (s_ctx, 0),
            false,
        );
        let wo_wq = format!("{prefix}_wo_wq");
        let wo_wf = format!("{prefix}_wo_wf");
        let wo_mm = format!("{prefix}_wo_mm");
        inits.push(tensor_i8(&wo_wq, &[d as i64, d as i64], wo));
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_dqwo"),
            (&wo_wq, &wo_wf),
            (1.0, 0),
            false,
        );
        nodes.push(node(
            "MatMul",
            &format!("{prefix}_wo"),
            &[&ctx_f, &wo_wf],
            &[&wo_mm],
            vec![],
        ));
        let (wo_fin, s_wo_out) = if fx.out_shift > 0 {
            let div_c = s_ctx * ((1u32 << fx.out_shift) as f32);
            let dn = format!("{prefix}_odiv_c");
            let dout = format!("{prefix}_odiv");
            let fout = format!("{prefix}_ofloor");
            inits.push(tensor_f32(&dn, &[], &[div_c]));
            nodes.push(node(
                "Div",
                &format!("{prefix}_odiv_n"),
                &[&wo_mm, &dn],
                &[&dout],
                vec![],
            ));
            nodes.push(node(
                "Floor",
                &format!("{prefix}_ofloor_n"),
                &[&dout],
                &[&fout],
                vec![],
            ));
            (fout, 1.0)
        } else {
            (wo_mm, s_ctx)
        };
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_qwo"),
            (&wo_fin, out_q),
            (s_wo_out, 0),
            true,
        );
    } else {
        add_qdq_pair(
            nodes,
            inits,
            &format!("{prefix}_qctx"),
            (&ctx_cur, out_q),
            (s_ctx, 0),
            true,
        );
    }
}

fn standalone_attn_onnx(fx: &AttnFixture<'_>) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    let dims: Vec<i64> = if fx.rank == 3 {
        vec![1, fx.seq_len as i64, fx.d as i64]
    } else {
        vec![fx.seq_len as i64, fx.d as i64]
    };
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qx",
        ("x", "xq"),
        (fx.scale_x, 0),
        true,
    );
    emit_attn_nodes(&mut nodes, &mut inits, "a", "xq", "yq", fx);
    let out_scale = if fx.out_shift > 0 || (fx.wo.is_none() && fx.ctx_shift > 0) {
        1.0
    } else if fx.score_shift > 0 && fx.score_floor {
        fx.scale_x
    } else {
        fx.scale_x * fx.scale_x * fx.scale_x * ((1u32 << fx.score_shift) as f32)
    };
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqy",
        ("yq", "y"),
        (out_scale, 0),
        false,
    );
    build_model_opset(
        vec![value_info("x", FLOAT, &dims)],
        vec![value_info("y", FLOAT, &dims)],
        inits,
        nodes,
        14,
    )
}

fn multi_head_attn_onnx(batched: bool, causal: bool) -> Vec<u8> {
    let (s, d, h) = (2usize, 4usize, 2usize);
    let dh = d / h;
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    let wq: [i8; 16] = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -1, 0, 0, 1, 0];
    let wk: [i8; 16] = [1, 0, 0, 0, 0, -1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
    let wv: [i8; 16] = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, 0, 0, 0, 0, 1];
    let wo: [i8; 16] = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];

    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (1.0, 0), false);
    add_qdq_matmul(
        &mut nodes, &mut inits, "q", "xf", "qq", d, d, &wq, 1.0, 1.0, 0, false,
    );
    add_qdq_matmul(
        &mut nodes, &mut inits, "k", "xf", "kq", d, d, &wk, 1.0, 1.0, 0, false,
    );
    add_qdq_matmul(
        &mut nodes, &mut inits, "v", "xf", "vq", d, d, &wv, 1.0, 1.0, 0, false,
    );
    add_qdq_pair(&mut nodes, &mut inits, "dqq", ("qq", "qf"), (1.0, 0), false);
    add_qdq_pair(&mut nodes, &mut inits, "dqk", ("kq", "kf"), (1.0, 0), false);
    add_qdq_pair(&mut nodes, &mut inits, "dqv", ("vq", "vf"), (1.0, 0), false);

    if batched {
        inits.push(tensor_i64("r4", &[4], &[1, s as i64, h as i64, dh as i64]));
        inits.push(tensor_i64("r3", &[3], &[1, s as i64, d as i64]));
        nodes.push(node("Reshape", "rq", &["qf", "r4"], &["q4"], vec![]));
        nodes.push(node(
            "Transpose",
            "tq",
            &["q4"],
            &["qh"],
            vec![attr_ints("perm", &[0, 2, 1, 3])],
        ));
        nodes.push(node("Reshape", "rk", &["kf", "r4"], &["k4"], vec![]));
        nodes.push(node(
            "Transpose",
            "tk",
            &["k4"],
            &["kht"],
            vec![attr_ints("perm", &[0, 2, 3, 1])],
        ));
        nodes.push(node("Reshape", "rv", &["vf", "r4"], &["v4"], vec![]));
        nodes.push(node(
            "Transpose",
            "tv",
            &["v4"],
            &["vh"],
            vec![attr_ints("perm", &[0, 2, 1, 3])],
        ));
        nodes.push(node("MatMul", "qk", &["qh", "kht"], &["sc"], vec![]));
        let rel_in = if causal {
            inits.push(tensor_bool("cm", &[2, 2], &[true, false, true, true]));
            inits.push(tensor_f32("cz", &[], &[0.0]));
            nodes.push(node("Where", "wh", &["cm", "sc", "cz"], &["scm"], vec![]));
            "scm"
        } else {
            "sc"
        };
        nodes.push(node("Relu", "rl", &[rel_in], &["aw"], vec![]));
        nodes.push(node("MatMul", "av", &["aw", "vh"], &["ch"], vec![]));
        nodes.push(node(
            "Transpose",
            "tc",
            &["ch"],
            &["ct"],
            vec![attr_ints("perm", &[0, 2, 1, 3])],
        ));
        nodes.push(node("Reshape", "rc", &["ct", "r3"], &["ctx_f"], vec![]));
    } else {
        inits.push(tensor_i64("sp", &[2], &[dh as i64, dh as i64]));
        nodes.push(node(
            "Split",
            "sq",
            &["qf", "sp"],
            &["q0", "q1"],
            vec![attr_i("axis", 2)],
        ));
        nodes.push(node(
            "Split",
            "sk",
            &["kf", "sp"],
            &["k0", "k1"],
            vec![attr_i("axis", 2)],
        ));
        nodes.push(node(
            "Split",
            "sv",
            &["vf", "sp"],
            &["v0", "v1"],
            vec![attr_i("axis", 2)],
        ));
        if causal {
            inits.push(tensor_bool("cm", &[2, 2], &[true, false, true, true]));
            inits.push(tensor_f32("cz", &[], &[0.0]));
        }
        for hi in 0..h {
            let kt = format!("kt{hi}");
            let sc = format!("sc{hi}");
            let aw = format!("aw{hi}");
            let ch = format!("ch{hi}");
            nodes.push(node(
                "Transpose",
                &format!("tk{hi}"),
                &[&format!("k{hi}")],
                &[&kt],
                vec![attr_ints("perm", &[0, 2, 1])],
            ));
            nodes.push(node(
                "MatMul",
                &format!("qk{hi}"),
                &[&format!("q{hi}"), &kt],
                &[&sc],
                vec![],
            ));
            let rel_in = if causal {
                let sm = format!("sm{hi}");
                nodes.push(node(
                    "Where",
                    &format!("wh{hi}"),
                    &["cm", &sc, "cz"],
                    &[&sm],
                    vec![],
                ));
                sm
            } else {
                sc
            };
            nodes.push(node("Relu", &format!("rl{hi}"), &[&rel_in], &[&aw], vec![]));
            nodes.push(node(
                "MatMul",
                &format!("av{hi}"),
                &[&aw, &format!("v{hi}")],
                &[&ch],
                vec![],
            ));
        }
        nodes.push(node(
            "Concat",
            "cat",
            &["ch0", "ch1"],
            &["ctx_f"],
            vec![attr_i("axis", 2)],
        ));
    }

    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qctx",
        ("ctx_f", "ctx_q"),
        (1.0, 0),
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqctx",
        ("ctx_q", "ctx_ff"),
        (1.0, 0),
        false,
    );
    add_qdq_matmul(
        &mut nodes, &mut inits, "wo", "ctx_ff", "yq", d, d, &wo, 1.0, 1.0, 0, false,
    );
    add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (1.0, 0), false);
    build_model_opset(
        vec![value_info("x", FLOAT, &[1, s as i64, d as i64])],
        vec![value_info("y", FLOAT, &[1, s as i64, d as i64])],
        inits,
        nodes,
        14,
    )
}

#[allow(clippy::too_many_arguments)]
fn rev_transformer_block_onnx(
    s: usize,
    d: usize,
    wq: &[i8],
    wk: &[i8],
    wv: &[i8],
    wo: Option<&[i8]>,
    ffn_up: &[i8],
    ffn_dn: &[i8],
    qdq_add: bool,
    causal: bool,
) -> Vec<u8> {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    let total = (2 * d) as i64;
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
    inits.push(tensor_i64("sp", &[2], &[d as i64, d as i64]));
    nodes.push(node(
        "Split",
        "split0",
        &["xq", "sp"],
        &["a0", "b0"],
        vec![attr_i("axis", 2)],
    ));

    let fx = AttnFixture {
        rank: 3,
        seq_len: s,
        d,
        wq,
        wk,
        wv,
        wo,
        mask: if causal {
            MaskStyle::WhereBeforeRelu
        } else {
            MaskStyle::None
        },
        score_shift: 0,
        score_floor: true,
        ctx_shift: 0,
        out_shift: 0,
        scale_x: 1.0,
    };
    emit_attn_nodes(&mut nodes, &mut inits, "b0a", "b0", "attn_q", &fx);

    let a1 = if qdq_add {
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_a0",
            ("a0", "a0f"),
            (1.0, 0),
            false,
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_aq",
            ("attn_q", "attnf"),
            (1.0, 0),
            false,
        );
        nodes.push(node("Add", "add_a", &["a0f", "attnf"], &["a1f"], vec![]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "q_a1",
            ("a1f", "a1"),
            (1.0, 0),
            true,
        );
        "a1"
    } else {
        nodes.push(node("Add", "add_a", &["a0", "attn_q"], &["a1"], vec![]));
        "a1"
    };

    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_a1",
        (a1, "a1_ffn_in"),
        (1.0, 0),
        false,
    );
    add_qdq_matmul(
        &mut nodes,
        &mut inits,
        "fup",
        "a1_ffn_in",
        "h_q",
        d,
        d,
        ffn_up,
        1.0,
        1.0,
        -128,
        true,
    );
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dq_h",
        ("h_q", "h_f"),
        (1.0, -128),
        false,
    );
    add_qdq_matmul(
        &mut nodes, &mut inits, "fdn", "h_f", "ffn_q", d, d, ffn_dn, 1.0, 1.0, 0, false,
    );

    let b1 = if qdq_add {
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_b0",
            ("b0", "b0f"),
            (1.0, 0),
            false,
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dq_fq",
            ("ffn_q", "ffnf"),
            (1.0, 0),
            false,
        );
        nodes.push(node("Add", "add_b", &["b0f", "ffnf"], &["b1f"], vec![]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "q_b1",
            ("b1f", "b1"),
            (1.0, 0),
            true,
        );
        "b1"
    } else {
        nodes.push(node("Add", "add_b", &["b0", "ffn_q"], &["b1"], vec![]));
        "b1"
    };

    nodes.push(node(
        "Concat",
        "cat0",
        &[a1, b1],
        &["joined"],
        vec![attr_i("axis", 2)],
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "dqy",
        ("joined", "y"),
        (1.0, 0),
        false,
    );
    build_model_opset(
        vec![value_info("x", FLOAT, &[1, s as i64, total])],
        vec![value_info("y", FLOAT, &[1, s as i64, total])],
        inits,
        nodes,
        14,
    )
}

fn verify_rmir_roundtrip(prog: &SiliconProgram, samples: &[Vec<u32>]) {
    let ast = recant_syntax::parse_checked(&prog.source).expect("parse_checked");
    let module = recant_mir::lower::lower(&ast).expect("lower");
    let checked = recant_mir::wf::check(&module).expect("wf");
    assert_eq!(
        audit(&module).classification,
        ChargeClassification::ZeroBurn
    );
    let mut rmir_muls = 0usize;
    for instr in module
        .procs
        .iter()
        .chain(std::iter::once(&module.main))
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
    {
        assert!(!matches!(instr, Instr::Mem { .. } | Instr::Flag { .. }));
        if let Instr::Update { e, .. } = instr
            && e.any_bin(|op| op == BinOp::Mul)
        {
            rmir_muls += 1;
        }
    }
    assert_eq!(rmir_muls, prog.stats.mul_taps + prog.stats.dynamic_mul_ops);
    let mask = prog.mask();
    let zeros = prog.zero_indices();
    for start in samples {
        let want = prog.eval_forward(start).expect("eval_forward");
        let end = interp::run(&checked, Dir::Forward, DEFAULT_FUEL, DEFAULT_BUDGET, start)
            .expect("rmir forward");
        let got: Vec<u32> = end.iter().map(|&w| w & mask).collect();
        assert_eq!(got, want, "forward mismatch on start={start:?}");
        for &z in &zeros {
            assert_eq!(got[z], 0, "zero var {} dirty", prog.vars[z]);
        }
        let back = interp::run(&checked, Dir::Backward, DEFAULT_FUEL, DEFAULT_BUDGET, &end)
            .expect("rmir backward");
        let got_back: Vec<u32> = back.iter().map(|&w| w & mask).collect();
        let want_back = prog.eval_backward(&got).expect("eval_backward");
        assert_eq!(got_back, *start, "backward restore failed");
        assert_eq!(want_back, *start, "eval_backward mismatch");
    }
}

#[test]
fn standalone_rev_attention_causal_bidirectional_shifts_and_regimes() {
    let wq: [i8; 4] = [1, 0, -1, 1];
    let wk: [i8; 4] = [1, -1, 0, 1];
    let wv: [i8; 4] = [1, 0, 1, -1];
    let wo: [i8; 4] = [1, -1, 0, 1];

    for (rank, mask, want_causal, want_dyn_muls) in [
        (3, MaskStyle::WhereBeforeRelu, true, 12usize),
        (3, MaskStyle::WhereAfterRelu, true, 12),
        (3, MaskStyle::WhereInverted, true, 12),
        (2, MaskStyle::MulBinaryFloat, true, 12),
        (3, MaskStyle::None, false, 16),
    ] {
        let bytes = standalone_attn_onnx(&AttnFixture {
            rank,
            seq_len: 2,
            d: 2,
            wq: &wq,
            wk: &wk,
            wv: &wv,
            wo: Some(&wo),
            mask,
            score_shift: 1,
            score_floor: true,
            ctx_shift: 0,
            out_shift: 0,
            scale_x: 1.0,
        });
        let prog = silicon::import(
            &bytes,
            SiliconOptions::new(6).with_overflow(SiliconOverflow::ModularWrap),
        )
        .expect("import attention");
        assert_eq!(prog.stats.mul_taps, 0);
        assert_eq!(prog.stats.dynamic_mul_ops, want_dyn_muls);
        assert_eq!(prog.stats.classify_regime(), WeightRegime::TernaryW158);
        let SiliconKind::RevAttention(ref a) = prog.kind else {
            panic!("expected RevAttention");
        };
        assert_eq!(a.causal, want_causal);
        assert_eq!(a.score_shift, 1);
        let mut s0 = vec![0u32; prog.vars.len()];
        s0[0] = 2;
        s0[1] = 1;
        s0[2] = 3;
        s0[3] = 62;
        let mut s1 = vec![0u32; prog.vars.len()];
        s1[0] = 63;
        s1[1] = 3;
        s1[2] = 2;
        s1[3] = 1;
        s1[4] = 5;
        verify_rmir_roundtrip(&prog, &[s0, s1]);
    }

    let w4_q: [i8; 4] = [3, -5, 7, 1];
    let w4_k: [i8; 4] = [-3, 5, 1, -7];
    let w4_v: [i8; 4] = [5, -3, 2, 3];
    let bytes_w4 = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 2,
        d: 2,
        wq: &w4_q,
        wk: &w4_k,
        wv: &w4_v,
        wo: None,
        mask: MaskStyle::WhereBeforeRelu,
        score_shift: 0,
        score_floor: true,
        ctx_shift: 1,
        out_shift: 0,
        scale_x: 1.0,
    });
    let prog_csd = silicon::import(
        &bytes_w4,
        SiliconOptions::new(6)
            .with_target(SiliconTarget::RevAttention)
            .with_overflow(SiliconOverflow::ModularWrap),
    )
    .expect("w4 csd");
    let prog_mul = silicon::import(
        &bytes_w4,
        SiliconOptions::new(6)
            .with_target(SiliconTarget::RevAttention)
            .with_lowering(SiliconLowering::GeneralMul)
            .with_overflow(SiliconOverflow::ModularWrap),
    )
    .expect("w4 mul");
    assert_eq!(prog_csd.stats.classify_regime(), WeightRegime::GeneralCsd);
    assert_eq!(prog_csd.stats.mul_taps, 0);
    assert_eq!(prog_mul.stats.classify_regime(), WeightRegime::GeneralMul);
    assert!(prog_mul.stats.mul_taps > 0);
    assert_eq!(
        prog_csd.stats.dynamic_mul_ops,
        prog_mul.stats.dynamic_mul_ops
    );

    let mut st = vec![0u32; prog_csd.vars.len()];
    st[0] = 2;
    st[1] = 61;
    st[2] = 3;
    st[3] = 1;
    assert_eq!(
        prog_csd.eval_forward(&st).unwrap()[prog_csd.output_vars.clone()],
        prog_mul.eval_forward(&st).unwrap()[prog_mul.output_vars.clone()]
    );
    verify_rmir_roundtrip(&prog_csd, &[st.clone()]);
    verify_rmir_roundtrip(&prog_mul, &[st]);
}

#[test]
fn multi_head_batched_and_split_attention_match_bit_exact() {
    let batched = multi_head_attn_onnx(true, true);
    let split = multi_head_attn_onnx(false, true);
    let opts = SiliconOptions::new(6).with_overflow(SiliconOverflow::ModularWrap);
    let pb = silicon::import(&batched, opts).expect("batched mha");
    let ps = silicon::import(&split, opts).expect("split mha");
    let SiliconKind::RevAttention(ref ab) = pb.kind else {
        panic!("expected RevAttention");
    };
    let SiliconKind::RevAttention(ref a_s) = ps.kind else {
        panic!("expected RevAttention");
    };
    assert_eq!(ab.num_heads, 2);
    assert_eq!(a_s.num_heads, 2);
    assert!(ab.causal && a_s.causal);

    let mut st = vec![0u32; pb.vars.len()];
    for (i, val) in [1u32, 2, 63, 3, 2, 62, 1, 2].into_iter().enumerate() {
        st[i] = val;
    }
    assert_eq!(
        pb.eval_forward(&st).unwrap()[pb.output_vars.clone()],
        ps.eval_forward(&st).unwrap()[ps.output_vars.clone()]
    );
    verify_rmir_roundtrip(&pb, &[st.clone()]);
    verify_rmir_roundtrip(&ps, &[st]);
}

#[test]
fn complete_two_stream_rev_transformer_block_forward_and_algebraic_inverse() {
    let wq: [i8; 4] = [1, 0, -1, 1];
    let wk: [i8; 4] = [1, -1, 0, 1];
    let wv: [i8; 4] = [1, 0, 1, -1];
    let wo: [i8; 4] = [1, 0, -1, 1];
    let fup: [i8; 4] = [1, -1, 0, 1];
    let fdn: [i8; 4] = [1, 0, -1, 1];

    for (qdq_add, with_wo) in [(false, false), (true, true)] {
        let bytes = rev_transformer_block_onnx(
            2,
            2,
            &wq,
            &wk,
            &wv,
            with_wo.then_some(&wo[..]),
            &fup,
            &fdn,
            qdq_add,
            true,
        );
        let prog_auto = silicon::import(
            &bytes,
            SiliconOptions::new(6).with_overflow(SiliconOverflow::ModularWrap),
        )
        .expect("auto rev transformer block");
        let prog_explicit = silicon::import(
            &bytes,
            SiliconOptions::new(6)
                .with_target(SiliconTarget::RevTransformerBlock)
                .with_overflow(SiliconOverflow::ModularWrap),
        )
        .expect("explicit rev transformer block");
        assert_eq!(prog_auto.source, prog_explicit.source);
        assert!(matches!(prog_auto.kind, SiliconKind::RevTransformer(_)));
        assert_eq!(prog_auto.input_vars, prog_auto.output_vars);
        assert_eq!(prog_auto.stats.mul_taps, 0);
        assert_eq!(prog_auto.stats.dynamic_mul_ops, 12);

        let mut st = vec![0u32; prog_auto.vars.len()];
        for (i, val) in [3u32, 62, 1, 2, 63, 4, 2, 61].into_iter().enumerate() {
            st[i] = val;
        }
        verify_rmir_roundtrip(&prog_auto, &[st]);
    }
}

#[test]
fn pure_int8_qlinear_attention_with_int8_div_and_where() {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qparams(&mut inits, "qa", 1.0, 0);
    add_qparams(&mut inits, "qw", 1.0, 0);
    add_qparams(&mut inits, "qy", 1.0, 0);
    inits.push(tensor_i8("wq", &[2, 2], &[1, 0, 0, 1]));
    inits.push(tensor_i8("wk", &[2, 2], &[1, 0, 0, -1]));
    inits.push(tensor_i8("wv", &[2, 2], &[0, 1, 1, 0]));
    for (name, w, out) in [("mq", "wq", "q"), ("mk", "wk", "k"), ("mv", "wv", "v")] {
        nodes.push(node(
            "QLinearMatMul",
            name,
            &["x", "qa_s", "qa_z", w, "qw_s", "qw_z", "qy_s", "qy_z"],
            &[out],
            vec![],
        ));
    }
    nodes.push(node(
        "Transpose",
        "tk",
        &["k"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node(
        "QLinearMatMul",
        "qk",
        &["q", "qy_s", "qy_z", "kt", "qy_s", "qy_z", "qy_s", "qy_z"],
        &["sc"],
        vec![],
    ));
    inits.push(tensor_bool("cm", &[2, 2], &[true, false, true, true]));
    inits.push(tensor_i8("cz", &[], &[0]));
    nodes.push(node("Where", "wh", &["cm", "sc", "cz"], &["sm"], vec![]));
    nodes.push(node("Relu", "rl", &["sm"], &["sr"], vec![]));
    inits.push(tensor_i8("d2", &[], &[2]));
    nodes.push(node("Div", "dv", &["sr", "d2"], &["aw"], vec![]));
    nodes.push(node(
        "QLinearMatMul",
        "av",
        &["aw", "qy_s", "qy_z", "v", "qy_s", "qy_z", "qy_s", "qy_z"],
        &["y"],
        vec![],
    ));
    let bytes = build_model_opset(
        vec![value_info("x", INT8, &[1, 2, 2])],
        vec![value_info("y", INT8, &[1, 2, 2])],
        inits,
        nodes,
        14,
    );
    let prog = silicon::import(
        &bytes,
        SiliconOptions::new(6).with_overflow(SiliconOverflow::ModularWrap),
    )
    .expect("pure int8 qlinear attention");
    let SiliconKind::RevAttention(ref a) = prog.kind else {
        panic!("expected RevAttention");
    };
    assert!(a.causal && a.scores_quantized_i8 && a.score_shift == 1 && a.score_shift_exact_floor);
    let mut st = vec![0u32; prog.vars.len()];
    st[0] = 3;
    st[1] = 1;
    st[2] = 2;
    st[3] = 63;
    verify_rmir_roundtrip(&prog, &[st]);
}

#[test]
fn exact_mode_range_prover_and_fail_closed_invariants() {
    let exact_bytes = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 2,
        d: 1,
        wq: &[1],
        wk: &[1],
        wv: &[1],
        wo: None,
        mask: MaskStyle::WhereBeforeRelu,
        score_shift: 9,
        score_floor: true,
        ctx_shift: 7,
        out_shift: 0,
        scale_x: 1.0,
    });
    let err15 = silicon::import(&exact_bytes, SiliconOptions::new(15)).unwrap_err();
    assert!(
        err15.to_string().contains("requires width >= 16"),
        "{err15}"
    );
    let ok16 = silicon::import(&exact_bytes, SiliconOptions::new(16)).expect("exact 16-bit");
    assert_eq!(ok16.arithmetic_label(), "exact_no_overflow");
    let mut st16 = vec![0u32; ok16.vars.len()];
    st16[0] = ((-128i32) as u32) & 0xffff;
    st16[1] = 127;
    verify_rmir_roundtrip(&ok16, &[st16]);

    let bounded_bytes = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 2,
        d: 2,
        wq: &[1, 0, 0, 1],
        wk: &[1, 0, 0, 1],
        wv: &[1, 0, 0, 1],
        wo: None,
        mask: MaskStyle::WhereBeforeRelu,
        score_shift: 2,
        score_floor: true,
        ctx_shift: 0,
        out_shift: 0,
        scale_x: 1.0,
    });
    assert!(
        silicon::import(
            &bounded_bytes,
            SiliconOptions::new(8).with_input_range(-3, 3)
        )
        .is_ok()
    );
    let p_b = silicon::import(
        &bounded_bytes,
        SiliconOptions::new(8).with_input_range(-3, 3),
    )
    .expect("bounded exact");
    assert_eq!(p_b.arithmetic_label(), "exact_bounded_input");
    assert!(silicon::import(&bounded_bytes, SiliconOptions::new(8)).is_err());

    let unfloored = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 2,
        d: 1,
        wq: &[1],
        wk: &[1],
        wv: &[1],
        wo: None,
        mask: MaskStyle::WhereBeforeRelu,
        score_shift: 9,
        score_floor: false,
        ctx_shift: 7,
        out_shift: 0,
        scale_x: 1.0,
    });
    let err_uf = silicon::import(&unfloored, SiliconOptions::new(16)).unwrap_err();
    assert!(err_uf.to_string().contains("Floor"), "{err_uf}");
    assert!(
        silicon::import(
            &unfloored,
            SiliconOptions::new(16).with_overflow(SiliconOverflow::ModularWrap)
        )
        .is_ok()
    );

    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (1.0, 0), false);
    add_qdq_matmul(
        &mut nodes,
        &mut inits,
        "q",
        "xf",
        "qq",
        1,
        1,
        &[1],
        1.0,
        1.0,
        0,
        false,
    );
    add_qdq_matmul(
        &mut nodes,
        &mut inits,
        "k",
        "xf",
        "kq",
        1,
        1,
        &[1],
        1.0,
        1.0,
        0,
        false,
    );
    add_qdq_matmul(
        &mut nodes,
        &mut inits,
        "v",
        "xf",
        "vq",
        1,
        1,
        &[1],
        1.0,
        1.0,
        0,
        false,
    );
    add_qdq_pair(&mut nodes, &mut inits, "dqq", ("qq", "qf"), (1.0, 0), false);
    add_qdq_pair(&mut nodes, &mut inits, "dqk", ("kq", "kf"), (1.0, 0), false);
    add_qdq_pair(&mut nodes, &mut inits, "dqv", ("vq", "vf"), (1.0, 0), false);
    nodes.push(node(
        "Transpose",
        "tr",
        &["kf"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node("MatMul", "qk", &["qf", "kt"], &["sc"], vec![]));
    inits.push(tensor_bool("badm", &[2, 2], &[true, true, false, true]));
    inits.push(tensor_f32("cz", &[], &[0.0]));
    nodes.push(node("Where", "wh", &["badm", "sc", "cz"], &["sm"], vec![]));
    nodes.push(node("Relu", "rl", &["sm"], &["aw"], vec![]));
    nodes.push(node("MatMul", "av", &["aw", "vf"], &["ctx"], vec![]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qctx",
        ("ctx", "yq"),
        (1.0, 0),
        true,
    );
    add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (1.0, 0), false);
    let bad_mask = build_model_opset(
        vec![value_info("x", FLOAT, &[1, 2, 1])],
        vec![value_info("y", FLOAT, &[1, 2, 1])],
        inits,
        nodes,
        14,
    );
    let mask_err = silicon::import(
        &bad_mask,
        SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap),
    )
    .unwrap_err();
    assert!(mask_err.to_string().contains("causal"), "{mask_err}");

    let block_bytes = rev_transformer_block_onnx(
        2,
        2,
        &[1, 0, 0, 1],
        &[1, 0, 0, 1],
        &[1, 0, 0, 1],
        None,
        &[1, 0, 0, 1],
        &[1, 0, 0, 1],
        false,
        true,
    );
    assert!(silicon::import(&block_bytes, SiliconOptions::new(16)).is_err());
}

#[test]
fn exact_mode_rejects_non_pow2_float_scales_and_accepts_pow2_scales() {
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (1.0, 0), false);
    for (tag, w, sc) in [
        ("q", 10i8, 0.15f32),
        ("k", 10i8, 0.15f32),
        ("v", 1i8, 1.0f32),
    ] {
        let wq = format!("a_{tag}_wq");
        let wf = format!("a_{tag}_wf");
        let mm = format!("a_{tag}_mm");
        let out_q = format!("a_{tag}_q");
        let out_f = format!("a_{tag}_f");
        inits.push(tensor_i8(&wq, &[1, 1], &[w]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("a_{tag}_dqw"),
            (&wq, &wf),
            (sc, 0),
            false,
        );
        nodes.push(node(
            "MatMul",
            &format!("a_{tag}_m"),
            &["xf", &wf],
            &[&mm],
            vec![],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("a_{tag}_qy"),
            (&mm, &out_q),
            (sc, 0),
            true,
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("a_{tag}_dqy"),
            (&out_q, &out_f),
            (sc, 0),
            false,
        );
    }
    nodes.push(node(
        "Transpose",
        "a_tr",
        &["a_k_f"],
        &["a_kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node(
        "MatMul",
        "a_qk",
        &["a_q_f", "a_kt"],
        &["a_sc"],
        vec![],
    ));
    nodes.push(node("Relu", "a_rl", &["a_sc"], &["a_sr"], vec![]));
    inits.push(tensor_f32("a_sd", &[], &[0.045f32]));
    nodes.push(node("Div", "a_div", &["a_sr", "a_sd"], &["a_dv"], vec![]));
    nodes.push(node("Floor", "a_fl", &["a_dv"], &["a_aw"], vec![]));
    nodes.push(node(
        "MatMul",
        "a_av",
        &["a_aw", "a_v_f"],
        &["a_ctx"],
        vec![],
    ));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "a_qctx",
        ("a_ctx", "yq"),
        (1.0, 0),
        true,
    );
    add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (1.0, 0), false);
    let astra_non_pow2 = build_model_opset(
        vec![value_info("x", FLOAT, &[1, 1, 1])],
        vec![value_info("y", FLOAT, &[1, 1, 1])],
        inits,
        nodes,
        14,
    );
    let err_astra = silicon::import(
        &astra_non_pow2,
        SiliconOptions::new(8).with_input_range(0, 1),
    )
    .unwrap_err();
    assert!(
        err_astra.to_string().contains("power-of-two"),
        "expected non-pow2 Exact refusal, got: {err_astra}"
    );
    assert!(
        silicon::import(
            &astra_non_pow2,
            SiliconOptions::new(8).with_overflow(SiliconOverflow::ModularWrap)
        )
        .is_ok()
    );

    let opus_non_pow2 = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 2,
        d: 1,
        wq: &[1],
        wk: &[1],
        wv: &[1],
        wo: None,
        mask: MaskStyle::WhereBeforeRelu,
        score_shift: 0,
        score_floor: true,
        ctx_shift: 1,
        out_shift: 0,
        scale_x: 0.1f32,
    });
    let err_opus = silicon::import(
        &opus_non_pow2,
        SiliconOptions::new(7).with_input_range(-3, 3),
    )
    .unwrap_err();
    assert!(
        err_opus.to_string().contains("power-of-two"),
        "expected Opus 0.1 scale Exact refusal, got: {err_opus}"
    );
    assert!(
        silicon::import(
            &opus_non_pow2,
            SiliconOptions::new(7).with_overflow(SiliconOverflow::ModularWrap)
        )
        .is_ok()
    );

    for scale_x in [0.25f32, 0.5f32, 0.125f32] {
        let mut p_inits = Vec::new();
        let mut p_nodes = Vec::new();
        let sw = 0.5f32;
        let sq = scale_x * sw;
        add_qdq_pair(
            &mut p_nodes,
            &mut p_inits,
            "qx",
            ("x", "xq"),
            (scale_x, 0),
            true,
        );
        add_qdq_pair(
            &mut p_nodes,
            &mut p_inits,
            "dqx",
            ("xq", "xf"),
            (scale_x, 0),
            false,
        );
        for (tag, w) in [("q", 1i8), ("k", 1i8), ("v", 1i8)] {
            let wq = format!("p_{tag}_wq");
            let wf = format!("p_{tag}_wf");
            let mm = format!("p_{tag}_mm");
            let oq = format!("p_{tag}_q");
            let of = format!("p_{tag}_f");
            p_inits.push(tensor_i8(&wq, &[1, 1], &[w]));
            add_qdq_pair(
                &mut p_nodes,
                &mut p_inits,
                &format!("p_{tag}_dqw"),
                (&wq, &wf),
                (sw, 0),
                false,
            );
            p_nodes.push(node(
                "MatMul",
                &format!("p_{tag}_m"),
                &["xf", &wf],
                &[&mm],
                vec![],
            ));
            add_qdq_pair(
                &mut p_nodes,
                &mut p_inits,
                &format!("p_{tag}_qy"),
                (&mm, &oq),
                (sq, 0),
                true,
            );
            add_qdq_pair(
                &mut p_nodes,
                &mut p_inits,
                &format!("p_{tag}_dqy"),
                (&oq, &of),
                (sq, 0),
                false,
            );
        }
        p_nodes.push(node(
            "Transpose",
            "p_tr",
            &["p_k_f"],
            &["p_kt"],
            vec![attr_ints("perm", &[0, 2, 1])],
        ));
        p_nodes.push(node(
            "MatMul",
            "p_qk",
            &["p_q_f", "p_kt"],
            &["p_sc"],
            vec![],
        ));
        p_inits.push(tensor_bool("p_cm", &[2, 2], &[true, false, true, true]));
        p_inits.push(tensor_f32("p_cz", &[], &[0.0]));
        p_nodes.push(node(
            "Where",
            "p_wh",
            &["p_cm", "p_sc", "p_cz"],
            &["p_sm"],
            vec![],
        ));
        p_nodes.push(node("Relu", "p_rl", &["p_sm"], &["p_sr"], vec![]));
        p_inits.push(tensor_f32("p_sd", &[], &[sq * sq * 2.0]));
        p_nodes.push(node("Div", "p_sdiv", &["p_sr", "p_sd"], &["p_sdo"], vec![]));
        p_nodes.push(node("Floor", "p_sfl", &["p_sdo"], &["p_aw"], vec![]));
        p_nodes.push(node(
            "MatMul",
            "p_av",
            &["p_aw", "p_v_f"],
            &["p_ctx0"],
            vec![],
        ));
        p_inits.push(tensor_f32("p_cd", &[], &[sq * 2.0]));
        p_nodes.push(node(
            "Div",
            "p_cdiv",
            &["p_ctx0", "p_cd"],
            &["p_cdo"],
            vec![],
        ));
        p_nodes.push(node("Floor", "p_cfl", &["p_cdo"], &["p_ctx1"], vec![]));
        add_qdq_pair(
            &mut p_nodes,
            &mut p_inits,
            "p_qctx",
            ("p_ctx1", "yq"),
            (1.0, 0),
            true,
        );
        add_qdq_pair(
            &mut p_nodes,
            &mut p_inits,
            "dqy",
            ("yq", "y"),
            (1.0, 0),
            false,
        );
        let pow2_bytes = build_model_opset(
            vec![value_info("x", FLOAT, &[1, 2, 1])],
            vec![value_info("y", FLOAT, &[1, 2, 1])],
            p_inits,
            p_nodes,
            14,
        );
        let prog = silicon::import(&pow2_bytes, SiliconOptions::new(7).with_input_range(-3, 3))
            .expect("exact normal pow2 scales accepted");
        assert_eq!(prog.arithmetic_label(), "exact_bounded_input");
        let mut st = vec![0u32; prog.vars.len()];
        st[0] = 3;
        st[1] = ((-2i32) as u32) & 0x7f;
        verify_rmir_roundtrip(&prog, &[st]);
    }
}

#[test]
fn exact_mode_enforces_f32_24bit_ceiling_and_emission_order_partials() {
    let mut id8 = [0i8; 64];
    for i in 0..8 {
        id8[i * 8 + i] = 1;
    }
    let opus_f32_ceil = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 2,
        d: 8,
        wq: &id8,
        wk: &id8,
        wv: &id8,
        wo: None,
        mask: MaskStyle::None,
        score_shift: 0,
        score_floor: true,
        ctx_shift: 19,
        out_shift: 0,
        scale_x: 1.0,
    });
    let err_ceil = silicon::import(&opus_f32_ceil, SiliconOptions::new(32)).unwrap_err();
    assert!(
        err_ceil.to_string().contains("2^24") || err_ceil.to_string().contains("16777216"),
        "expected float32 2^24 ceiling refusal, got: {err_ceil}"
    );

    let astra_attn_partial = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 1,
        d: 2,
        wq: &[2, 0, -2, 0],
        wk: &[0, 0, 0, 0],
        wv: &[0, 0, 0, 0],
        wo: None,
        mask: MaskStyle::None,
        score_shift: 0,
        score_floor: true,
        ctx_shift: 0,
        out_shift: 0,
        scale_x: 1.0,
    });
    let err_attn_p = silicon::import(
        &astra_attn_partial,
        SiliconOptions::new(3).with_input_range(2, 3),
    )
    .unwrap_err();
    assert!(
        err_attn_p.to_string().contains("overflows signed 3-bit"),
        "expected Astra attention partial-sum refusal, got: {err_attn_p}"
    );

    let mut f_inits = Vec::new();
    let mut f_nodes = Vec::new();
    add_qdq_pair(
        &mut f_nodes,
        &mut f_inits,
        "qx",
        ("x", "xq"),
        (1.0, 0),
        true,
    );
    f_inits.push(tensor_i64("sp", &[2], &[2, 2]));
    f_nodes.push(node(
        "Split",
        "sp0",
        &["xq", "sp"],
        &["a0", "b0"],
        vec![attr_i("axis", 2)],
    ));
    let attn_inc = AttnFixture {
        rank: 3,
        seq_len: 1,
        d: 2,
        wq: &[1, 0, 0, 0],
        wk: &[1, 0, 0, 0],
        wv: &[1, 0, 0, 0],
        wo: None,
        mask: MaskStyle::None,
        score_shift: 2,
        score_floor: true,
        ctx_shift: 2,
        out_shift: 0,
        scale_x: 1.0,
    };
    emit_attn_nodes(&mut f_nodes, &mut f_inits, "ba", "b0", "aq", &attn_inc);
    f_nodes.push(node("Add", "adda", &["a0", "aq"], &["a1"], vec![]));
    add_qdq_pair(
        &mut f_nodes,
        &mut f_inits,
        "dqa1",
        ("a1", "a1f"),
        (1.0, 0),
        false,
    );
    add_qdq_matmul(
        &mut f_nodes,
        &mut f_inits,
        "fu",
        "a1f",
        "hq",
        2,
        2,
        &[4, 0, -4, 0],
        1.0,
        1.0,
        -128,
        true,
    );
    add_qdq_pair(
        &mut f_nodes,
        &mut f_inits,
        "dqh",
        ("hq", "hf"),
        (1.0, -128),
        false,
    );
    add_qdq_matmul(
        &mut f_nodes,
        &mut f_inits,
        "fd",
        "hf",
        "fq",
        2,
        2,
        &[0, 0, 0, 0],
        1.0,
        1.0,
        0,
        false,
    );
    f_nodes.push(node("Add", "addb", &["b0", "fq"], &["b1"], vec![]));
    f_nodes.push(node(
        "Concat",
        "cat0",
        &["a1", "b1"],
        &["j"],
        vec![attr_i("axis", 2)],
    ));
    add_qdq_pair(
        &mut f_nodes,
        &mut f_inits,
        "dqy",
        ("j", "y"),
        (1.0, 0),
        false,
    );
    let astra_ffn_partial = build_model_opset(
        vec![value_info("x", FLOAT, &[1, 1, 4])],
        vec![value_info("y", FLOAT, &[1, 1, 4])],
        f_inits,
        f_nodes,
        14,
    );
    let err_ffn_p = silicon::import(
        &astra_ffn_partial,
        SiliconOptions::new(5).with_input_range(2, 3),
    )
    .unwrap_err();
    assert!(
        err_ffn_p.to_string().contains("overflows signed 5-bit"),
        "expected Astra Transformer FFN partial-sum refusal, got: {err_ffn_p}"
    );

    let ffn_direct_partial = rev_transformer_block_onnx(
        1,
        2,
        &[0, 0, 0, 0],
        &[0, 0, 0, 0],
        &[0, 0, 0, 0],
        None,
        &[6, 0, -6, 0],
        &[0, 0, 0, 0],
        false,
        false,
    );
    assert!(
        silicon::import(
            &ffn_direct_partial,
            SiliconOptions::new(5).with_input_range(2, 3)
        )
        .is_err()
    );

    let csd_partial = standalone_attn_onnx(&AttnFixture {
        rank: 3,
        seq_len: 1,
        d: 1,
        wq: &[7],
        wk: &[0],
        wv: &[0],
        wo: None,
        mask: MaskStyle::None,
        score_shift: 0,
        score_floor: true,
        ctx_shift: 0,
        out_shift: 0,
        scale_x: 1.0,
    });
    let err_csd = silicon::import(
        &csd_partial,
        SiliconOptions::new(5)
            .with_lowering(SiliconLowering::Csd)
            .with_input_range(2, 2),
    )
    .unwrap_err();
    assert!(
        err_csd.to_string().contains("csd")
            && err_csd.to_string().contains("overflows signed 5-bit"),
        "expected CSD micro-step overflow refusal, got: {err_csd}"
    );
    assert!(
        silicon::import(
            &csd_partial,
            SiliconOptions::new(5)
                .with_lowering(SiliconLowering::GeneralMul)
                .with_input_range(2, 2),
        )
        .is_ok()
    );
}

#[test]
fn strict_onnx_split_opset_schema_validation_on_stream_and_head_splits() {
    let build_stream_split = |opset: u64, with_split_tensor: bool, num_outputs: Option<i64>| {
        let mut inits = Vec::new();
        let mut nodes = Vec::new();
        add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
        let mut sp_ins = vec!["xq"];
        if with_split_tensor {
            inits.push(tensor_i64("sp", &[2], &[1, 1]));
            sp_ins.push("sp");
        }
        let mut sp_attrs = vec![attr_i("axis", 2)];
        if let Some(no) = num_outputs {
            sp_attrs.push(attr_i("num_outputs", no));
        }
        nodes.push(node("Split", "split0", &sp_ins, &["a0", "b0"], sp_attrs));
        let fx = AttnFixture {
            rank: 3,
            seq_len: 2,
            d: 1,
            wq: &[1],
            wk: &[1],
            wv: &[1],
            wo: None,
            mask: MaskStyle::WhereBeforeRelu,
            score_shift: 0,
            score_floor: true,
            ctx_shift: 0,
            out_shift: 0,
            scale_x: 1.0,
        };
        emit_attn_nodes(&mut nodes, &mut inits, "b0a", "b0", "aq", &fx);
        nodes.push(node("Add", "add_a", &["a0", "aq"], &["a1"], vec![]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dqa1",
            ("a1", "a1f"),
            (1.0, 0),
            false,
        );
        add_qdq_matmul(
            &mut nodes,
            &mut inits,
            "fu",
            "a1f",
            "hq",
            1,
            1,
            &[1],
            1.0,
            1.0,
            -128,
            true,
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "dqh",
            ("hq", "hf"),
            (1.0, -128),
            false,
        );
        add_qdq_matmul(
            &mut nodes,
            &mut inits,
            "fd",
            "hf",
            "fq",
            1,
            1,
            &[1],
            1.0,
            1.0,
            0,
            false,
        );
        nodes.push(node("Add", "add_b", &["b0", "fq"], &["b1"], vec![]));
        nodes.push(node(
            "Concat",
            "cat0",
            &["a1", "b1"],
            &["j"],
            vec![attr_i("axis", 2)],
        ));
        add_qdq_pair(&mut nodes, &mut inits, "dqy", ("j", "y"), (1.0, 0), false);
        build_model_opset(
            vec![value_info("x", FLOAT, &[1, 2, 2])],
            vec![value_info("y", FLOAT, &[1, 2, 2])],
            inits,
            nodes,
            opset,
        )
    };

    let build_head_split = |opset: u64, with_split_tensor: bool, num_outputs: Option<i64>| {
        let mut inits = Vec::new();
        let mut nodes = Vec::new();
        let w = [1i8, 0, 0, 1];
        add_qdq_pair(&mut nodes, &mut inits, "qx", ("x", "xq"), (1.0, 0), true);
        add_qdq_pair(&mut nodes, &mut inits, "dqx", ("xq", "xf"), (1.0, 0), false);
        add_qdq_matmul(
            &mut nodes, &mut inits, "q", "xf", "qq", 2, 2, &w, 1.0, 1.0, 0, false,
        );
        add_qdq_matmul(
            &mut nodes, &mut inits, "k", "xf", "kq", 2, 2, &w, 1.0, 1.0, 0, false,
        );
        add_qdq_matmul(
            &mut nodes, &mut inits, "v", "xf", "vq", 2, 2, &w, 1.0, 1.0, 0, false,
        );
        add_qdq_pair(&mut nodes, &mut inits, "dqq", ("qq", "qf"), (1.0, 0), false);
        add_qdq_pair(&mut nodes, &mut inits, "dqk", ("kq", "kf"), (1.0, 0), false);
        add_qdq_pair(&mut nodes, &mut inits, "dqv", ("vq", "vf"), (1.0, 0), false);
        if with_split_tensor {
            inits.push(tensor_i64("sp", &[2], &[1, 1]));
        }
        for (sname, inp, o0, o1) in [
            ("sq", "qf", "q0", "q1"),
            ("sk", "kf", "k0", "k1"),
            ("sv", "vf", "v0", "v1"),
        ] {
            let mut ins = vec![inp];
            if with_split_tensor {
                ins.push("sp");
            }
            let mut attrs = vec![attr_i("axis", 2)];
            if let Some(no) = num_outputs {
                attrs.push(attr_i("num_outputs", no));
            }
            nodes.push(node("Split", sname, &ins, &[o0, o1], attrs));
        }
        for hi in 0..2 {
            let kt = format!("kt{hi}");
            let sc = format!("sc{hi}");
            let aw = format!("aw{hi}");
            let ch = format!("ch{hi}");
            nodes.push(node(
                "Transpose",
                &format!("tk{hi}"),
                &[&format!("k{hi}")],
                &[&kt],
                vec![attr_ints("perm", &[0, 2, 1])],
            ));
            nodes.push(node(
                "MatMul",
                &format!("qk{hi}"),
                &[&format!("q{hi}"), &kt],
                &[&sc],
                vec![],
            ));
            nodes.push(node("Relu", &format!("rl{hi}"), &[&sc], &[&aw], vec![]));
            nodes.push(node(
                "MatMul",
                &format!("av{hi}"),
                &[&aw, &format!("v{hi}")],
                &[&ch],
                vec![],
            ));
        }
        nodes.push(node(
            "Concat",
            "cat",
            &["ch0", "ch1"],
            &["ctx_f"],
            vec![attr_i("axis", 2)],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            "qctx",
            ("ctx_f", "yq"),
            (1.0, 0),
            true,
        );
        add_qdq_pair(&mut nodes, &mut inits, "dqy", ("yq", "y"), (1.0, 0), false);
        build_model_opset(
            vec![value_info("x", FLOAT, &[1, 2, 2])],
            vec![value_info("y", FLOAT, &[1, 2, 2])],
            inits,
            nodes,
            opset,
        )
    };

    let wrap = SiliconOptions::new(6).with_overflow(SiliconOverflow::ModularWrap);
    for (opset, has_sp, num_out, label) in [
        (14, false, Some(2), "opset14_num_outputs"),
        (18, true, Some(2), "opset18_both_split_and_num_outputs"),
        (18, false, None, "opset18_neither_split_nor_num_outputs"),
    ] {
        assert!(
            silicon::import(&build_stream_split(opset, has_sp, num_out), wrap).is_err(),
            "stream split {label} must fail closed"
        );
        assert!(
            silicon::import(&build_head_split(opset, has_sp, num_out), wrap).is_err(),
            "head split {label} must fail closed"
        );
    }

    assert!(silicon::import(&build_stream_split(18, false, Some(2)), wrap).is_ok());
    assert!(silicon::import(&build_head_split(18, false, Some(2)), wrap).is_ok());
    assert!(silicon::import(&build_stream_split(18, true, None), wrap).is_ok());
    assert!(silicon::import(&build_head_split(18, true, None), wrap).is_ok());
}

#[test]
fn exact_rejects_rounded_pow2_weight_scale_overflowing_revnet_scale_aliased_opsets_and_bad_attr_type()
 {
    let tiny = f32::from_bits(0x0080_0000);
    let sw_adj = f32::from_bits((2.0 * tiny).to_bits() - 1);
    let mut inits = Vec::new();
    let mut nodes = Vec::new();
    add_qdq_pair(&mut nodes, &mut inits, "dqx", ("x", "xf"), (0.5, 0), false);
    for (tag, sw_val, out_s) in [("q", 1.0f32, 0.5f32), ("k", 1.0, 0.5), ("v", sw_adj, tiny)] {
        let wn = format!("{tag}w");
        let wf = format!("{tag}wf");
        let mm = format!("{tag}mm");
        let qi = format!("{tag}i");
        let df = format!("{tag}f");
        inits.push(tensor_i8(&wn, &[1, 1], &[1]));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("dw_{tag}"),
            (&wn, &wf),
            (sw_val, 0),
            false,
        );
        nodes.push(node(
            "MatMul",
            &format!("mm_{tag}"),
            &["xf", &wf],
            &[&mm],
            vec![],
        ));
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("q_{tag}"),
            (&mm, &qi),
            (out_s, 0),
            true,
        );
        add_qdq_pair(
            &mut nodes,
            &mut inits,
            &format!("d_{tag}"),
            (&qi, &df),
            (out_s, 0),
            false,
        );
    }
    nodes.push(node(
        "Transpose",
        "tk",
        &["kf"],
        &["kt"],
        vec![attr_ints("perm", &[0, 2, 1])],
    ));
    nodes.push(node("MatMul", "sc", &["qf", "kt"], &["scores"], vec![]));
    nodes.push(node("Relu", "rl", &["scores"], &["aw"], vec![]));
    nodes.push(node("MatMul", "av", &["aw", "vf"], &["ctx"], vec![]));
    inits.push(tensor_f32("divc", &[], &[tiny * 0.25]));
    nodes.push(node("Div", "dv", &["ctx", "divc"], &["dv_out"], vec![]));
    nodes.push(node("Floor", "fl", &["dv_out"], &["fl_out"], vec![]));
    add_qdq_pair(
        &mut nodes,
        &mut inits,
        "qy",
        ("fl_out", "y"),
        (1.0, 0),
        true,
    );
    let rounded_sw_onnx = build_model_opset(
        vec![value_info("x", INT8, &[1, 1, 1])],
        vec![value_info("y", INT8, &[1, 1, 1])],
        inits,
        nodes,
        14,
    );
    let exact_opts = SiliconOptions::new(16)
        .with_target(SiliconTarget::RevAttention)
        .with_input_range(0, 1);
    let err_sw = silicon::import(&rounded_sw_onnx, exact_opts)
        .expect_err("non-pow2 weight scale whose product rounds to pow2 must fail closed in Exact")
        .to_string();
    assert!(
        err_sw.contains("power-of-two"),
        "expected float32 pow2 refusal, got: {err_sw}"
    );

    let max_pow2 = f32::from_bits(0x7f00_0000);
    let mut r_inits = Vec::new();
    let mut r_nodes = Vec::new();
    r_nodes.push(node(
        "Split",
        "sp",
        &["x"],
        &["a", "b"],
        vec![attr_i("axis", 1)],
    ));
    for (tag, inp, dst, out, wval) in [("f", "b", "a", "a1", 1i8), ("g", "a1", "b", "b1", 0i8)] {
        let xf = format!("{tag}xf");
        let wn = format!("{tag}w");
        let wf = format!("{tag}wf");
        let mm = format!("{tag}mm");
        let yi = format!("{tag}i");
        add_qdq_pair(
            &mut r_nodes,
            &mut r_inits,
            &format!("d_{tag}"),
            (inp, &xf),
            (max_pow2, 0),
            false,
        );
        r_inits.push(tensor_i8(&wn, &[1, 1], &[wval]));
        add_qdq_pair(
            &mut r_nodes,
            &mut r_inits,
            &format!("dw_{tag}"),
            (&wn, &wf),
            (1.0, 0),
            false,
        );
        r_nodes.push(node(
            "MatMul",
            &format!("mm_{tag}"),
            &[&xf, &wf],
            &[&mm],
            vec![],
        ));
        add_qdq_pair(
            &mut r_nodes,
            &mut r_inits,
            &format!("q_{tag}"),
            (&mm, &yi),
            (max_pow2, 0),
            true,
        );
        r_nodes.push(node(
            "Add",
            &format!("add_{tag}"),
            &[dst, &yi],
            &[out],
            vec![],
        ));
    }
    r_nodes.push(node(
        "Concat",
        "cat",
        &["a1", "b1"],
        &["y"],
        vec![attr_i("axis", 1)],
    ));
    let revnet_overflow_scale = build_model_opset(
        vec![value_info("x", INT8, &[1, 2])],
        vec![value_info("y", INT8, &[1, 2])],
        r_inits,
        r_nodes,
        14,
    );
    let err_rn = silicon::import(
        &revnet_overflow_scale,
        SiliconOptions::new(8)
            .with_target(SiliconTarget::RevNet)
            .with_input_range(0, 2),
    )
    .expect_err("2^127 RevNet scale overflowing float32 must fail closed in Exact")
    .to_string();
    assert!(
        err_rn.contains("power-of-two"),
        "expected float32 headroom refusal, got: {err_rn}"
    );

    use crate::import::{Msg, Raw, encode, text};
    let g_bytes = encode(&Msg(vec![
        (1, node("Relu", "r0", &["x"], &["y"], vec![])),
        (2, text("g")),
        (11, value_info("x", INT8, &[1, 2])),
        (12, value_info("y", INT8, &[1, 2])),
    ]));
    let op1 = Raw::B(encode(&Msg(vec![(1, text("")), (2, Raw::V(14))])));
    let op2 = Raw::B(encode(&Msg(vec![(1, text("ai.onnx")), (2, Raw::V(18))])));
    let aliased = encode(&Msg(vec![
        (1, Raw::V(8)),
        (7, Raw::B(g_bytes)),
        (8, op1.clone()),
        (8, op2),
    ]));
    let err_alias = silicon::import(&aliased, SiliconOptions::new(8))
        .expect_err("aliased default domain opsets '' and 'ai.onnx' must be rejected")
        .to_string();
    assert!(
        err_alias.contains("opset import"),
        "expected duplicate opset import error, got: {err_alias}"
    );

    let bad_attr = Raw::B(encode(&Msg(vec![
        (1, text("axis")),
        (3, Raw::V(1)),
        (20, Raw::V(1)),
    ])));
    let sp_node = node("Split", "sp0", &["x"], &["a", "b"], vec![bad_attr]);
    let bad_g = encode(&Msg(vec![
        (1, sp_node),
        (2, text("bad_attr_g")),
        (11, value_info("x", INT8, &[1, 2])),
        (12, value_info("a", INT8, &[1, 1])),
    ]));
    let bad_m = encode(&Msg(vec![(1, Raw::V(8)), (7, Raw::B(bad_g)), (8, op1)]));
    let err_attr = silicon::import(&bad_m, SiliconOptions::new(8))
        .expect_err("mismatched AttributeProto.type on Split axis must fail closed")
        .to_string();
    assert!(
        err_attr.contains("axis"),
        "expected Split axis attribute error, got: {err_attr}"
    );
}
