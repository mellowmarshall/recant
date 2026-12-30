#![doc = "ONNX protobuf graph parser for two-stream pure-register reversible Transformer blocks (RevAttention + RevFFN)."]

use crate::ImportError;
use crate::graph::QParams;
use crate::linear::{check_no_attrs, match_qdq_linear, match_qlinear_matmul};
use crate::parse_attention_qdq::{ValKind, check_all_used, enter_input, exit_output, require_int8};
use crate::parse_revnet::{check_concat, check_split};
use crate::proto::Model;
use crate::qparams::{Matcher, label, output, refuse};
use crate::silicon_attn::{SiliconRevTransformer, SiliconRevTransformerBlock};
use crate::silicon_attn_parse::{SILICON_ATTN_OPS, attn_value_shape, parse_attn_subblock};
use crate::silicon_eval::layer_relu;
use crate::silicon_scale::{exact_f32_div, is_exact_f32_pow2};
use crate::wellformed::{check_nodes, check_opset, default_opset};

fn unused_readers(mt: &Matcher<'_>, value: &str) -> Vec<usize> {
    mt.users
        .get(value)
        .map(|u| u.iter().copied().filter(|&i| !mt.used[i]).collect())
        .unwrap_or_default()
}

fn find_stream_add<'g>(
    mt: &mut Matcher<'g>,
    stream: &'g str,
    stream_q: Option<QParams>,
) -> Result<(usize, &'g str, Option<QParams>, bool, usize), ImportError> {
    for r in unused_readers(mt, stream) {
        let node = &mt.g.nodes[r];
        if node.op == "Add" {
            return Ok((r, stream, stream_q, false, r));
        }
        if node.op == "DequantizeLinear" {
            let f = output(node)?;
            if let [add_idx] = unused_readers(mt, f).as_slice()
                && mt.g.nodes[*add_idx].op == "Add"
            {
                let got = mt.qdq(node)?;
                if let Some(q) = stream_q
                    && got != q
                {
                    return refuse(format!("{} params differ from stream params", label(node)));
                }
                return Ok((*add_idx, f, Some(got), true, r));
            }
        }
    }
    refuse(format!("stream {stream:?} does not feed a coupling Add"))
}

fn find_concat(mt: &Matcher<'_>, a: &str, b: &str) -> Option<usize> {
    mt.g.nodes
        .iter()
        .enumerate()
        .position(|(i, n)| !mt.used[i] && n.op == "Concat" && n.inputs.as_slice() == [a, b])
}

fn finish_add<'g>(
    mt: &mut Matcher<'g>,
    add_idx: usize,
    qdq_add: bool,
    stream_q: QParams,
) -> Result<&'g str, ImportError> {
    let add_node = &mt.g.nodes[add_idx];
    check_no_attrs(add_node)?;
    mt.used[add_idx] = true;
    let add_out = output(add_node)?;
    if !qdq_add {
        return Ok(add_out);
    }
    let out_users = unused_readers(mt, add_out);
    let [q_idx] = out_users.as_slice() else {
        return refuse(format!(
            "{}: QDQ coupling Add must end in QuantizeLinear",
            label(add_node)
        ));
    };
    let qn = &mt.g.nodes[*q_idx];
    if qn.op != "QuantizeLinear" {
        return refuse(format!(
            "{}: QDQ coupling Add must end in QuantizeLinear",
            label(add_node)
        ));
    }
    mt.used[*q_idx] = true;
    let qp = mt.qdq(qn)?;
    if qp != stream_q {
        return refuse(format!(
            "{}: coupling Add output params {qp:?} differ from stream params {stream_q:?}",
            label(qn)
        ));
    }
    output(qn)
}

#[allow(clippy::too_many_arguments)]
fn parse_ffn_branch<'g>(
    mt: &mut Matcher<'g>,
    src: &'g str,
    src_q: QParams,
    target: &str,
    qdq_add: bool,
    (rank, s, d): (usize, usize, usize),
) -> Result<([crate::linear::LinearLayer; 2], QParams, bool, bool), ImportError> {
    let start_idx = unused_readers(mt, src)
        .into_iter()
        .find(|&idx| {
            let op = mt.g.nodes[idx].op.as_str();
            if op == "QLinearMatMul" {
                return true;
            }
            if op == "DequantizeLinear" {
                return output(&mt.g.nodes[idx]).ok().is_some_and(|fv| {
                    unused_readers(mt, fv).iter().any(|&u| {
                        let uop = mt.g.nodes[u].op.as_str();
                        uop == "Gemm" || uop == "MatMul"
                    })
                });
            }
            false
        })
        .ok_or_else(|| {
            ImportError::Graph(format!(
                "stream {src:?} has no quantized FFN coupling branch"
            ))
        })?;
    let mut first_node = Some(start_idx);
    let mut cur_v = src;
    let mut cur_q = src_q;
    let mut cur_w = d;
    let mut layers = Vec::new();
    let mut saw_tail_dq = false;
    let mut ffn_scales_exact_pow2 = is_exact_f32_pow2(src_q.scale);
    let mut ffn_uses_float = qdq_add;
    loop {
        if cur_v == target {
            break;
        }
        let n = match first_node.take() {
            Some(idx) => {
                mt.used[idx] = true;
                &mt.g.nodes[idx]
            }
            None => mt.sole(cur_v)?,
        };
        match n.op.as_str() {
            "QLinearMatMul" => {
                let (l, nv, nq) = match_qlinear_matmul(mt, n, cur_q, s, cur_w)?;
                ffn_scales_exact_pow2 = ffn_scales_exact_pow2
                    && is_exact_f32_pow2(nq.scale)
                    && exact_f32_div(nq.scale, cur_q.scale).is_some();
                cur_w = l.n;
                layers.push(l);
                cur_v = nv;
                cur_q = nq;
            }
            "DequantizeLinear" => {
                ffn_uses_float = true;
                let q = mt.qdq(n)?;
                if q != cur_q {
                    return refuse(format!("{} params differ from producer", label(n)));
                }
                ffn_scales_exact_pow2 = ffn_scales_exact_pow2 && is_exact_f32_pow2(q.scale);
                let f = output(n)?;
                if f == target {
                    saw_tail_dq = true;
                    break;
                }
                let next = mt.sole(f)?;
                let (l, nv, nq) = match_qdq_linear(mt, next, q, rank, s, cur_w)?;
                ffn_scales_exact_pow2 = ffn_scales_exact_pow2
                    && is_exact_f32_pow2(nq.scale)
                    && exact_f32_div(nq.scale, q.scale).is_some();
                cur_w = l.n;
                layers.push(l);
                cur_v = nv;
                cur_q = nq;
            }
            _ => {
                return refuse(format!(
                    "{} is not a quantized linear op inside RevFFN",
                    label(n)
                ));
            }
        }
    }
    if qdq_add != saw_tail_dq {
        return refuse("mixed quantized and float inputs in RevFFN coupling Add".into());
    }
    let Ok([up, down]) = <[crate::linear::LinearLayer; 2]>::try_from(layers) else {
        return refuse(
            "RevTransformerBlock FFN branch must have exactly 2 linear layers (ffn_up + ffn_down)"
                .into(),
        );
    };
    if !layer_relu(up.requant)? || layer_relu(down.requant)? {
        return refuse(
            "RevTransformerBlock FFN requires ReLU on ffn_up and linear ffn_down".into(),
        );
    }
    if up.k != d || down.n != d {
        return refuse(format!(
            "RevTransformerBlock FFN shape {}->{} does not match stream width {d}",
            up.k, down.n
        ));
    }
    Ok(([up, down], cur_q, ffn_scales_exact_pow2, ffn_uses_float))
}

pub(crate) fn parse_rev_transformer_block(
    model: &Model,
) -> Result<SiliconRevTransformer, ImportError> {
    check_opset(model)?;
    let opset = default_opset(model);
    let g = &model.graph;
    check_nodes(g, SILICON_ATTN_OPS)?;
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse("expected 1 input and 1 output for RevTransformerBlock".into());
    };
    let (rank, s, total_w, in_elem) = attn_value_shape(x, true, false)?;
    let (out_rank, out_s, out_w, out_elem) = attn_value_shape(out, true, false)?;
    if (rank, s, total_w) != (out_rank, out_s, out_w) {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "RevTransformerBlock input and output shapes must match",
        });
    }
    let mut mt = Matcher::new(g);
    let (split_in, in_kind) = enter_input(&mut mt, &x.name, in_elem)?;
    let head_q = require_int8(split_in, in_kind)?;
    if let Some(q) = head_q
        && q.zero != 0
    {
        return refuse(format!(
            "RevTransformerBlock stream requires zero point 0, got {}",
            q.zero
        ));
    }
    let split = mt.sole(split_in)?;
    if split.op != "Split" || split.outputs.len() != 2 {
        return refuse(format!(
            "expected 2-output Split at RevTransformerBlock entry, got {}",
            label(split)
        ));
    }
    let d = check_split(&mt, split, opset, rank, total_w)?;
    let mut a = split.outputs[0].as_str();
    let mut b = split.outputs[1].as_str();
    let mut stream_q = head_q;
    let mut blocks = Vec::new();
    let concat_idx = loop {
        if let Some(ci) = find_concat(&mt, a, b) {
            break ci;
        }
        let (add_a_idx, a_side, a_q, a_qdq, a_reader) = find_stream_add(&mut mt, a, stream_q)?;
        if a_qdq {
            mt.used[a_reader] = true;
        }
        let target_a = mt.g.nodes[add_a_idx]
            .inputs
            .iter()
            .find(|inp| inp.as_str() != a_side)
            .ok_or_else(|| ImportError::Graph("stream a Add adds stream to itself".into()))?
            .as_str();
        let (add_b_idx, b_side, b_q, b_qdq, b_reader) =
            find_stream_add(&mut mt, b, a_q.or(stream_q))?;
        mt.defer(b, b_reader);
        let (attention, attn_out, attn_kind) = parse_attn_subblock(
            &mut mt,
            b,
            ValKind::Int8(b_q.or(a_q)),
            (opset, rank, s, d),
            Some(target_a),
        )?;
        if attn_out != target_a {
            return refuse(format!(
                "RevAttention output {attn_out:?} does not feed stream-1 coupling Add input {target_a:?}"
            ));
        }
        let attn_q = match (a_qdq, attn_kind) {
            (true, ValKind::Float(Some(q))) | (false, ValKind::Int8(Some(q))) => q,
            _ => {
                return refuse("mismatched QDQ/INT8 attention output entering stream-1 Add".into());
            }
        };
        if attn_q.zero != 0 {
            return refuse(format!(
                "RevAttention stream-1 output requires zero point 0, got {}",
                attn_q.zero
            ));
        }
        if attention.d_out() != d {
            return refuse(format!(
                "RevAttention output width {} does not match stream width {d}",
                attention.d_out()
            ));
        }
        let cur_stream_q = match stream_q.or(a_q).or(b_q) {
            Some(sq) => {
                if sq != attn_q {
                    return refuse(format!(
                        "RevAttention output params {attn_q:?} differ from stream params {sq:?}"
                    ));
                }
                sq
            }
            None => attn_q,
        };
        if cur_stream_q.zero != 0 {
            return refuse(format!(
                "RevTransformerBlock stream requires zero point 0, got {}",
                cur_stream_q.zero
            ));
        }
        stream_q = Some(cur_stream_q);
        let next_a = finish_add(&mut mt, add_a_idx, a_qdq, cur_stream_q)?;

        if b_qdq {
            mt.used[b_reader] = true;
        }
        let target_b = mt.g.nodes[add_b_idx]
            .inputs
            .iter()
            .find(|inp| inp.as_str() != b_side)
            .ok_or_else(|| ImportError::Graph("stream b Add adds stream to itself".into()))?
            .as_str();
        let (ffn, ffn_q, ffn_scales_exact_pow2, ffn_uses_float) =
            parse_ffn_branch(&mut mt, next_a, cur_stream_q, target_b, b_qdq, (rank, s, d))?;
        if ffn_q != cur_stream_q {
            return refuse(format!(
                "RevFFN output params {ffn_q:?} differ from stream params {cur_stream_q:?}"
            ));
        }
        let next_b = finish_add(&mut mt, add_b_idx, b_qdq, cur_stream_q)?;
        blocks.push(SiliconRevTransformerBlock {
            attention,
            ffn,
            ffn_scales_exact_pow2: ffn_scales_exact_pow2 && is_exact_f32_pow2(cur_stream_q.scale),
            ffn_uses_float,
        });
        a = next_a;
        b = next_b;
    };
    if blocks.is_empty() {
        return refuse("RevTransformerBlock has no coupling block".into());
    }
    mt.used[concat_idx] = true;
    let concat = &g.nodes[concat_idx];
    check_concat(concat, rank)?;
    let joined = output(concat)?;
    exit_output(
        &mut mt,
        joined,
        ValKind::Int8(stream_q),
        &out.name,
        out_elem,
    )?;
    check_all_used(&mt)?;
    let output_q = if out_elem == crate::tensor::FLOAT {
        stream_q
    } else {
        None
    };
    Ok(SiliconRevTransformer {
        seq_len: s,
        stream_width: d,
        blocks,
        input: head_q,
        output: output_q,
    })
}
