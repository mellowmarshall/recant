#![doc = "ONNX protobuf graph parser for pure-register quantized ReLU self-attention blocks."]

use crate::ImportError;
use crate::graph::QParams;
use crate::linear::{match_qdq_linear, match_qlinear_matmul};
use crate::parse_attention_qdq::{
    ValKind, check_all_used, check_q_match, enter_input, exit_output, require_int8, to_float,
};
use crate::parse_revnet::check_concat;
use crate::proto::{Dim, Model, Value};
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::silicon_attn::SiliconRevAttention;
use crate::silicon_attn_core::{match_wo_with_optional_shift, parse_core_head};
use crate::silicon_attn_heads::{
    HeadLayout, follows, parse_branch, permutation, read_op, reshape_tensor,
};
use crate::silicon_eval::layer_relu;
use crate::silicon_scale::{exact_f32_div, exact_pow2_shift, is_exact_f32_pow2, parse_float_shift};
use crate::tensor::{FLOAT, INT8, INT32, MAX_ELEMENTS};
use crate::wellformed::{OpSpec, check_nodes, check_opset, default_opset};

pub(crate) const SILICON_ATTN_OPS: &[OpSpec] = &[
    ("QuantizeLinear", 2, 3, 1, 1),
    ("DequantizeLinear", 2, 3, 1, 1),
    ("Gemm", 2, 3, 1, 1),
    ("MatMul", 2, 2, 1, 1),
    ("QLinearMatMul", 8, 8, 1, 1),
    ("Add", 2, 2, 1, 1),
    ("Relu", 1, 1, 1, 1),
    ("Reshape", 2, 2, 1, 1),
    ("Split", 1, 2, 1, 16),
    ("Concat", 1, 16, 1, 1),
    ("Transpose", 1, 1, 1, 1),
    ("Mul", 2, 2, 1, 1),
    ("Div", 2, 2, 1, 1),
    ("Where", 3, 3, 1, 1),
    ("Floor", 1, 1, 1, 1),
];

pub(crate) fn attn_value_shape(
    v: &Value,
    allow_int8: bool,
    allow_int32: bool,
) -> Result<(usize, usize, usize, i32), ImportError> {
    let ok_elem =
        v.elem == FLOAT || (allow_int8 && v.elem == INT8) || (allow_int32 && v.elem == INT32);
    let Some(dims) = v.shape.as_ref().filter(|_| ok_elem) else {
        return Err(ImportError::IoShape {
            value: v.name.clone(),
            why: "unsupported tensor element type or missing shape",
        });
    };
    let fixed = |d: &Dim| match d {
        Dim::Fixed(x) if *x > 0 => usize::try_from(*x).ok(),
        _ => None,
    };
    let ok_batch = |d: &Dim| matches!(d, Dim::Fixed(1) | Dim::Symbolic(_));
    let (rank, seq_len, width) = match dims.as_slice() {
        [s, w] => (
            2,
            fixed(s).ok_or_else(|| ImportError::IoShape {
                value: v.name.clone(),
                why: "rank-2 sequence length must be fixed and positive",
            })?,
            fixed(w).ok_or_else(|| ImportError::IoShape {
                value: v.name.clone(),
                why: "width must be fixed and positive",
            })?,
        ),
        [b, s, w] if ok_batch(b) => (
            3,
            fixed(s).ok_or_else(|| ImportError::IoShape {
                value: v.name.clone(),
                why: "sequence length must be fixed and positive",
            })?,
            fixed(w).ok_or_else(|| ImportError::IoShape {
                value: v.name.clone(),
                why: "width must be fixed and positive",
            })?,
        ),
        _ => {
            return Err(ImportError::IoShape {
                value: v.name.clone(),
                why: "expected [S, W] or [1, S, W] shape",
            });
        }
    };
    let _ = seq_len
        .checked_mul(width)
        .filter(|&t| t > 0 && t <= MAX_ELEMENTS)
        .ok_or_else(|| ImportError::IoShape {
            value: v.name.clone(),
            why: "tensor element count exceeds limit",
        })?;
    Ok((rank, seq_len, width, v.elem))
}

pub(crate) fn parse_attn_subblock<'g>(
    mt: &mut Matcher<'g>,
    x_q: &'g str,
    x_kind: ValKind,
    (opset, rank, s, d_in): (i64, usize, usize, usize),
    stop_at: Option<&str>,
) -> Result<(SiliconRevAttention, &'g str, ValKind), ImportError> {
    let mut xp = require_int8(x_q, x_kind)?;
    let (branch_src, shared_float) = if follows(mt, x_q, "DequantizeLinear") {
        let (f, q) = to_float(mt, x_q, x_kind)?;
        (f, Some(q))
    } else {
        (x_q, None)
    };
    let mut uses_float_path = shared_float.is_some();
    let mut float_scales_exact_pow2 = shared_float.is_none_or(|q| is_exact_f32_pow2(q.scale))
        && xp.is_none_or(|q| is_exact_f32_pow2(q.scale));
    let readers = mt.live(branch_src);
    if readers.len() != 3 {
        return refuse(format!(
            "ReLU self-attention input {branch_src:?} must have 3 projections (Q, K, V), found {}",
            readers.len()
        ));
    }
    for &r in &readers {
        if mt.g.nodes[r].inputs[0] != branch_src || mt.used[r] {
            return refuse("attention projection must read activation at input 0".into());
        }
        mt.defer(branch_src, r);
    }
    let mut raw = Vec::with_capacity(3);
    for r in readers {
        let n = &mt.g.nodes[r];
        mt.used[r] = true;
        let (proj, in_scale) = if let Some(q) = shared_float {
            (match_qdq_linear(mt, n, q, rank, s, d_in)?, q.scale)
        } else {
            match n.op.as_str() {
                "QLinearMatMul" => {
                    let a = match xp {
                        Some(q) => q,
                        None => *xp.insert(mt.qdq_at(n, 1)?),
                    };
                    (match_qlinear_matmul(mt, n, a, s, d_in)?, a.scale)
                }
                "DequantizeLinear" => {
                    uses_float_path = true;
                    let q = mt.qdq(n)?;
                    check_q_match(n, q, xp, "input")?;
                    xp = Some(q);
                    let mm = mt.sole(output(n)?)?;
                    (match_qdq_linear(mt, mm, q, rank, s, d_in)?, q.scale)
                }
                _ => return refuse(format!("{} is not a Q/K/V projection", label(n))),
            }
        };
        if layer_relu(proj.0.requant)? {
            return refuse("Q/K/V projections cannot fuse ReLU".into());
        }
        float_scales_exact_pow2 = float_scales_exact_pow2
            && is_exact_f32_pow2(in_scale)
            && is_exact_f32_pow2(proj.2.scale)
            && exact_f32_div(proj.2.scale, in_scale).is_some();
        raw.push(proj);
    }

    let mut branches = Vec::with_capacity(3);
    for p in raw {
        let b = parse_branch(mt, &p, (opset, rank, s))?;
        branches.push((b, p));
    }
    branches.sort_by_key(|b| b.0.role);
    let Ok([(q_b, (wq, _, _)), (k_b, (wk, _, _)), (v_b, (wv, _, _))]) =
        <[_; 3]>::try_from(branches)
    else {
        return refuse("expected three attention projections".into());
    };
    if [q_b.role, k_b.role, v_b.role] != [0, 1, 2]
        || q_b.layout != k_b.layout
        || k_b.layout != v_b.layout
    {
        return refuse("incompatible Q, K, V attention branches or head layouts".into());
    }
    if wq.n != wk.n {
        return refuse(format!(
            "Q projection width {} differs from K projection width {}",
            wq.n, wk.n
        ));
    }
    let (d_qk, d_v, num_heads) = (wq.n, wv.n, q_b.layout.heads());
    let score_rank = rank + usize::from(matches!(q_b.layout, HeadLayout::Batched(_)));
    let h_batch = if matches!(q_b.layout, HeadLayout::Batched(_)) {
        num_heads
    } else {
        1
    };

    let mut cores = Vec::with_capacity(q_b.values.len());
    for i in 0..q_b.values.len() {
        cores.push(parse_core_head(
            mt,
            q_b.values[i],
            k_b.values[i],
            v_b.values[i],
            (s, score_rank, h_batch),
        )?);
    }
    let first = &cores[0];
    for c in cores.iter().skip(1) {
        if c.causal != first.causal
            || c.score_shift != first.score_shift
            || c.score_shift_exact_floor != first.score_shift_exact_floor
            || c.scores_quantized_i8 != first.scores_quantized_i8
            || c.score_quant_zp != first.score_quant_zp
            || c.ctx_quantized != first.ctx_quantized
            || c.ctx_zp != first.ctx_zp
            || c.ctx_raw_scale.to_bits() != first.ctx_raw_scale.to_bits()
        {
            return refuse("split attention heads disagree on mask, shift, or quantization".into());
        }
    }
    let (causal, score_shift, score_shift_exact_floor, scores_quantized_i8, score_quant_zp) = (
        first.causal,
        first.score_shift,
        first.score_shift_exact_floor,
        first.scores_quantized_i8,
        first.score_quant_zp,
    );
    for c in &cores {
        float_scales_exact_pow2 = float_scales_exact_pow2 && c.exact_pow2_scales;
        uses_float_path = uses_float_path || c.uses_float;
    }
    let ctx_raw_scale = first.ctx_raw_scale;
    let mut ctx_quantized = first.ctx_quantized;
    let mut ctx_zp = first.ctx_zp;

    let (mut ctx_v, mut ctx_kind) = match q_b.layout {
        HeadLayout::Single => (cores[0].ctx_v, cores[0].ctx_kind),
        HeadLayout::Batched(h) => {
            let tr = read_op(mt, cores[0].ctx_v, "Transpose")?;
            let want_perm: &[i64] = if rank == 3 { &[0, 2, 1, 3] } else { &[1, 0, 2] };
            if !permutation(tr, want_perm) {
                return Err(attr(tr, "perm", "expected inverse head Transpose"));
            }
            let in_dims: &[usize] = if rank == 3 {
                &[1, s, h, d_v / h]
            } else {
                &[s, h, d_v / h]
            };
            let (joined, shape) = reshape_tensor(mt, output(tr)?, in_dims, rank)?;
            let want_shape: &[usize] = if rank == 3 { &[1, s, d_v] } else { &[s, d_v] };
            if shape != want_shape {
                return refuse("invalid rejoined attention context shape".into());
            }
            (joined, cores[0].ctx_kind)
        }
        HeadLayout::Split(_) => {
            let ctx_vals: Vec<&str> = cores.iter().map(|c| c.ctx_v).collect();
            let cat = read_op(mt, ctx_vals[0], "Concat")?;
            check_concat(cat, rank)?;
            if cat.inputs != ctx_vals {
                return refuse("split attention heads must Concat in order".into());
            }
            (output(cat)?, cores[0].ctx_kind)
        }
    };

    let mut ctx_shift = 0u8;
    let mut ctx_shift_exact_floor = true;
    if matches!(ctx_kind, ValKind::Float(_)) {
        uses_float_path = true;
        let fs = parse_float_shift(mt, ctx_v, ctx_raw_scale)?;
        ctx_v = fs.val;
        float_scales_exact_pow2 = float_scales_exact_pow2 && fs.exact_pow2;
        if let Some((sh, fl)) = fs.floored {
            ctx_shift = sh;
            ctx_shift_exact_floor = fl;
        }
        if follows(mt, ctx_v, "QuantizeLinear") {
            let qn = mt.sole(ctx_v)?;
            let qp = mt.qdq(qn)?;
            if fs.floored.is_some() {
                if qp.scale.to_bits() != 1.0f32.to_bits() {
                    return refuse("QuantizeLinear after context Floor requires scale 1.0".into());
                }
            } else {
                let ratio = f64::from(qp.scale) / fs.eff_scale;
                ctx_shift = exact_pow2_shift(ratio).ok_or_else(|| {
                    ImportError::Graph(format!(
                        "{}: attention context requant scale ratio {ratio} is not an exact power of two",
                        label(qn)
                    ))
                })?;
                ctx_shift_exact_floor = ctx_shift == 0;
                float_scales_exact_pow2 = float_scales_exact_pow2
                    && exact_f32_div(qp.scale, fs.eff_scale as f32).is_some();
            }
            float_scales_exact_pow2 = float_scales_exact_pow2 && is_exact_f32_pow2(qp.scale);
            ctx_quantized = true;
            ctx_zp = qp.zero;
            ctx_v = output(qn)?;
            ctx_kind = ValKind::Int8(Some(qp));
        } else {
            if fs.floored.is_none() && (fs.eff_scale - f64::from(ctx_raw_scale)).abs() > 0.0 {
                return refuse(
                    "float context Div/Mul without Floor or QuantizeLinear is not an exact shift"
                        .into(),
                );
            }
            ctx_kind = ValKind::Float(Some(QParams {
                scale: fs.eff_scale as f32,
                zero: 0,
            }));
        }
    }

    let at_stop =
        stop_at.is_some_and(|st| ctx_v == st) || (stop_at.is_none() && mt.live(ctx_v).is_empty());
    let (wo, mut out_v, mut out_kind, out_shift, out_shift_exact_floor) = if at_stop {
        (None, ctx_v, ctx_kind, 0u8, true)
    } else if matches!(ctx_kind, ValKind::Int8(_)) && follows(mt, ctx_v, "QLinearMatMul") {
        let n = mt.sole(ctx_v)?;
        let exp = require_int8(ctx_v, ctx_kind)?;
        let q = exp.unwrap_or(mt.qdq_at(n, 1)?);
        let (lo, ov, oq) = match_qlinear_matmul(mt, n, q, s, d_v)?;
        float_scales_exact_pow2 = float_scales_exact_pow2
            && is_exact_f32_pow2(q.scale)
            && is_exact_f32_pow2(oq.scale)
            && exact_f32_div(oq.scale, q.scale).is_some();
        (Some(lo), ov, ValKind::Int8(Some(oq)), 0, true)
    } else if matches!(ctx_kind, ValKind::Int8(_)) && follows(mt, ctx_v, "DequantizeLinear") {
        uses_float_path = true;
        let (f, dq_q) = to_float(mt, ctx_v, ctx_kind)?;
        float_scales_exact_pow2 = float_scales_exact_pow2 && is_exact_f32_pow2(dq_q.scale);
        if stop_at.is_some_and(|st| f == st) || (stop_at.is_none() && mt.live(f).is_empty()) {
            (None, f, ValKind::Float(Some(dq_q)), 0, true)
        } else {
            let mm = mt.sole(f)?;
            let wm = match_wo_with_optional_shift(mt, mm, dq_q, (rank, s, d_v))?;
            float_scales_exact_pow2 = float_scales_exact_pow2 && wm.exact_pow2_scales;
            (
                Some(wm.layer),
                wm.out_v,
                ValKind::Int8(Some(wm.out_q)),
                wm.out_shift,
                wm.exact_floor,
            )
        }
    } else {
        (None, ctx_v, ctx_kind, 0, true)
    };
    if let Some(st) = stop_at
        && out_v != st
        && matches!(out_kind, ValKind::Int8(_))
        && follows(mt, out_v, "DequantizeLinear")
    {
        uses_float_path = true;
        let (f, dq_q) = to_float(mt, out_v, out_kind)?;
        float_scales_exact_pow2 = float_scales_exact_pow2 && is_exact_f32_pow2(dq_q.scale);
        out_v = f;
        out_kind = ValKind::Float(Some(dq_q));
    }

    let attn = SiliconRevAttention {
        seq_len: s,
        d_in,
        d_qk,
        d_v,
        num_heads,
        causal,
        score_shift,
        score_shift_exact_floor,
        scores_quantized_i8,
        score_quant_zp,
        ctx_shift,
        ctx_shift_exact_floor,
        ctx_quantized,
        ctx_zp,
        out_shift,
        out_shift_exact_floor,
        float_scales_exact_pow2,
        uses_float_path,
        wq,
        wk,
        wv,
        wo,
    };
    Ok((attn, out_v, out_kind))
}

pub(crate) fn parse_rev_attention(model: &Model) -> Result<SiliconRevAttention, ImportError> {
    check_opset(model)?;
    let opset = default_opset(model);
    let g = &model.graph;
    check_nodes(g, SILICON_ATTN_OPS)?;
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse("expected 1 input and 1 output for ReLU self-attention".into());
    };
    let (rank, s, d_in, in_elem) = attn_value_shape(x, true, false)?;
    let (out_rank, out_s, out_d, out_elem) = attn_value_shape(out, true, false)?;
    if out_rank != rank || out_s != s {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "output rank or sequence length differs from input",
        });
    }
    let mut mt = Matcher::new(g);
    let (x_q, x_kind) = enter_input(&mut mt, &x.name, in_elem)?;
    let (attn, out_v, out_kind) =
        parse_attn_subblock(&mut mt, x_q, x_kind, (opset, rank, s, d_in), None)?;
    if attn.d_out() != out_d {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "self-attention output width mismatch",
        });
    }
    exit_output(&mut mt, out_v, out_kind, &out.name, out_elem)?;
    check_all_used(&mt)?;
    Ok(attn)
}
