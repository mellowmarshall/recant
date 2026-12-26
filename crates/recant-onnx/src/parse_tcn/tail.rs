//! ONNX pool, linear classification head, and ArgMax/logit tail matching for TCN graphs.

use super::{
    attr_float, attr_int, attr_ints, check_no_attrs, ok_batch, onnx_err, read_optional_bias,
};
use crate::graph::QParams;
use crate::proto::{Dim, Value};
use crate::qparams::{Matcher, output};
use crate::tcn::{TcnError, TcnHead, TcnHeadRequant, TcnPool, TcnPoolKind, TcnPoolRequant};
use crate::tensor::{FLOAT, INT8, INT64};

fn read_axis_init(mt: &Matcher<'_>, name: &str, op: &str) -> Result<Vec<i64>, TcnError> {
    let t = mt.init(name)?;
    if t.dtype != INT64 || t.dims != [1] {
        return Err(onnx_err(format!(
            "{op} axes initializer must be 1D INT64 [1]"
        )));
    }
    Ok(t.ints()?)
}

pub(crate) fn parse_pool_stage<'g>(
    mt: &mut Matcher<'g>,
    cur: &'g str,
    cur_qp: QParams,
) -> Result<(TcnPool, &'g str, QParams), TcnError> {
    let dq = mt.sole(cur)?;
    if dq.op != "DequantizeLinear" || mt.qdq(dq)? != cur_qp {
        return Err(onnx_err(
            "pool stage must begin with matching DequantizeLinear",
        ));
    }
    let p_node = mt.sole(output(dq)?)?;
    let (kind, out_rank) = match p_node.op.as_str() {
        "GlobalAveragePool" => {
            check_no_attrs(p_node)?;
            (TcnPoolKind::GlobalAvg, 3usize)
        }
        "ReduceSum" => {
            let mut keepdims = 1i64;
            let mut axes_attr: Option<Vec<i64>> = None;
            for a in &p_node.attrs {
                match a.name.as_str() {
                    "keepdims" => {
                        let k = attr_int(a, "ReduceSum")?;
                        if k != 0 && k != 1 {
                            return Err(onnx_err("ReduceSum: keepdims must be 0 or 1"));
                        }
                        keepdims = k;
                    }
                    "noop_with_empty_axes" => {
                        if attr_int(a, "ReduceSum")? != 0 {
                            return Err(onnx_err("ReduceSum: noop_with_empty_axes must be 0"));
                        }
                    }
                    "axes" => axes_attr = Some(attr_ints(a, "ReduceSum")?.to_vec()),
                    _ => {
                        return Err(onnx_err(format!(
                            "ReduceSum: unsupported attr {:?}",
                            a.name
                        )));
                    }
                }
            }
            let axes = match (axes_attr, p_node.inputs.get(1).filter(|s| !s.is_empty())) {
                (None, Some(name)) => read_axis_init(mt, name, "ReduceSum")?,
                (Some(ax), None) => ax,
                _ => return Err(onnx_err("ReduceSum must specify temporal axis [2]")),
            };
            if axes != [2] && axes != [-1] {
                return Err(onnx_err("ReduceSum must reduce temporal axis 2"));
            }
            let rank = if keepdims == 1 { 3 } else { 2 };
            (TcnPoolKind::GlobalSum, rank)
        }
        other => {
            return Err(onnx_err(format!(
                "expected GlobalAveragePool or ReduceSum, got {other}"
            )));
        }
    };
    let pq = mt.sole(output(p_node)?)?;
    if pq.op != "QuantizeLinear" {
        return Err(onnx_err("pool stage must end in QuantizeLinear"));
    }
    let pool_out_qp = mt.qdq(pq)?;
    let mut after_pool = output(pq)?;
    if out_rank == 3 {
        let next = mt.sole(after_pool)?;
        match next.op.as_str() {
            "Flatten" => {
                for a in &next.attrs {
                    match a.name.as_str() {
                        "axis" => {
                            let axis = attr_int(a, "Flatten")?;
                            if axis != 1 && axis != -2 {
                                return Err(onnx_err("Flatten must use axis 1"));
                            }
                        }
                        _ => {
                            return Err(onnx_err(format!(
                                "Flatten: unsupported attr {:?}",
                                a.name
                            )));
                        }
                    }
                }
                after_pool = output(next)?;
            }
            "Squeeze" => {
                let mut axes_attr: Option<Vec<i64>> = None;
                for a in &next.attrs {
                    match a.name.as_str() {
                        "axes" => axes_attr = Some(attr_ints(a, "Squeeze")?.to_vec()),
                        _ => {
                            return Err(onnx_err(format!(
                                "Squeeze: unsupported attr {:?}",
                                a.name
                            )));
                        }
                    }
                }
                let axes = match (axes_attr, next.inputs.get(1).filter(|s| !s.is_empty())) {
                    (None, Some(name)) => read_axis_init(mt, name, "Squeeze")?,
                    (Some(ax), None) => ax,
                    _ => {
                        return Err(onnx_err(
                            "Squeeze must specify axis [2] via input 1 or axes attr",
                        ));
                    }
                };
                if axes != [2] && axes != [-1] {
                    return Err(onnx_err("Squeeze must squeeze axis 2"));
                }
                after_pool = output(next)?;
            }
            other => {
                return Err(onnx_err(format!(
                    "rank-3 pool output requires Flatten or Squeeze before Gemm, got {other}"
                )));
            }
        }
    }
    Ok((
        TcnPool {
            kind,
            requant: TcnPoolRequant::QParams {
                input: cur_qp,
                output: pool_out_qp,
            },
        },
        after_pool,
        pool_out_qp,
    ))
}

pub(crate) fn parse_head_and_tail(
    mt: &mut Matcher<'_>,
    cur: &str,
    cur_qp: QParams,
    cur_channels: usize,
    out_val: &Value,
) -> Result<TcnHead, TcnError> {
    let dq = mt.sole(cur)?;
    if dq.op != "DequantizeLinear" || mt.qdq(dq)? != cur_qp {
        return Err(onnx_err("head must start with matching DequantizeLinear"));
    }
    let gemm = mt.sole(output(dq)?)?;
    if gemm.op != "Gemm" {
        return Err(onnx_err(format!("expected Gemm head, got {}", gemm.op)));
    }
    let mut trans_b = false;
    for a in &gemm.attrs {
        match a.name.as_str() {
            "transA" => {
                if attr_int(a, "Gemm")? != 0 {
                    return Err(onnx_err("Gemm: transA must be 0"));
                }
            }
            "transB" => match attr_int(a, "Gemm")? {
                0 => trans_b = false,
                1 => trans_b = true,
                _ => return Err(onnx_err("Gemm: transB must be 0 or 1")),
            },
            "alpha" => {
                if attr_float(a, "Gemm")? != 1.0 {
                    return Err(onnx_err("Gemm: alpha must be 1.0"));
                }
            }
            "beta" => {
                if attr_float(a, "Gemm")? != 1.0 {
                    return Err(onnx_err("Gemm: beta must be 1.0"));
                }
            }
            _ => {
                return Err(onnx_err(format!(
                    "Gemm: unsupported attribute {:?}",
                    a.name
                )));
            }
        }
    }
    let (wt, ws, wz) = mt.constant(mt.arg(gemm, 1)?, INT8)?;
    let [r, c] = wt.dims.as_slice() else {
        return Err(onnx_err("Gemm weight must be 2D"));
    };
    if *r <= 0 || *c <= 0 {
        return Err(onnx_err("Gemm weight dims must be positive"));
    }
    let raw_w = wt.ints()?;
    let (num_classes, in_c, weights) = if trans_b {
        (
            *r as usize,
            *c as usize,
            raw_w.into_iter().map(|v| v as i8).collect::<Vec<i8>>(),
        )
    } else {
        let (k, n) = (*r as usize, *c as usize);
        let mut w = Vec::with_capacity(n * k);
        for j in 0..n {
            for i in 0..k {
                w.push(raw_w[i * n + j] as i8);
            }
        }
        (n, k, w)
    };
    if in_c != cur_channels {
        return Err(TcnError::ShapeMismatch {
            context: "Gemm head in_channels",
            expected: cur_channels,
            actual: in_c,
        });
    }
    let biases = read_optional_bias(mt, gemm, num_classes, cur_qp.scale * ws)?;
    let hq = mt.sole(output(gemm)?)?;
    if hq.op != "QuantizeLinear" {
        return Err(onnx_err("Gemm head must feed QuantizeLinear"));
    }
    let head_out_qp = mt.qdq(hq)?;
    let tail = mt.sole(output(hq)?)?;
    match tail.op.as_str() {
        "ArgMax" => {
            let mut axis = 0i64;
            let mut keepdims = 1i64;
            for a in &tail.attrs {
                match a.name.as_str() {
                    "axis" => axis = attr_int(a, "ArgMax")?,
                    "keepdims" => keepdims = attr_int(a, "ArgMax")?,
                    "select_last_index" => {
                        if attr_int(a, "ArgMax")? != 0 {
                            return Err(onnx_err("ArgMax select_last_index must be 0"));
                        }
                    }
                    _ => return Err(onnx_err(format!("ArgMax: unsupported attr {:?}", a.name))),
                }
            }
            if axis != 1 && axis != -1 {
                return Err(onnx_err("ArgMax must reduce class axis 1"));
            }
            if output(tail)? != out_val.name.as_str() || out_val.elem != INT64 {
                return Err(onnx_err("ArgMax output must match INT64 graph output"));
            }
            let shape_ok = match (keepdims, out_val.shape.as_deref()) {
                (0, Some([b])) => ok_batch(b),
                (1, Some([b, Dim::Fixed(1)])) => ok_batch(b),
                _ => false,
            };
            if !shape_ok {
                return Err(onnx_err("ArgMax output shape does not match keepdims"));
            }
        }
        "DequantizeLinear" => {
            if mt.qdq(tail)? != head_out_qp
                || output(tail)? != out_val.name.as_str()
                || out_val.elem != FLOAT
            {
                return Err(onnx_err(
                    "logit tail DequantizeLinear must match FLOAT graph output",
                ));
            }
            let shape_ok = matches!(
                out_val.shape.as_deref(),
                Some([b, Dim::Fixed(n)]) if ok_batch(b) && *n == num_classes as i64
            );
            if !shape_ok {
                return Err(onnx_err(
                    "logit tail output shape must be [batch, num_classes]",
                ));
            }
        }
        other => {
            return Err(onnx_err(format!(
                "expected ArgMax or DequantizeLinear tail, got {other}"
            )));
        }
    }
    Ok(TcnHead {
        in_channels: in_c,
        num_classes,
        weights,
        biases,
        requant: TcnHeadRequant::StepTable {
            input: cur_qp,
            weight: QParams {
                scale: ws,
                zero: wz,
            },
            output: head_out_qp,
        },
    })
}
