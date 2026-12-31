#![doc = "Fail-closed ONNX model graph validation for pure-register silicon lowering."]

use std::collections::{BTreeMap, BTreeSet};

use crate::ImportError;
use crate::proto;
use crate::qparams::{label, refuse};
use crate::silicon_scale::{check_split_opset_attrs, exact_f32_mul, is_exact_f32_pow2};
use crate::tensor::{BOOL, FLOAT, INT8};

const UINT8: i32 = 2;

pub(crate) fn validate_silicon_model(model: &proto::Model) -> Result<(), ImportError> {
    let g = &model.graph;
    if g.name.trim().is_empty() {
        return Err(ImportError::Graph(
            "ONNX graph name must be non-empty".into(),
        ));
    }
    let default_opset = model
        .opsets
        .iter()
        .find(|(d, _)| d.is_empty() || d == "ai.onnx")
        .map(|(_, v)| *v)
        .unwrap_or(0);
    let mut defined: BTreeSet<&str> = BTreeSet::new();
    let mut elem_types: BTreeMap<&str, i32> = BTreeMap::new();
    for t in &g.initializers {
        if !t.name.is_empty() {
            defined.insert(t.name.as_str());
            elem_types.insert(t.name.as_str(), t.dtype);
        }
    }
    for v in &g.inputs {
        if !v.name.is_empty() {
            defined.insert(v.name.as_str());
            if v.elem != 0 {
                elem_types.insert(v.name.as_str(), v.elem);
            }
        }
    }
    for node in &g.nodes {
        for inp in &node.inputs {
            if !inp.is_empty() && !defined.contains(inp.as_str()) {
                return Err(ImportError::Graph(format!(
                    "node '{}' ({}) consumes '{}' before it is defined (not topologically ordered)",
                    node.name, node.op, inp
                )));
            }
        }
        let in_type = |idx: usize| -> Option<i32> {
            node.inputs
                .get(idx)
                .filter(|s| !s.is_empty())
                .and_then(|s| elem_types.get(s.as_str()).copied())
        };
        if node.op == "RMSNormalization" && default_opset < 23 {
            return Err(ImportError::Graph(format!(
                "RMSNormalization node '{}' requires ONNX opset >= 23, got opset {default_opset}",
                node.name
            )));
        }
        if matches!(node.op.as_str(), "Add" | "Mul" | "Div") {
            let t0 = in_type(0);
            let t1 = in_type(1);
            if (matches!(t0, Some(INT8 | UINT8)) || matches!(t1, Some(INT8 | UINT8)))
                && default_opset < 14
            {
                return Err(ImportError::Graph(format!(
                    "INT8/UINT8 {} node '{}' requires ONNX opset >= 14, got opset {default_opset}",
                    node.op, node.name
                )));
            }
            if let (Some(a), Some(b)) = (t0, t1)
                && a != b
            {
                return Err(ImportError::Graph(format!(
                    "{} node '{}' has mismatched input element types {a} and {b}",
                    node.op, node.name
                )));
            }
        }
        if node.op == "Relu" && matches!(in_type(0), Some(INT8 | UINT8)) && default_opset < 14 {
            return Err(ImportError::Graph(format!(
                "INT8/UINT8 Relu node '{}' requires ONNX opset >= 14, got opset {default_opset}",
                node.name
            )));
        }
        if node.op == "Split" {
            check_split_opset_attrs(node, default_opset)?;
        }
        if node.op == "Where" {
            if let Some(tc) = in_type(0)
                && tc != BOOL
            {
                return Err(ImportError::Graph(format!(
                    "Where node '{}' condition input must be BOOL ({BOOL}), got {tc}",
                    node.name
                )));
            }
            if let (Some(a), Some(b)) = (in_type(1), in_type(2))
                && a != b
            {
                return Err(ImportError::Graph(format!(
                    "Where node '{}' has mismatched branch element types {a} and {b}",
                    node.name
                )));
            }
        }
        let out_type = match node.op.as_str() {
            "QuantizeLinear" => Some(in_type(2).unwrap_or(UINT8)),
            "DequantizeLinear" => in_type(1),
            "QLinearMatMul" => in_type(7),
            "Where" => in_type(1).or_else(|| in_type(2)),
            "Split" | "Concat" | "Reshape" | "Transpose" | "Relu" | "Softmax"
            | "RMSNormalization" | "Add" | "Mul" | "Div" | "Floor" | "MatMul" | "Gemm" => {
                in_type(0)
            }
            _ => None,
        };
        for out in &node.outputs {
            if !out.is_empty() {
                defined.insert(out.as_str());
                if let Some(ty) = out_type {
                    elem_types.insert(out.as_str(), ty);
                }
            }
        }
    }
    for out in &g.outputs {
        if !out.name.is_empty() && !defined.contains(out.name.as_str()) {
            return Err(ImportError::Graph(format!(
                "graph output '{}' is not produced by any node or input",
                out.name
            )));
        }
    }
    Ok(())
}

pub(crate) fn validate_exact_float_scales(g: &proto::Graph) -> Result<(), ImportError> {
    let mut scalar_f32: BTreeMap<&str, f32> = BTreeMap::new();
    for t in &g.initializers {
        if t.dtype == FLOAT
            && (t.dims.is_empty() || t.dims == [1])
            && let Ok(vals) = t.floats()
            && vals.len() == 1
        {
            scalar_f32.insert(t.name.as_str(), vals[0]);
        }
    }
    let mut float_scales: BTreeMap<&str, f32> = BTreeMap::new();
    for node in &g.nodes {
        match node.op.as_str() {
            "DequantizeLinear" | "QuantizeLinear" => {
                if let Some(sname) = node.inputs.get(1).filter(|s| !s.is_empty())
                    && let Some(&s) = scalar_f32.get(sname.as_str())
                {
                    if s.is_finite() && s > 0.0 && !is_exact_f32_pow2(s) {
                        return refuse(format!(
                            "{}: float32 scale {s} is not an exact normal power-of-two with safe 2^24 headroom under SiliconOverflow::Exact; pass --modular-wrap to opt in to mod 2^W arithmetic",
                            label(node)
                        ));
                    }
                    if node.op == "DequantizeLinear"
                        && s.is_finite()
                        && s > 0.0
                        && let Some(out) = node.outputs.first().filter(|o| !o.is_empty())
                    {
                        float_scales.insert(out.as_str(), s);
                    }
                }
            }
            "Add" => {
                let s = node
                    .inputs
                    .first()
                    .and_then(|i| float_scales.get(i.as_str()).copied())
                    .or_else(|| {
                        node.inputs
                            .get(1)
                            .and_then(|i| float_scales.get(i.as_str()).copied())
                    });
                if let Some(sc) = s
                    && let Some(out) = node.outputs.first().filter(|o| !o.is_empty())
                {
                    float_scales.insert(out.as_str(), sc);
                }
            }
            "Floor" => {
                if let Some(out) = node.outputs.first().filter(|o| !o.is_empty()) {
                    float_scales.insert(out.as_str(), 1.0);
                }
            }
            "MatMul" | "Gemm" => {
                let sa = node
                    .inputs
                    .first()
                    .and_then(|s| float_scales.get(s.as_str()).copied());
                let sb = node
                    .inputs
                    .get(1)
                    .and_then(|s| float_scales.get(s.as_str()).copied());
                if let (Some(a), Some(b)) = (sa, sb) {
                    let Some(prod) = exact_f32_mul(a, b) else {
                        return refuse(format!(
                            "{}: float32 scale product {a} * {b} cannot be proved exact and normal under SiliconOverflow::Exact; pass --modular-wrap to opt in to mod 2^W arithmetic",
                            label(node)
                        ));
                    };
                    if let Some(out) = node.outputs.first().filter(|o| !o.is_empty()) {
                        float_scales.insert(out.as_str(), prod);
                    }
                }
            }
            "Transpose" | "Reshape" | "Split" | "Concat" | "Relu" => {
                if let Some(s) = node
                    .inputs
                    .first()
                    .and_then(|i| float_scales.get(i.as_str()).copied())
                {
                    for out in &node.outputs {
                        if !out.is_empty() {
                            float_scales.insert(out.as_str(), s);
                        }
                    }
                }
            }
            "Where" => {
                let s = node
                    .inputs
                    .get(1)
                    .and_then(|i| float_scales.get(i.as_str()).copied())
                    .or_else(|| {
                        node.inputs
                            .get(2)
                            .and_then(|i| float_scales.get(i.as_str()).copied())
                    });
                if let Some(sc) = s
                    && let Some(out) = node.outputs.first().filter(|o| !o.is_empty())
                {
                    float_scales.insert(out.as_str(), sc);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
