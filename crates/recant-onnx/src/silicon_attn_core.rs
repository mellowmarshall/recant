#![doc = "Core per-head ReLU attention (`Q*K^T -> mask -> ReLU -> shift -> A*V`) and optional `Wo` matchers."]

use crate::ImportError;
use crate::graph::QParams;
use crate::linear::{LinearLayer, LinearRequant, check_no_attrs};
use crate::parse_attention_qdq::{ValKind, check_q_match, ensure_float, require_int8, to_float};
use crate::proto::Node;
use crate::qparams::{Matcher, attr, bias_dense, label, output, refuse, weights};
use crate::silicon_attn_heads::{follows, read_op, try_causal_mask};
use crate::silicon_scale::{
    exact_f32_div, exact_f32_mul, exact_pow2_shift, is_exact_f32_pow2, parse_float_shift,
};
use crate::tensor::{INT8, INT32};

pub(crate) struct CoreResult<'g> {
    pub(crate) ctx_v: &'g str,
    pub(crate) ctx_kind: ValKind,
    pub(crate) ctx_raw_scale: f32,
    pub(crate) causal: bool,
    pub(crate) score_shift: u8,
    pub(crate) score_shift_exact_floor: bool,
    pub(crate) scores_quantized_i8: bool,
    pub(crate) score_quant_zp: Option<i32>,
    pub(crate) ctx_quantized: bool,
    pub(crate) ctx_zp: i32,
    pub(crate) exact_pow2_scales: bool,
    pub(crate) uses_float: bool,
}

pub(crate) fn parse_core_head<'g>(
    mt: &mut Matcher<'g>,
    (q_v, q_kind): (&'g str, ValKind),
    (k_v, k_kind): (&'g str, ValKind),
    (v_v, v_kind): (&'g str, ValKind),
    (s, score_rank, h_batch): (usize, usize, usize),
) -> Result<CoreResult<'g>, ImportError> {
    let qk_mm = mt.sole(q_v)?;
    check_no_attrs(qk_mm)?;
    let (mut cur, is_float, cur_scale, scores_quantized_i8, mut exact_pow2_scales, mut uses_float) =
        match qk_mm.op.as_str() {
            "MatMul" => {
                let (q_f, qp) = ensure_float(mt, q_v, q_kind)?;
                let (k_f, kp) = ensure_float(mt, k_v, k_kind)?;
                if qk_mm.inputs.as_slice() != [q_f, k_f] {
                    return refuse(format!("{} must multiply Q and K^T", label(qk_mm)));
                }
                let ok_sc = exact_f32_mul(qp.scale, kp.scale).is_some();
                (
                    output(qk_mm)?,
                    true,
                    qp.scale * kp.scale,
                    false,
                    ok_sc,
                    true,
                )
            }
            "QLinearMatMul" => {
                let q_exp = require_int8(q_v, q_kind)?;
                let k_exp = require_int8(k_v, k_kind)?;
                let (qa, qb, qy) = (
                    mt.qdq_at(qk_mm, 1)?,
                    mt.qdq_at(qk_mm, 4)?,
                    mt.qdq_at(qk_mm, 6)?,
                );
                check_q_match(qk_mm, qa, q_exp, "Q")?;
                check_q_match(qk_mm, qb, k_exp, "K")?;
                if qk_mm.inputs[0] != q_v || qk_mm.inputs[3] != k_v {
                    return refuse(format!("{} must multiply Q and K^T", label(qk_mm)));
                }
                if qy.zero != 0 || qy.scale.to_bits() != (qa.scale * qb.scale).to_bits() {
                    return refuse(format!(
                        "{}: QLinearMatMul Q*K^T requires zero_point=0 and unit scale s_q*s_k",
                        label(qk_mm)
                    ));
                }
                let ok_sc = exact_f32_mul(qa.scale, qb.scale).is_some();
                let out = output(qk_mm)?;
                if follows(mt, out, "DequantizeLinear") {
                    let (f, fq) = to_float(mt, out, ValKind::Int8(Some(qy)))?;
                    (
                        f,
                        true,
                        fq.scale,
                        true,
                        ok_sc && is_exact_f32_pow2(fq.scale),
                        true,
                    )
                } else {
                    (out, false, qy.scale, true, ok_sc, false)
                }
            }
            _ => {
                return refuse(format!(
                    "expected MatMul or QLinearMatMul for Q*K^T, got {}",
                    label(qk_mm)
                ));
            }
        };

    let mut causal = false;
    if let Some(masked) = try_causal_mask(mt, cur, is_float, s, score_rank, h_batch)? {
        cur = masked;
        causal = true;
    }
    let relu = read_op(mt, cur, "Relu")?;
    check_no_attrs(relu)?;
    cur = output(relu)?;
    if let Some(masked) = try_causal_mask(mt, cur, is_float, s, score_rank, h_batch)? {
        if causal {
            return refuse("duplicate causal mask before and after Relu".into());
        }
        cur = masked;
        causal = true;
    }

    let (attn_v, attn_kind, score_shift, score_shift_exact_floor, score_quant_zp, attn_scale) =
        if !is_float {
            let mut shift = 0u8;
            if follows(mt, cur, "Div") {
                let div = read_op(mt, cur, "Div")?;
                check_no_attrs(div)?;
                let dt = mt.init(&div.inputs[1])?;
                if dt.dtype != INT8 || (!dt.dims.is_empty() && dt.dims != [1]) {
                    return refuse(format!(
                        "{}: INT8 score Div requires scalar INT8 power-of-two divisor",
                        label(div)
                    ));
                }
                let ints = dt.ints()?;
                let &[dv] = ints.as_slice() else {
                    return refuse("scalar INT8 divisor expected".into());
                };
                if dv <= 0 || !(dv as u64).is_power_of_two() {
                    return refuse(format!(
                        "{}: INT8 score divisor {dv} is not a positive power of two",
                        label(div)
                    ));
                }
                shift = (dv as u64).trailing_zeros() as u8;
                cur = output(div)?;
            }
            if follows(mt, cur, "DequantizeLinear") {
                let dq = mt.sole(cur)?;
                let dq_q = mt.qdq(dq)?;
                if dq_q.zero != 0 {
                    return refuse("INT8 score DequantizeLinear requires zero_point 0".into());
                }
                exact_pow2_scales = exact_pow2_scales && is_exact_f32_pow2(dq_q.scale);
                uses_float = true;
                (
                    output(dq)?,
                    ValKind::Float(Some(dq_q)),
                    shift,
                    true,
                    Some(0),
                    dq_q.scale,
                )
            } else {
                (cur, ValKind::Int8(None), shift, true, Some(0), cur_scale)
            }
        } else {
            let orig_scale = cur_scale;
            let fs = parse_float_shift(mt, cur, orig_scale)?;
            cur = fs.val;
            exact_pow2_scales = exact_pow2_scales && fs.exact_pow2;
            let mut shift = fs.floored.map_or(0, |p| p.0);
            let mut exact_fl = fs.floored.is_some();
            let mut s_a = fs.eff_scale as f32;
            let mut s_zp = None;
            if follows(mt, cur, "QuantizeLinear") {
                let qn = mt.sole(cur)?;
                let qp = mt.qdq(qn)?;
                if fs.floored.is_some() {
                    if qp.scale.to_bits() != 1.0f32.to_bits() {
                        return refuse(format!(
                            "{}: QuantizeLinear after Floor must have unit scale 1.0, got {}",
                            label(qn),
                            qp.scale
                        ));
                    }
                } else {
                    let ratio = f64::from(qp.scale) / fs.eff_scale;
                    shift = exact_pow2_shift(ratio).ok_or_else(|| {
                        ImportError::Graph(format!(
                            "{}: attention score scale ratio {ratio} is not an exact power of two",
                            label(qn)
                        ))
                    })?;
                    exact_fl = shift == 0;
                    exact_pow2_scales =
                        exact_pow2_scales && exact_f32_div(qp.scale, fs.eff_scale as f32).is_some();
                }
                exact_pow2_scales = exact_pow2_scales && is_exact_f32_pow2(qp.scale);
                s_zp = Some(qp.zero);
                s_a = qp.scale;
                let aq = output(qn)?;
                if follows(mt, aq, "DequantizeLinear") {
                    let (af, dq) = to_float(mt, aq, ValKind::Int8(Some(qp)))?;
                    exact_pow2_scales = exact_pow2_scales && is_exact_f32_pow2(dq.scale);
                    (af, ValKind::Float(Some(dq)), shift, exact_fl, s_zp, s_a)
                } else {
                    (aq, ValKind::Int8(Some(qp)), shift, exact_fl, s_zp, s_a)
                }
            } else {
                if fs.floored.is_none() && (fs.eff_scale - f64::from(orig_scale)).abs() > 0.0 {
                    return refuse(
                        "float score Div/Mul without Floor or QuantizeLinear is not an integer right-shift"
                            .into(),
                    );
                }
                exact_fl = true;
                (cur, ValKind::Float(None), shift, exact_fl, s_zp, s_a)
            }
        };

    let av_mm = mt.sole(attn_v)?;
    check_no_attrs(av_mm)?;
    match av_mm.op.as_str() {
        "MatMul" => {
            if !matches!(attn_kind, ValKind::Float(_)) {
                return refuse(format!(
                    "{}: float MatMul requires float attention weights",
                    label(av_mm)
                ));
            }
            let (v_f, vp) = ensure_float(mt, v_v, v_kind)?;
            if av_mm.inputs.as_slice() != [attn_v, v_f] {
                return refuse(format!("{} must multiply attn and V", label(av_mm)));
            }
            exact_pow2_scales = exact_pow2_scales && exact_f32_mul(attn_scale, vp.scale).is_some();
            uses_float = true;
            Ok(CoreResult {
                ctx_v: output(av_mm)?,
                ctx_kind: ValKind::Float(None),
                ctx_raw_scale: attn_scale * vp.scale,
                causal,
                score_shift,
                score_shift_exact_floor,
                scores_quantized_i8,
                score_quant_zp,
                ctx_quantized: false,
                ctx_zp: 0,
                exact_pow2_scales,
                uses_float,
            })
        }
        "QLinearMatMul" => {
            let a_exp = require_int8(attn_v, attn_kind)?;
            let v_exp = require_int8(v_v, v_kind)?;
            let (qa, qb, qy) = (
                mt.qdq_at(av_mm, 1)?,
                mt.qdq_at(av_mm, 4)?,
                mt.qdq_at(av_mm, 6)?,
            );
            check_q_match(av_mm, qa, a_exp, "attn")?;
            check_q_match(av_mm, qb, v_exp, "V")?;
            if let Some(zp) = score_quant_zp
                && qa.zero != zp
            {
                return refuse(format!(
                    "{}: QLinearMatMul attn zero_point {} != {zp}",
                    label(av_mm),
                    qa.zero
                ));
            }
            if av_mm.inputs[0] != attn_v || av_mm.inputs[3] != v_v {
                return refuse(format!("{} must multiply attn and V", label(av_mm)));
            }
            if qy.scale.to_bits() != (qa.scale * qb.scale).to_bits() {
                return refuse(format!(
                    "{}: QLinearMatMul A*V requires unit requant scale s_a*s_v == s_ctx",
                    label(av_mm)
                ));
            }
            exact_pow2_scales = exact_pow2_scales && exact_f32_mul(qa.scale, qb.scale).is_some();
            Ok(CoreResult {
                ctx_v: output(av_mm)?,
                ctx_kind: ValKind::Int8(Some(qy)),
                ctx_raw_scale: qy.scale,
                causal,
                score_shift,
                score_shift_exact_floor,
                scores_quantized_i8,
                score_quant_zp,
                ctx_quantized: true,
                ctx_zp: qy.zero,
                exact_pow2_scales,
                uses_float,
            })
        }
        _ => refuse(format!(
            "expected MatMul or QLinearMatMul for A*V, got {}",
            label(av_mm)
        )),
    }
}

pub(crate) struct WoMatch<'g> {
    pub(crate) layer: LinearLayer,
    pub(crate) out_v: &'g str,
    pub(crate) out_q: QParams,
    pub(crate) out_shift: u8,
    pub(crate) exact_floor: bool,
    pub(crate) exact_pow2_scales: bool,
}

pub(crate) fn match_wo_with_optional_shift<'g>(
    mt: &mut Matcher<'g>,
    n: &'g Node,
    a: QParams,
    (rank, s, d_v): (usize, usize, usize),
) -> Result<WoMatch<'g>, ImportError> {
    let (mut v, rows, out_n, k, w_q, b) = match n.op.as_str() {
        "Gemm" => {
            if rank != 2 {
                return refuse(format!("{} requires rank-2 input", label(n)));
            }
            let has_b = n.inputs.get(2).is_some_and(|s| !s.is_empty());
            for at in &n.attrs {
                let ok = match at.name.as_str() {
                    "alpha" => at.f == Some(1.0),
                    "beta" => {
                        has_b && at.f == Some(1.0) || !has_b && at.f.is_some_and(f32::is_finite)
                    }
                    "transA" => at.i == Some(0),
                    "transB" => matches!(at.i, Some(0 | 1)),
                    _ => false,
                };
                if !ok {
                    return Err(attr(n, &at.name, "only alpha = beta = 1, transA = 0"));
                }
            }
            let tb = n
                .attrs
                .iter()
                .any(|at| at.name == "transB" && at.i == Some(1));
            let w = mt.constant(mt.arg(n, 1)?, INT8)?;
            let (rows, out_n, k) = weights(&w.0, tb)?;
            let b = match n.inputs.get(2).filter(|s| !s.is_empty()) {
                Some(bn) => {
                    let (t, bs, bz) = mt.constant(bn, INT32)?;
                    if bz != 0 || bs.to_bits() != (a.scale * w.1).to_bits() {
                        return refuse(format!("Wo bias {:?} has mismatched scale/zp", t.name));
                    }
                    Some(t)
                }
                None => None,
            };
            (
                output(n)?,
                rows,
                out_n,
                k,
                QParams {
                    scale: w.1,
                    zero: w.2,
                },
                b,
            )
        }
        "MatMul" => {
            check_no_attrs(n)?;
            let w = mt.constant(mt.arg(n, 1)?, INT8)?;
            let (rows, out_n, k) = weights(&w.0, false)?;
            let mut out = output(n)?;
            let mut b = None;
            if follows(mt, out, "Add") {
                let add = mt.sole(out)?;
                check_no_attrs(add)?;
                let other = add
                    .inputs
                    .iter()
                    .find(|inp| inp.as_str() != out)
                    .cloned()
                    .unwrap_or_default();
                let (t, bs, bz) = mt.constant(&other, INT32)?;
                if bz != 0 || bs.to_bits() != (a.scale * w.1).to_bits() {
                    return refuse(format!("Wo bias {:?} has mismatched scale/zp", t.name));
                }
                b = Some(t);
                out = output(add)?;
            }
            (
                out,
                rows,
                out_n,
                k,
                QParams {
                    scale: w.1,
                    zero: w.2,
                },
                b,
            )
        }
        _ => return refuse(format!("{} is not Gemm or MatMul for Wo", label(n))),
    };
    if k != d_v {
        return refuse(format!("{} takes {k} values, given {d_v}", label(n)));
    }
    let bias_vec = match b {
        Some(t) => bias_dense(&t, out_n)?,
        None => vec![0; out_n],
    };
    let raw_scale = a.scale * w_q.scale;
    let fs = parse_float_shift(mt, v, raw_scale)?;
    v = fs.val;
    let mut exact_pow2_scales = exact_f32_mul(a.scale, w_q.scale).is_some() && fs.exact_pow2;
    let q = read_op(mt, v, "QuantizeLinear")?;
    let y = mt.qdq(q)?;
    let (out_shift, exact_fl) = if let Some((sh, fl)) = fs.floored {
        if y.scale.to_bits() != 1.0f32.to_bits() {
            return refuse(format!(
                "{}: QuantizeLinear after Wo Floor requires scale 1.0",
                label(q)
            ));
        }
        (sh, fl)
    } else {
        let ratio = f64::from(y.scale) / fs.eff_scale;
        let sh = exact_pow2_shift(ratio).ok_or_else(|| {
            ImportError::Graph(format!(
                "{}: Wo requant scale ratio {ratio} is not an exact power of two",
                label(q)
            ))
        })?;
        exact_pow2_scales =
            exact_pow2_scales && exact_f32_div(y.scale, fs.eff_scale as f32).is_some();
        (sh, sh == 0)
    };
    exact_pow2_scales = exact_pow2_scales && is_exact_f32_pow2(y.scale);
    let layer = LinearLayer {
        w: rows,
        n: out_n,
        k,
        tokens: s,
        bias: bias_vec,
        za: a.zero,
        zw: w_q.zero,
        zy: y.zero,
        requant: LinearRequant::StepTable {
            s_f32: 1.0,
            relu: false,
        },
    };
    Ok(WoMatch {
        layer,
        out_v: output(q)?,
        out_q: y,
        out_shift,
        exact_floor: exact_fl,
        exact_pow2_scales,
    })
}
