#![doc = "Typed QDQ/dtype transition and attribute validators for ONNX attention parsing."]

use crate::ImportError;
use crate::graph::QParams;
use crate::proto::Node;
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::tensor::{FLOAT, INT8};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ValKind {
    Int8(Option<QParams>),
    Float(Option<QParams>),
}

pub(crate) fn check_transpose(n: &Node, rank: usize) -> Result<(), ImportError> {
    let mut perm = None;
    for a in &n.attrs {
        match a.name.as_str() {
            "perm" => perm = Some(a.ints.as_slice()),
            _ => return Err(attr(n, &a.name, "unsupported Transpose attribute")),
        }
    }
    let want: &[i64] = if rank == 3 { &[0, 2, 1] } else { &[1, 0] };
    if perm != Some(want) {
        return Err(attr(
            n,
            "perm",
            "attention Transpose perm does not match tensor rank",
        ));
    }
    Ok(())
}

pub(crate) fn check_softmax(n: &Node, rank: usize) -> Result<(), ImportError> {
    let last = (rank - 1) as i64;
    for a in &n.attrs {
        match a.name.as_str() {
            "axis"
                if (a.i == Some(-1) || a.i == Some(last))
                    && !a.other
                    && a.f.is_none()
                    && a.s.is_none()
                    && a.ints.is_empty() => {}
            _ => {
                return Err(attr(
                    n,
                    &a.name,
                    "attention Softmax requires last-dimension axis",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn scalar_factor(mt: &Matcher<'_>, name: &str) -> Result<f32, ImportError> {
    if let Ok(t) = mt.init(name) {
        if !t.dims.is_empty() && t.dims != [1] {
            return Err(ImportError::Shape {
                tensor: t.name.clone(),
                dims: t.dims.clone(),
            });
        }
        let fs = t.floats()?;
        if let [v] = fs.as_slice()
            && v.is_finite()
            && *v > 0.0
        {
            return Ok(*v);
        }
        return refuse(format!(
            "scale tensor {name:?} must be a positive scalar float"
        ));
    }
    refuse(format!("scale input {name:?} is not a scalar initializer"))
}

pub(crate) fn check_q_match(
    n: &Node,
    got: QParams,
    expect: Option<QParams>,
    role: &str,
) -> Result<(), ImportError> {
    if let Some(exp) = expect
        && got != exp
    {
        return refuse(format!("{} {role} params differ from producer", label(n)));
    }
    Ok(())
}

pub(crate) fn enter_input<'g>(
    mt: &mut Matcher<'g>,
    v: &'g str,
    elem: i32,
) -> Result<(&'g str, ValKind), ImportError> {
    match elem {
        FLOAT => {
            let n = mt.sole(v)?;
            if n.op != "QuantizeLinear" || n.inputs[0] != v {
                return refuse(format!(
                    "float input {v:?} is read by {}, not QuantizeLinear",
                    label(n)
                ));
            }
            Ok((output(n)?, ValKind::Int8(Some(mt.qdq(n)?))))
        }
        INT8 => Ok((v, ValKind::Int8(None))),
        _ => Err(ImportError::Dtype {
            tensor: v.to_string(),
            dtype: elem,
        }),
    }
}

pub(crate) fn to_float<'g>(
    mt: &mut Matcher<'g>,
    v: &'g str,
    kind: ValKind,
) -> Result<(&'g str, QParams), ImportError> {
    let ValKind::Int8(exp) = kind else {
        return refuse(format!(
            "expected int8 tensor before DequantizeLinear: {v:?}"
        ));
    };
    let dq = mt.sole(v)?;
    if dq.op != "DequantizeLinear" || dq.inputs[0] != v {
        return refuse(format!(
            "expected DequantizeLinear on {v:?}, got {}",
            label(dq)
        ));
    }
    let q = mt.qdq(dq)?;
    check_q_match(dq, q, exp, "input")?;
    Ok((output(dq)?, q))
}

pub(crate) fn ensure_float<'g>(
    mt: &mut Matcher<'g>,
    v: &'g str,
    kind: ValKind,
) -> Result<(&'g str, QParams), ImportError> {
    match kind {
        ValKind::Float(Some(q)) => Ok((v, q)),
        ValKind::Float(None) => refuse(format!("float tensor {v:?} missing quantization params")),
        ValKind::Int8(_) => to_float(mt, v, kind),
    }
}

pub(crate) fn require_int8(v: &str, kind: ValKind) -> Result<Option<QParams>, ImportError> {
    match kind {
        ValKind::Int8(q) => Ok(q),
        ValKind::Float(_) => refuse(format!("expected int8 tensor, got float {v:?}")),
    }
}

pub(crate) fn exit_output<'g>(
    mt: &mut Matcher<'g>,
    v: &'g str,
    kind: ValKind,
    out_name: &str,
    out_elem: i32,
) -> Result<(), ImportError> {
    match (out_elem, kind) {
        (INT8, ValKind::Int8(_)) => {
            if v != out_name || !mt.live(v).is_empty() {
                return refuse(format!(
                    "tensor {v:?} does not match int8 graph output {out_name:?}"
                ));
            }
            Ok(())
        }
        (FLOAT, ValKind::Float(_)) => {
            if v != out_name || !mt.live(v).is_empty() {
                return refuse(format!(
                    "tensor {v:?} does not match float graph output {out_name:?}"
                ));
            }
            Ok(())
        }
        (FLOAT, ValKind::Int8(_)) => {
            let (f, _) = to_float(mt, v, kind)?;
            if f != out_name || !mt.live(f).is_empty() {
                return refuse(format!(
                    "tail DequantizeLinear output {f:?} does not match graph output {out_name:?}"
                ));
            }
            Ok(())
        }
        (INT8, ValKind::Float(_)) => refuse(format!(
            "float tensor {v:?} cannot feed int8 graph output {out_name:?}"
        )),
        _ => Err(ImportError::Dtype {
            tensor: out_name.to_string(),
            dtype: out_elem,
        }),
    }
}

pub(crate) fn check_all_used(mt: &Matcher<'_>) -> Result<(), ImportError> {
    if let Some(i) = mt.used.iter().position(|u| !u) {
        return refuse(format!(
            "{} is not on the matched graph",
            label(&mt.g.nodes[i])
        ));
    }
    Ok(())
}
