#![doc = "ONNX protobuf graph parser for quantized scaled dot-product and self-attention blocks."]

use crate::ImportError;
use crate::attention::{AttnConfig, AttnSpec, ScaleSpec, SelfAttnBlock, softmax_lut};
use crate::graph::QParams;
use crate::linear::{LinearLayer, check_no_attrs, match_qdq_linear, match_qlinear_matmul};
use crate::parse_attention_qdq::{
    ValKind, check_all_used, check_q_match, check_softmax, check_transpose, ensure_float,
    enter_input, exit_output, require_int8, scalar_factor, to_float,
};
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, label, output, refuse};
use crate::wellformed::{OpSpec, check_nodes, check_opset, value_shape};

pub(crate) const ATTN_OPS: &[OpSpec] = &[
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
    ("Softmax", 1, 1, 1, 1),
];

fn advance_transpose<'g>(
    mt: &mut Matcher<'g>,
    k_v: &'g str,
    k_kind: ValKind,
    rank: usize,
) -> Result<(&'g str, ValKind), ImportError> {
    let (tr_in, tr_kind) = match mt.live(k_v).as_slice() {
        [idx] if mt.g.nodes[*idx].op == "DequantizeLinear" => {
            let (f, q) = to_float(mt, k_v, k_kind)?;
            (f, ValKind::Float(Some(q)))
        }
        _ => (k_v, k_kind),
    };
    let tr = mt.sole(tr_in)?;
    if tr.op != "Transpose" {
        return refuse(format!("expected Transpose on K, got {}", label(tr)));
    }
    check_transpose(tr, rank)?;
    Ok((output(tr)?, tr_kind))
}

fn parse_core_attn<'g>(
    mt: &mut Matcher<'g>,
    (q_v, q_kind): (&'g str, ValKind),
    (k_v, k_kind): (&'g str, ValKind),
    (v_v, v_kind): (&'g str, ValKind),
    dims: (usize, usize, usize),
    rank: usize,
) -> Result<(AttnConfig, &'g str, ValKind), ImportError> {
    let (seq_len, d_k, d_v) = dims;
    let (kt_v, kt_kind) = advance_transpose(mt, k_v, k_kind, rank)?;
    let q_first = match mt.live(q_v).as_slice() {
        [idx] if mt.g.nodes[*idx].op == "DequantizeLinear" => {
            let (f, q) = to_float(mt, q_v, q_kind)?;
            (f, ValKind::Float(Some(q)))
        }
        _ => (q_v, q_kind),
    };
    let qk_mm = mt.sole(q_first.0)?;
    check_no_attrs(qk_mm)?;
    let (cur, eff_base, zq, zk) = match qk_mm.op.as_str() {
        "MatMul" => {
            let (q_f, qp) = ensure_float(mt, q_first.0, q_first.1)?;
            let (kt_f, kp) = ensure_float(mt, kt_v, kt_kind)?;
            if qk_mm.inputs.as_slice() != [q_f, kt_f] {
                return refuse(format!("{} must multiply Q and K^T", label(qk_mm)));
            }
            (output(qk_mm)?, qp.scale * kp.scale, qp.zero, kp.zero)
        }
        "QLinearMatMul" => {
            let q_exp = require_int8(q_first.0, q_first.1)?;
            let k_exp = require_int8(kt_v, kt_kind)?;
            let (qa, qb, qy) = (
                mt.qdq_at(qk_mm, 1)?,
                mt.qdq_at(qk_mm, 4)?,
                mt.qdq_at(qk_mm, 6)?,
            );
            check_q_match(qk_mm, qa, q_exp, "Q")?;
            check_q_match(qk_mm, qb, k_exp, "K")?;
            if qk_mm.inputs[0] != q_first.0 || qk_mm.inputs[3] != kt_v {
                return refuse(format!("{} must multiply Q and K^T", label(qk_mm)));
            }
            let (out_f, _) = to_float(mt, output(qk_mm)?, ValKind::Int8(Some(qy)))?;
            (out_f, qa.scale * qb.scale, qa.zero, qb.zero)
        }
        _ => {
            return refuse(format!(
                "expected MatMul or QLinearMatMul for Q*K^T, got {}",
                label(qk_mm)
            ));
        }
    };
    let (sm_node, factor) = scaled_softmax(mt, cur, rank, false)?;
    let sm_out = output(sm_node)?;
    let (attn_v, attn_kind) = match mt.live(sm_out).as_slice() {
        [q_idx] if mt.g.nodes[*q_idx].op == "QuantizeLinear" => {
            let qn = mt.sole(sm_out)?;
            let qp_sm = mt.qdq(qn)?;
            let aq = output(qn)?;
            match mt.live(aq).as_slice() {
                [d_idx] if mt.g.nodes[*d_idx].op == "DequantizeLinear" => {
                    let (af, q) = to_float(mt, aq, ValKind::Int8(Some(qp_sm)))?;
                    (af, ValKind::Float(Some(q)))
                }
                _ => (aq, ValKind::Int8(Some(qp_sm))),
            }
        }
        _ => (sm_out, ValKind::Float(None)),
    };
    let av_mm = mt.sole(attn_v)?;
    check_no_attrs(av_mm)?;
    let (ctx_v, ctx_kind, zv) = match av_mm.op.as_str() {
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
            let out_f = output(av_mm)?;
            match mt.live(out_f).as_slice() {
                [q_idx] if mt.g.nodes[*q_idx].op == "QuantizeLinear" => {
                    let qn = mt.sole(out_f)?;
                    let qy = mt.qdq(qn)?;
                    if qy != vp {
                        return refuse(format!(
                            "{}: requantizing attn*V output ({qy:?} != V {vp:?}) is refused",
                            label(qn)
                        ));
                    }
                    (output(qn)?, ValKind::Int8(Some(qy)), vp.zero)
                }
                _ => (out_f, ValKind::Float(Some(vp)), vp.zero),
            }
        }
        "QLinearMatMul" => {
            let attn_exp = require_int8(attn_v, attn_kind)?;
            let v_exp = require_int8(v_v, v_kind)?;
            let (qa, qb, qy) = (
                mt.qdq_at(av_mm, 1)?,
                mt.qdq_at(av_mm, 4)?,
                mt.qdq_at(av_mm, 6)?,
            );
            check_q_match(av_mm, qa, attn_exp, "attn")?;
            check_q_match(av_mm, qb, v_exp, "V")?;
            if qy != qb {
                return refuse(format!(
                    "{}: requantizing attn*V output ({qy:?} != V {qb:?}) is refused",
                    label(av_mm)
                ));
            }
            if av_mm.inputs[0] != attn_v || av_mm.inputs[3] != v_v {
                return refuse(format!("{} must multiply attn and V", label(av_mm)));
            }
            (output(av_mm)?, ValKind::Int8(Some(qy)), qb.zero)
        }
        _ => {
            return refuse(format!(
                "expected MatMul or QLinearMatMul for attn*V, got {}",
                label(av_mm)
            ));
        }
    };
    let (scale, temp) = ScaleSpec::from_real(eff_base * factor)?;
    let cfg = AttnConfig {
        seq_len,
        d_k,
        d_v,
        zq,
        zk,
        zv,
        scale,
        lut: softmax_lut(temp),
    };
    Ok((cfg, ctx_v, ctx_kind))
}

pub(crate) fn scaled_softmax<'g>(
    mt: &mut Matcher<'g>,
    mut cur: &'g str,
    rank: usize,
    require_scale: bool,
) -> Result<(&'g Node, f32), ImportError> {
    let mut factor = 1.0f32;
    let next = mt.sole(cur)?;
    let sm_node = match next.op.as_str() {
        "Div" => {
            check_no_attrs(next)?;
            if next.inputs[0].as_str() != cur {
                return refuse(format!(
                    "{}: Div divisor must be input 1, not input 0",
                    label(next)
                ));
            }
            factor = 1.0 / scalar_factor(mt, &next.inputs[1])?;
            cur = output(next)?;
            mt.sole(cur)?
        }
        "Mul" => {
            check_no_attrs(next)?;
            let other = next
                .inputs
                .iter()
                .find(|s| s.as_str() != cur)
                .ok_or_else(|| ImportError::Graph(format!("{} missing scale", label(next))))?
                .clone();
            factor = scalar_factor(mt, &other)?;
            cur = output(next)?;
            mt.sole(cur)?
        }
        "Softmax" if !require_scale => next,
        _ => {
            return refuse(format!(
                "expected Mul, Div, or Softmax after Q*K^T, got {}",
                label(next)
            ));
        }
    };
    if sm_node.op != "Softmax" {
        return refuse(format!("expected Softmax, got {}", label(sm_node)));
    }
    check_softmax(sm_node, rank)?;
    Ok((sm_node, factor))
}

fn next_op_after<'g>(mt: &Matcher<'g>, val: &'g str) -> Option<&'g Node> {
    let idx = mt.live(val).into_iter().next()?;
    let n = &mt.g.nodes[idx];
    if n.op == "DequantizeLinear" {
        let ni = mt.live(output(n).ok()?).into_iter().next()?;
        return Some(&mt.g.nodes[ni]);
    }
    Some(n)
}

fn order_qkv<'g>(
    mt: &Matcher<'g>,
    branches: Vec<(LinearLayer, &'g str, QParams)>,
) -> Result<[(LinearLayer, &'g str, QParams); 3], ImportError> {
    let k_pos = branches
        .iter()
        .position(|(_, v, _)| next_op_after(mt, v).is_some_and(|n| n.op == "Transpose"))
        .ok_or_else(|| ImportError::Graph("no K projection feeds Transpose".into()))?;
    let tr = next_op_after(mt, branches[k_pos].1)
        .ok_or_else(|| ImportError::Graph("missing Transpose after K projection".into()))?;
    let qk_node = next_op_after(mt, output(tr)?);
    let q_pos = branches
        .iter()
        .enumerate()
        .position(|(i, (_, v, _))| {
            i != k_pos
                && qk_node.is_some()
                && next_op_after(mt, v).map(|n| n as *const Node)
                    == qk_node.map(|n| n as *const Node)
        })
        .ok_or_else(|| ImportError::Graph("no Q projection meets K^T".into()))?;
    let mut slots: [Option<(LinearLayer, &'g str, QParams)>; 3] = [None, None, None];
    for (i, item) in branches.into_iter().enumerate() {
        let dst = if i == q_pos {
            0
        } else if i == k_pos {
            1
        } else {
            2
        };
        slots[dst] = Some(item);
    }
    let [Some(q), Some(k), Some(v)] = slots else {
        return refuse("failed to classify Q, K, V projections".into());
    };
    Ok([q, k, v])
}

fn parse_proj_branch<'g>(
    mt: &mut Matcher<'g>,
    qp: &mut Option<QParams>,
    node_idx: usize,
    (rank, tokens, d_in): (usize, usize, usize),
    shared_float: Option<QParams>,
) -> Result<(LinearLayer, &'g str, QParams), ImportError> {
    let n = &mt.g.nodes[node_idx];
    mt.used[node_idx] = true;
    if let Some(q) = shared_float {
        return match_qdq_linear(mt, n, q, rank, tokens, d_in);
    }
    match n.op.as_str() {
        "QLinearMatMul" => {
            let a = match *qp {
                Some(q) => q,
                None => *qp.insert(mt.qdq_at(n, 1)?),
            };
            match_qlinear_matmul(mt, n, a, tokens, d_in)
        }
        "DequantizeLinear" => {
            let q = mt.qdq(n)?;
            check_q_match(n, q, *qp, "input")?;
            *qp = Some(q);
            let mm = mt.sole(output(n)?)?;
            match_qdq_linear(mt, mm, q, rank, tokens, d_in)
        }
        _ => refuse(format!("{} is not a Q/K/V projection", label(n))),
    }
}

pub(crate) type Projection<'g> = (LinearLayer, &'g str, QParams);

pub(crate) fn projections<'g>(
    mt: &mut Matcher<'g>,
    x_q: &'g str,
    x_kind: ValKind,
    (rank, seq_len, d_in): (usize, usize, usize),
) -> Result<Vec<Projection<'g>>, ImportError> {
    let mut xp = require_int8(x_q, x_kind)?;
    let (branch_src, shared_float) = match mt.live(x_q).as_slice() {
        [idx] if mt.g.nodes[*idx].op == "DequantizeLinear" => {
            let (f, q) = to_float(mt, x_q, x_kind)?;
            (f, Some(q))
        }
        _ => (x_q, None),
    };
    let readers = mt.live(branch_src);
    if readers.len() != 3 {
        return refuse(format!(
            "self-attention input {branch_src:?} must have 3 projections (Q, K, V), found {}",
            readers.len()
        ));
    }
    for &r in &readers {
        if mt.g.nodes[r].inputs[0] != branch_src || mt.used[r] {
            return refuse("projection must read the activation at input zero".into());
        }
        mt.defer(branch_src, r);
    }
    let mut raw = Vec::with_capacity(3);
    for r in readers {
        raw.push(parse_proj_branch(
            mt,
            &mut xp,
            r,
            (rank, seq_len, d_in),
            shared_float,
        )?);
    }
    Ok(raw)
}

fn parse_self_attn(model: &Model) -> Result<AttnSpec, ImportError> {
    let g = &model.graph;
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse("expected 1 input and 1 output for self-attention".into());
    };
    let (rank, seq_len, d_in, in_elem) = value_shape(x, true, false)?;
    let (out_rank, out_s, out_d, out_elem) = value_shape(out, true, false)?;
    if out_rank != rank || out_s != seq_len {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "output rank or sequence length differs from input",
        });
    }
    let mut mt = Matcher::new(g);
    let (x_q, x_kind) = enter_input(&mut mt, &x.name, in_elem)?;
    let raw = projections(&mut mt, x_q, x_kind, (rank, seq_len, d_in))?;
    let [(wq, q_v, q_p), (wk, k_v, k_p), (wv, v_v, v_p)] = order_qkv(&mt, raw)?;
    if wq.n != wk.n {
        return refuse("Q and K projection widths must match".into());
    }
    let (attn, ctx_v, ctx_kind) = parse_core_attn(
        &mut mt,
        (q_v, ValKind::Int8(Some(q_p))),
        (k_v, ValKind::Int8(Some(k_p))),
        (v_v, ValKind::Int8(Some(v_p))),
        (seq_len, wq.n, wv.n),
        rank,
    )?;
    let (final_d, wo) = if ctx_v == out.name.as_str() && mt.live(ctx_v).is_empty() {
        exit_output(&mut mt, ctx_v, ctx_kind, &out.name, out_elem)?;
        (wv.n, None)
    } else {
        let next = mt.sole(ctx_v)?;
        match next.op.as_str() {
            "DequantizeLinear" => {
                let exp = require_int8(ctx_v, ctx_kind)?;
                let dq_q = mt.qdq(next)?;
                check_q_match(next, dq_q, exp, "context")?;
                let f = output(next)?;
                if f == out.name.as_str() && mt.live(f).is_empty() {
                    exit_output(&mut mt, f, ValKind::Float(Some(dq_q)), &out.name, out_elem)?;
                    (wv.n, None)
                } else {
                    let mm = mt.sole(f)?;
                    let (lo, ov, oq) = match_qdq_linear(&mut mt, mm, dq_q, rank, seq_len, wv.n)?;
                    exit_output(&mut mt, ov, ValKind::Int8(Some(oq)), &out.name, out_elem)?;
                    (lo.n, Some(lo))
                }
            }
            "QLinearMatMul" => {
                let exp = require_int8(ctx_v, ctx_kind)?;
                let q = exp.unwrap_or(mt.qdq_at(next, 1)?);
                let (lo, ov, oq) = match_qlinear_matmul(&mut mt, next, q, seq_len, wv.n)?;
                exit_output(&mut mt, ov, ValKind::Int8(Some(oq)), &out.name, out_elem)?;
                (lo.n, Some(lo))
            }
            _ => {
                return refuse(format!(
                    "unexpected node {} after attention context",
                    label(next)
                ));
            }
        }
    };
    if final_d != out_d {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "self-attention output width mismatch",
        });
    }
    check_all_used(&mt)?;
    Ok(AttnSpec::SelfAttn(Box::new(SelfAttnBlock {
        wq,
        wk,
        wv,
        wo,
        attn,
    })))
}

pub(crate) fn parse(model: &Model) -> Result<AttnSpec, ImportError> {
    check_opset(model)?;
    let g = &model.graph;
    check_nodes(g, ATTN_OPS)?;
    if g.inputs.len() == 1 {
        if g.nodes
            .iter()
            .any(|n| matches!(n.op.as_str(), "Reshape" | "Split"))
        {
            return crate::parse_multi_head::parse(model);
        }
        return parse_self_attn(model);
    }
    let ([q_in, k_in, v_in], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse(format!(
            "attention expects 1 or 3 inputs and 1 output, got {} and {}",
            g.inputs.len(),
            g.outputs.len()
        ));
    };
    let (rq, sq, dq, qe) = value_shape(q_in, true, false)?;
    let (rk, sk, dk, ke) = value_shape(k_in, true, false)?;
    let (rv, sv, dv, ve) = value_shape(v_in, true, false)?;
    let (ro, so, d_out, oe) = value_shape(out, true, false)?;
    let ok = rq == rk
        && rk == rv
        && rv == ro
        && sq == sk
        && sk == sv
        && sv == so
        && dq == dk
        && dv == d_out;
    if !ok {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "Q, K, V, and output dimensions are incompatible",
        });
    }
    let mut mt = Matcher::new(g);
    let q_p = enter_input(&mut mt, &q_in.name, qe)?;
    let k_p = enter_input(&mut mt, &k_in.name, ke)?;
    let v_p = enter_input(&mut mt, &v_in.name, ve)?;
    let (cfg, ctx_v, ctx_kind) = parse_core_attn(&mut mt, q_p, k_p, v_p, (sq, dq, dv), rq)?;
    exit_output(&mut mt, ctx_v, ctx_kind, &out.name, oe)?;
    check_all_used(&mt)?;
    Ok(AttnSpec::Qkv(cfg))
}
