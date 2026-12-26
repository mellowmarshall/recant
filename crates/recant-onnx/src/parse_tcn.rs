//! ONNX QDQ graph parser for quantized causal dilated 1D TCN stream classifiers.

mod tail;

use crate::graph::QParams;
use crate::proto::{Attr, Dim, Model, Node, Value};
use crate::qparams::{Matcher, output};
use crate::tcn::{MAX_TCN_LAYERS, TcnError, TcnLayer, TcnRequant, TcnStreamSpec};
use crate::tensor::{FLOAT, INT8, INT32};
use crate::wellformed::{OpSpec, check_nodes, check_opset};

const TCN_OPS: &[OpSpec] = &[
    ("QuantizeLinear", 2, 3, 1, 1),
    ("DequantizeLinear", 2, 3, 1, 1),
    ("Conv", 2, 3, 1, 1),
    ("Relu", 1, 1, 1, 1),
    ("Add", 2, 2, 1, 1),
    ("GlobalAveragePool", 1, 1, 1, 1),
    ("ReduceSum", 1, 2, 1, 1),
    ("Flatten", 1, 1, 1, 1),
    ("Squeeze", 1, 2, 1, 1),
    ("Gemm", 2, 3, 1, 1),
    ("ArgMax", 1, 1, 1, 1),
];

pub(crate) fn onnx_err(why: impl Into<String>) -> TcnError {
    TcnError::UnsupportedOnnx { why: why.into() }
}

pub(crate) fn ok_batch(d: &Dim) -> bool {
    matches!(d, Dim::Fixed(1) | Dim::Symbolic(_))
}

fn fixed_pos(d: &Dim, field: &'static str) -> Result<usize, TcnError> {
    match d {
        Dim::Fixed(v) if *v > 0 => {
            usize::try_from(*v).map_err(|_| onnx_err(format!("{field} overflow")))
        }
        _ => Err(onnx_err(format!(
            "{field} must be a positive fixed dimension"
        ))),
    }
}

fn parse_input_shape(v: &Value) -> Result<(usize, usize, i32), TcnError> {
    if v.elem != FLOAT && v.elem != INT8 {
        return Err(onnx_err(format!(
            "input {:?} must be FLOAT or INT8",
            v.name
        )));
    }
    let Some(dims) = v.shape.as_ref() else {
        return Err(onnx_err(format!("input {:?} has no tensor shape", v.name)));
    };
    let [b, c, l] = dims.as_slice() else {
        return Err(onnx_err(
            "TCN input must have rank 3 [batch, channels, window]",
        ));
    };
    if !ok_batch(b) {
        return Err(onnx_err("TCN input batch dimension must be 1 or symbolic"));
    }
    Ok((
        fixed_pos(c, "in_channels")?,
        fixed_pos(l, "window_len")?,
        v.elem,
    ))
}

fn unused_readers(mt: &Matcher<'_>, value: &str) -> Vec<usize> {
    mt.users
        .get(value)
        .map(|u| u.iter().copied().filter(|&i| !mt.used[i]).collect())
        .unwrap_or_default()
}

pub(crate) fn attr_int(a: &Attr, op: &str) -> Result<i64, TcnError> {
    if a.other || a.f.is_some() || a.s.is_some() || !a.ints.is_empty() {
        return Err(onnx_err(format!(
            "{op}: attribute {:?} has unexpected payload fields",
            a.name
        )));
    }
    a.i.ok_or_else(|| onnx_err(format!("{op}: attribute {:?} must be an int", a.name)))
}

pub(crate) fn attr_float(a: &Attr, op: &str) -> Result<f32, TcnError> {
    if a.other || a.i.is_some() || a.s.is_some() || !a.ints.is_empty() {
        return Err(onnx_err(format!(
            "{op}: attribute {:?} has unexpected payload fields",
            a.name
        )));
    }
    a.f.ok_or_else(|| onnx_err(format!("{op}: attribute {:?} must be a float", a.name)))
}

fn attr_str<'a>(a: &'a Attr, op: &str) -> Result<&'a str, TcnError> {
    if a.other || a.i.is_some() || a.f.is_some() || !a.ints.is_empty() {
        return Err(onnx_err(format!(
            "{op}: attribute {:?} has unexpected payload fields",
            a.name
        )));
    }
    a.s.as_deref()
        .ok_or_else(|| onnx_err(format!("{op}: attribute {:?} must be a string", a.name)))
}

pub(crate) fn attr_ints<'a>(a: &'a Attr, op: &str) -> Result<&'a [i64], TcnError> {
    if a.other || a.i.is_some() || a.f.is_some() || a.s.is_some() || a.ints.is_empty() {
        return Err(onnx_err(format!(
            "{op}: attribute {:?} must be a non-empty int list",
            a.name
        )));
    }
    Ok(&a.ints)
}

pub(crate) fn check_no_attrs(n: &Node) -> Result<(), TcnError> {
    if let Some(a) = n.attrs.first() {
        return Err(onnx_err(format!(
            "{}: unexpected attribute {:?}",
            n.op, a.name
        )));
    }
    Ok(())
}

pub(crate) fn read_optional_bias(
    mt: &mut Matcher<'_>,
    node: &Node,
    expected_len: usize,
    expected_scale: f32,
) -> Result<Vec<i32>, TcnError> {
    let Some(b_name) = node.inputs.get(2).filter(|s| !s.is_empty()) else {
        return Ok(vec![0i32; expected_len]);
    };
    let (bt, bs, bz) = mt.constant(b_name, INT32)?;
    if bt.dims != [expected_len as i64] {
        return Err(TcnError::ShapeMismatch {
            context: "ONNX bias tensor",
            expected: expected_len,
            actual: bt.count()?,
        });
    }
    if bz != 0 || bs.to_bits() != expected_scale.to_bits() {
        return Err(TcnError::InvalidQParams {
            context: format!("{} bias", node.op),
            why: "bias must use zero point 0 and scale == input_scale * weight_scale",
        });
    }
    Ok(bt.ints()?.into_iter().map(|v| v as i32).collect())
}

fn read_conv_attrs(n: &Node, kernel_size: usize) -> Result<(usize, usize, usize), TcnError> {
    let mut dilation = 1usize;
    let mut pad_left = 0usize;
    let mut pad_right = 0usize;
    for a in &n.attrs {
        match a.name.as_str() {
            "auto_pad" => {
                if attr_str(a, "Conv")? != "NOTSET" {
                    return Err(onnx_err("Conv: auto_pad must be NOTSET"));
                }
            }
            "group" => {
                if attr_int(a, "Conv")? != 1 {
                    return Err(onnx_err("Conv: only group = 1 is supported"));
                }
            }
            "strides" => {
                if attr_ints(a, "Conv")? != [1] {
                    return Err(onnx_err("Conv: only 1D stride [1] is supported"));
                }
            }
            "kernel_shape" => {
                if attr_ints(a, "Conv")? != [kernel_size as i64] {
                    return Err(onnx_err("Conv: kernel_shape does not match weight dims"));
                }
            }
            "dilations" => {
                let [d] = attr_ints(a, "Conv")? else {
                    return Err(onnx_err("Conv: dilations must have length 1"));
                };
                if *d < 0 {
                    return Err(onnx_err("Conv: negative dilation"));
                }
                dilation = usize::try_from(*d).map_err(|_| onnx_err("Conv: dilation overflow"))?;
            }
            "pads" => {
                let [pl, pr] = attr_ints(a, "Conv")? else {
                    return Err(onnx_err("Conv: 1D pads must have length 2"));
                };
                if *pl < 0 || *pr < 0 {
                    return Err(onnx_err("Conv: negative pad"));
                }
                pad_left = usize::try_from(*pl).map_err(|_| onnx_err("Conv: pad_left overflow"))?;
                pad_right =
                    usize::try_from(*pr).map_err(|_| onnx_err("Conv: pad_right overflow"))?;
            }
            _ => {
                return Err(onnx_err(format!(
                    "Conv: unsupported attribute {:?}",
                    a.name
                )));
            }
        }
    }
    Ok((dilation, pad_left, pad_right))
}

fn match_residual<'g>(
    mt: &mut Matcher<'g>,
    skip_val: &str,
    skip_qp: QParams,
    conv_q: &str,
    conv_qp: QParams,
) -> Result<Option<(&'g str, QParams)>, TcnError> {
    let skip_users = unused_readers(mt, skip_val);
    if skip_users.is_empty() {
        return Ok(None);
    }
    let [skip_dq_idx] = skip_users.as_slice() else {
        return Err(onnx_err("ambiguous fan-out from TCN stage input"));
    };
    let skip_dq = &mt.g.nodes[*skip_dq_idx];
    if skip_dq.op != "DequantizeLinear" || mt.qdq(skip_dq)? != skip_qp {
        return Err(onnx_err(
            "residual skip must DequantizeLinear with matching QParams",
        ));
    }
    mt.used[*skip_dq_idx] = true;
    let skip_f = output(skip_dq)?;
    let main_dq = mt.sole(conv_q)?;
    if main_dq.op != "DequantizeLinear" || mt.qdq(main_dq)? != conv_qp {
        return Err(onnx_err(
            "residual main branch must DequantizeLinear with matching QParams",
        ));
    }
    let main_f = output(main_dq)?;
    let add = mt.sole(main_f)?;
    if add.op != "Add" {
        return Err(onnx_err("residual branches must join at Add"));
    }
    check_no_attrs(add)?;
    let pair = add.inputs.as_slice();
    if pair != [main_f, skip_f] && pair != [skip_f, main_f] {
        return Err(onnx_err(
            "residual Add inputs do not match main and skip branches",
        ));
    }
    let qn = mt.sole(output(add)?)?;
    if qn.op != "QuantizeLinear" {
        return Err(onnx_err("residual Add must feed QuantizeLinear"));
    }
    let res_qp = mt.qdq(qn)?;
    if res_qp != skip_qp || res_qp != conv_qp {
        return Err(onnx_err("residual Add must preserve stream QParams"));
    }
    Ok(Some((output(qn)?, res_qp)))
}

fn find_conv_dq(mt: &Matcher<'_>, cur: &str) -> Result<Option<(usize, usize)>, TcnError> {
    let mut found = None;
    for r in unused_readers(mt, cur) {
        let n = &mt.g.nodes[r];
        if n.op != "DequantizeLinear" {
            continue;
        }
        let dq_out = output(n)?;
        let users = unused_readers(mt, dq_out);
        if let [u] = users.as_slice()
            && mt.g.nodes[*u].op == "Conv"
            && mt.g.nodes[*u].inputs.first().map(String::as_str) == Some(dq_out)
        {
            if found.is_some() {
                return Err(onnx_err("multiple Conv stages read the same tensor"));
            }
            found = Some((r, *u));
        }
    }
    Ok(found)
}

fn parse_conv_stage<'g>(
    mt: &mut Matcher<'g>,
    cur: &'g str,
    cur_qp: Option<QParams>,
    cur_channels: usize,
    dq_idx: usize,
    conv_idx: usize,
) -> Result<(TcnLayer, &'g str, QParams), TcnError> {
    mt.used[dq_idx] = true;
    let dq = &mt.g.nodes[dq_idx];
    let in_qp = mt.qdq(dq)?;
    if let Some(prev) = cur_qp
        && prev != in_qp
    {
        return Err(onnx_err("Conv input DequantizeLinear QParams mismatch"));
    }
    mt.used[conv_idx] = true;
    let conv = &mt.g.nodes[conv_idx];
    let (wt, ws, wz) = mt.constant(mt.arg(conv, 1)?, INT8)?;
    let [co, ci, k] = wt.dims.as_slice() else {
        return Err(onnx_err(
            "Conv weight must be 3D [out_channels, in_channels, kernel]",
        ));
    };
    if *co <= 0 || *ci <= 0 || *k <= 0 {
        return Err(onnx_err("Conv weight dims must be positive"));
    }
    let (out_c, in_c, kernel_size) = (*co as usize, *ci as usize, *k as usize);
    if in_c != cur_channels {
        return Err(TcnError::ShapeMismatch {
            context: "Conv weight in_channels",
            expected: cur_channels,
            actual: in_c,
        });
    }
    let (dilation, pad_left, pad_right) = read_conv_attrs(conv, kernel_size)?;
    let weights: Vec<i8> = wt.ints()?.into_iter().map(|v| v as i8).collect();
    let biases = read_optional_bias(mt, conv, out_c, in_qp.scale * ws)?;
    let after_conv = mt.sole(output(conv)?)?;
    let (relu, q_node) = if after_conv.op == "Relu" {
        check_no_attrs(after_conv)?;
        (true, mt.sole(output(after_conv)?)?)
    } else {
        (false, after_conv)
    };
    if q_node.op != "QuantizeLinear" {
        return Err(onnx_err("Conv stage must end in QuantizeLinear"));
    }
    let out_qp = mt.qdq(q_node)?;
    let conv_q = output(q_node)?;
    let (next_val, next_qp, residual) = match match_residual(mt, cur, in_qp, conv_q, out_qp)? {
        Some((rv, rqp)) => (rv, rqp, true),
        None => (conv_q, out_qp, false),
    };
    let layer = TcnLayer {
        in_channels: in_c,
        out_channels: out_c,
        kernel_size,
        dilation,
        pad_left,
        pad_right,
        weights,
        biases,
        requant: TcnRequant::StepTable {
            input: in_qp,
            weight: QParams {
                scale: ws,
                zero: wz,
            },
            output: out_qp,
        },
        relu,
        residual,
    };
    Ok((layer, next_val, next_qp))
}

/// Parse a decoded ONNX [`Model`] into a validated [`TcnStreamSpec`].
pub fn parse_tcn_model(
    model: &Model,
    name: impl Into<String>,
    class_labels: Vec<String>,
) -> Result<TcnStreamSpec, TcnError> {
    check_opset(model)?;
    let g = &model.graph;
    check_nodes(g, TCN_OPS)?;
    let ([in_val], [out_val]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return Err(onnx_err(
            "TCN graph must have exactly one input and one output",
        ));
    };
    let (in_channels, window_len, in_elem) = parse_input_shape(in_val)?;
    let mut mt = Matcher::new(g);
    let (mut cur, mut cur_qp) = match in_elem {
        FLOAT => {
            let q = mt.sole(&in_val.name)?;
            if q.op != "QuantizeLinear" {
                return Err(onnx_err("FLOAT input must enter QuantizeLinear"));
            }
            (output(q)?, Some(mt.qdq(q)?))
        }
        INT8 => (in_val.name.as_str(), None),
        _ => return Err(onnx_err("unsupported input element type")),
    };
    let mut cur_channels = in_channels;
    let mut layers = Vec::new();
    while let Some((dq_idx, conv_idx)) = find_conv_dq(&mt, cur)? {
        if layers.len() >= MAX_TCN_LAYERS {
            return Err(TcnError::InvalidDimension {
                field: "layers",
                value: layers.len() + 1,
                min: 1,
                max: MAX_TCN_LAYERS,
            });
        }
        let (layer, next_val, next_qp) =
            parse_conv_stage(&mut mt, cur, cur_qp, cur_channels, dq_idx, conv_idx)?;
        cur_channels = layer.out_channels;
        layers.push(layer);
        cur = next_val;
        cur_qp = Some(next_qp);
    }
    let Some(post_conv_qp) = cur_qp else {
        return Err(onnx_err("TCN graph contains no dilated Conv stage"));
    };
    let (pool, flat_val, pool_qp) = tail::parse_pool_stage(&mut mt, cur, post_conv_qp)?;
    let head = tail::parse_head_and_tail(&mut mt, flat_val, pool_qp, cur_channels, out_val)?;
    if let Some(unused_idx) = mt.used.iter().position(|&u| !u) {
        return Err(onnx_err(format!(
            "unmatched node {} ({}) in TCN graph",
            g.nodes[unused_idx].name, g.nodes[unused_idx].op
        )));
    }
    let spec = TcnStreamSpec {
        name: name.into(),
        window_len,
        in_channels,
        layers,
        pool,
        head,
        class_labels,
    };
    spec.validate()?;
    Ok(spec)
}

/// Decode serialized ONNX protobuf bytes into a validated [`TcnStreamSpec`].
pub fn parse_tcn_onnx(
    bytes: &[u8],
    name: impl Into<String>,
    class_labels: Vec<String>,
) -> Result<TcnStreamSpec, TcnError> {
    let model = crate::proto::model(bytes)?;
    parse_tcn_model(&model, name, class_labels)
}
