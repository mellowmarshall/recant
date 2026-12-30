#![doc = "Fail-closed ONNX model graph validation for pure-register silicon lowering."]

use std::collections::{BTreeMap, BTreeSet};

use crate::ImportError;
use crate::proto;
use crate::silicon_scale::check_split_opset_attrs;
use crate::tensor::{BOOL, INT8};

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
