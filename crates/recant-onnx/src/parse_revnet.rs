#![doc = "ONNX graph parser for reversible two-stream RevNet coupling blocks."]

use crate::ImportError;
use crate::graph::QParams;
use crate::linear::{check_no_attrs, match_qdq_linear, match_qlinear_matmul};
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::revnet::{CouplingFn, RevBlock, RevNet};
use crate::tensor::{FLOAT, INT8, INT32, INT64};
use crate::wellformed::{OpSpec, check_nodes, check_opset, value_shape};

const REVNET_OPS: &[OpSpec] = &[
    ("QuantizeLinear", 2, 3, 1, 1),
    ("DequantizeLinear", 2, 3, 1, 1),
    ("Split", 1, 2, 2, 2),
    ("Concat", 2, 2, 1, 1),
    ("Gemm", 2, 3, 1, 1),
    ("MatMul", 2, 2, 1, 1),
    ("Add", 2, 2, 1, 1),
    ("Relu", 1, 1, 1, 1),
    ("QLinearMatMul", 8, 8, 1, 1),
];

pub(crate) fn check_split(
    mt: &Matcher<'_>,
    n: &Node,
    rank: usize,
    total_w: usize,
) -> Result<usize, ImportError> {
    if !total_w.is_multiple_of(2) {
        return refuse(format!("{}: RevNet width {total_w} must be even", label(n)));
    }
    let half = total_w / 2;
    let last_axis = (rank - 1) as i64;
    let mut axis = 0i64;
    for a in &n.attrs {
        match a.name.as_str() {
            "axis" => {
                axis =
                    a.i.ok_or_else(|| attr(n, "axis", "expected integer axis"))?;
            }
            "num_outputs" => {
                if a.i != Some(2) {
                    return Err(attr(n, "num_outputs", "RevNet Split requires 2 outputs"));
                }
            }
            _ => return Err(attr(n, &a.name, "unsupported Split attribute")),
        }
    }
    let norm = if axis < 0 { axis + rank as i64 } else { axis };
    if norm != last_axis {
        return Err(attr(n, "axis", "RevNet Split must split the feature axis"));
    }
    if let Some(sp_name) = n.inputs.get(1).filter(|s| !s.is_empty()) {
        let t = mt.init(sp_name)?;
        if t.dtype != INT64 || t.dims != [2] {
            return Err(ImportError::Shape {
                tensor: t.name.clone(),
                dims: t.dims.clone(),
            });
        }
        let vals = t.ints()?;
        if vals != [half as i64, half as i64] {
            return refuse(format!(
                "{}: RevNet Split requires equal halves [{half}, {half}]",
                label(n)
            ));
        }
    }
    Ok(half)
}

pub(crate) fn check_concat(n: &Node, rank: usize) -> Result<(), ImportError> {
    let last_axis = (rank - 1) as i64;
    let mut axis = None;
    for a in &n.attrs {
        match a.name.as_str() {
            "axis" => axis = a.i,
            _ => return Err(attr(n, &a.name, "unsupported Concat attribute")),
        }
    }
    let Some(ax) = axis else {
        return Err(attr(n, "axis", "Concat requires axis attribute"));
    };
    let norm = if ax < 0 { ax + rank as i64 } else { ax };
    if norm != last_axis {
        return Err(attr(n, "axis", "RevNet Concat must join the feature axis"));
    }
    Ok(())
}

fn unused_readers(mt: &Matcher<'_>, value: &str) -> Vec<usize> {
    mt.users
        .get(value)
        .map(|u| u.iter().copied().filter(|&i| !mt.used[i]).collect())
        .unwrap_or_default()
}

fn find_add_for_stream<'g>(
    mt: &mut Matcher<'g>,
    stream: &'g str,
    stream_q: Option<QParams>,
) -> Result<(usize, &'g str, Option<QParams>, bool), ImportError> {
    for r in unused_readers(mt, stream) {
        let node = &mt.g.nodes[r];
        if node.op == "Add" {
            return Ok((r, stream, stream_q, false));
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
                mt.used[r] = true;
                return Ok((*add_idx, f, Some(got), true));
            }
        }
    }
    refuse(format!("stream {stream:?} does not feed a coupling Add"))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn trace_branch<'g>(
    mt: &mut Matcher<'g>,
    src: &'g str,
    src_q: Option<QParams>,
    dst_q: Option<QParams>,
    add_info: (usize, &str, bool),
    dims: (usize, usize, usize),
) -> Result<(CouplingFn, &'g str, Option<QParams>, Option<QParams>), ImportError> {
    let (add_idx, stream_side, qdq_add) = add_info;
    let (rank, tokens, stream_w) = dims;
    let add_node = &mt.g.nodes[add_idx];
    check_no_attrs(add_node)?;
    let target = add_node
        .inputs
        .iter()
        .find(|s| s.as_str() != stream_side)
        .ok_or_else(|| ImportError::Graph(format!("{} adds a stream to itself", label(add_node))))?
        .as_str();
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
                "stream {src:?} has no quantized linear coupling branch"
            ))
        })?;
    let mut first_node = Some(start_idx);
    let mut first_src_q = src_q;
    let mut cur_v = src;
    let mut cur_q = src_q;
    let mut cur_w = stream_w;
    let mut layers = Vec::new();
    let mut saw_tail_dq = false;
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
                let q = match cur_q {
                    Some(q) => q,
                    None => mt.qdq_at(n, 1)?,
                };
                if first_src_q.is_none() {
                    first_src_q = Some(q);
                }
                let (l, nv, nq) = match_qlinear_matmul(mt, n, q, tokens, cur_w)?;
                cur_w = l.n;
                layers.push(l);
                cur_v = nv;
                cur_q = Some(nq);
            }
            "DequantizeLinear" => {
                let q = mt.qdq(n)?;
                if let Some(prev) = cur_q
                    && prev != q
                {
                    return refuse(format!("{} params differ from producer", label(n)));
                }
                let f = output(n)?;
                if f == target {
                    saw_tail_dq = true;
                    break;
                }
                if first_src_q.is_none() {
                    first_src_q = Some(q);
                }
                let next = mt.sole(f)?;
                let (l, nv, nq) = match_qdq_linear(mt, next, q, rank, tokens, cur_w)?;
                cur_w = l.n;
                layers.push(l);
                cur_v = nv;
                cur_q = Some(nq);
            }
            _ => {
                return refuse(format!(
                    "{} is not a quantized linear op inside a RevNet coupling branch",
                    label(n)
                ));
            }
        }
    }
    if layers.is_empty() {
        return refuse("RevNet coupling branch has no linear layer".to_string());
    }
    if cur_w != stream_w {
        return refuse(format!(
            "RevNet coupling branch outputs {cur_w} values, expected stream width {stream_w}"
        ));
    }
    let Some(branch_q) = cur_q else {
        return refuse("RevNet coupling branch missing output quantization params".to_string());
    };
    if branch_q.zero != 0 {
        return refuse(format!(
            "{}: in-place RevNet coupling requires zero point 0, got {}",
            label(add_node),
            branch_q.zero
        ));
    }
    if let Some(dq) = dst_q
        && dq != branch_q
    {
        return refuse(format!(
            "{}: coupling stream params {dq:?} differ from branch output {branch_q:?}",
            label(add_node)
        ));
    }
    if qdq_add != saw_tail_dq {
        return refuse(format!(
            "{}: mixed quantized and float inputs in coupling Add",
            label(add_node)
        ));
    }
    mt.used[add_idx] = true;
    let add_out = output(add_node)?;
    if qdq_add {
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
        let q_params = mt.qdq(qn)?;
        if q_params != branch_q {
            return refuse(format!(
                "{}: coupling output params {q_params:?} differ from stream params {branch_q:?}",
                label(qn)
            ));
        }
        return Ok((
            CouplingFn { layers },
            output(qn)?,
            Some(q_params),
            first_src_q,
        ));
    }
    Ok((CouplingFn { layers }, add_out, Some(branch_q), first_src_q))
}

fn find_concat<'g>(mt: &Matcher<'g>, a: &str, b: &str) -> Option<usize> {
    mt.g.nodes
        .iter()
        .enumerate()
        .position(|(i, n)| !mt.used[i] && n.op == "Concat" && n.inputs.as_slice() == [a, b])
}

pub(crate) fn parse(model: &Model) -> Result<RevNet, ImportError> {
    check_opset(model)?;
    let g = &model.graph;
    check_nodes(g, REVNET_OPS)?;
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse(format!(
            "{} inputs and {} outputs, not one of each",
            g.inputs.len(),
            g.outputs.len()
        ));
    };
    let (rank, tokens, total_w, in_elem) = value_shape(x, true, false)?;
    let (out_rank, out_tokens, out_w, out_elem) = value_shape(out, true, true)?;
    if rank != out_rank || tokens != out_tokens || total_w != out_w {
        return Err(ImportError::IoShape {
            value: out.name.clone(),
            why: "RevNet input and output shapes must match",
        });
    }
    let mut mt = Matcher::new(g);
    let (split_in, head_q) = match in_elem {
        FLOAT => {
            let head = mt.sole(&x.name)?;
            if head.op != "QuantizeLinear" {
                return refuse(format!(
                    "float input {:?} is read by {}, not QuantizeLinear",
                    x.name,
                    label(head)
                ));
            }
            let q = mt.qdq(head)?;
            if q.zero != 0 {
                return refuse(format!(
                    "RevNet head quantization requires zero point 0, got {}",
                    q.zero
                ));
            }
            (output(head)?, Some(q))
        }
        INT8 => (x.name.as_str(), None),
        _ => {
            return Err(ImportError::Dtype {
                tensor: x.name.clone(),
                dtype: in_elem,
            });
        }
    };
    let split = mt.sole(split_in)?;
    if split.op != "Split" {
        return refuse(format!(
            "expected Split at RevNet entry, got {}",
            label(split)
        ));
    }
    let d = check_split(&mt, split, rank, total_w)?;
    let mut a = split.outputs[0].as_str();
    let mut b = split.outputs[1].as_str();
    let mut qa = head_q;
    let mut qb = head_q;
    let mut blocks = Vec::new();
    let concat_idx = loop {
        if let Some(ci) = find_concat(&mt, a, b) {
            break ci;
        }
        let (add_f_idx, a_side, a_q, a_qdq) = find_add_for_stream(&mut mt, a, qa)?;
        let (f_fn, next_a, next_qa, f_src_q) = trace_branch(
            &mut mt,
            b,
            qb.or(a_q),
            a_q,
            (add_f_idx, a_side, a_qdq),
            (rank, tokens, d),
        )?;
        if qb.is_none() {
            let Some(in_q) = f_src_q else {
                return refuse("RevNet entry stream missing input quantization params".to_string());
            };
            if in_q.zero != 0 {
                return refuse(format!(
                    "RevNet entry stream requires zero point 0, got {}",
                    in_q.zero
                ));
            }
            if Some(in_q) != next_qa {
                return refuse(format!(
                    "RevNet entry stream params {in_q:?} differ from F coupling output {next_qa:?}"
                ));
            }
            qb = Some(in_q);
        }
        let (add_g_idx, b_side, b_q, b_qdq) = find_add_for_stream(&mut mt, b, qb)?;
        let (g_fn, next_b, next_qb, _) = trace_branch(
            &mut mt,
            next_a,
            next_qa,
            b_q,
            (add_g_idx, b_side, b_qdq),
            (rank, tokens, d),
        )?;
        blocks.push(RevBlock { f: f_fn, g: g_fn });
        a = next_a;
        b = next_b;
        qa = next_qa;
        qb = next_qb;
    };
    if blocks.is_empty() {
        return refuse("RevNet has no coupling block".to_string());
    }
    if let (Some(pa), Some(pb)) = (qa, qb)
        && pa != pb
    {
        return refuse(format!(
            "RevNet Concat stream params differ: {pa:?} vs {pb:?}"
        ));
    }
    mt.used[concat_idx] = true;
    let concat = &g.nodes[concat_idx];
    check_concat(concat, rank)?;
    let joined = output(concat)?;
    let tail_q = match out_elem {
        FLOAT => {
            let dq = mt.sole(joined)?;
            if dq.op != "DequantizeLinear" || output(dq)? != out.name.as_str() {
                return refuse("RevNet float output must end in DequantizeLinear".to_string());
            }
            let q = mt.qdq(dq)?;
            if let Some(pa) = qa
                && q != pa
            {
                return refuse(format!(
                    "RevNet tail DequantizeLinear params {q:?} differ from streams {pa:?}"
                ));
            }
            Some(q)
        }
        INT8 | INT32 => {
            if joined != out.name.as_str() || !mt.live(joined).is_empty() {
                return refuse("RevNet Concat output does not match graph output".to_string());
            }
            None
        }
        _ => {
            return Err(ImportError::Dtype {
                tensor: out.name.clone(),
                dtype: out_elem,
            });
        }
    };
    if let Some(i) = mt.used.iter().position(|u| !u) {
        return refuse(format!(
            "{} is not on the matched RevNet graph",
            label(&g.nodes[i])
        ));
    }
    Ok(RevNet {
        stream_width: d,
        tokens,
        blocks,
        input: head_q,
        output: tail_q,
    })
}
