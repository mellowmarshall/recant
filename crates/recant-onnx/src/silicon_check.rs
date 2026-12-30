#![doc = "ONNX graph validation, exact overflow/saturation checks, modular weight reduction, and CSD decomposition."]

use std::collections::{BTreeMap, BTreeSet};

use crate::ImportError;
use crate::emit_linear::acc_range_for;
use crate::linear::{LinearLayer, LinearRequant};
use crate::proto;
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN};
use crate::revnet::RevNet;
use crate::silicon::SiliconOverflow;
use crate::tensor::{BOOL, INT8};

const UINT8: i32 = 2;

pub(crate) type LayerOffset = (i32, i32, bool);
pub(crate) type BranchOffsets = (Vec<LayerOffset>, Vec<LayerOffset>);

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

#[doc = "Reduce a constant integer weight modulo `2^width` into its canonical signed representative `[-2^(width-1), 2^(width-1)-1]`."]
pub(crate) fn reduce_mod_signed(wf: i32, width: usize) -> i32 {
    if width >= 32 {
        return wf;
    }
    let mask = (1u32 << width) - 1;
    let low = (wf as u32) & mask;
    if low == 0 {
        return 0;
    }
    let half = 1u32 << (width - 1);
    if low >= half {
        (i64::from(low) - (1i64 << width)) as i32
    } else {
        low as i32
    }
}

#[doc = "Decompose a canonical signed modular weight into minimal Canonical Signed Digit (CSD) `(sign, shift)` terms."]
pub(crate) fn csd_terms(w_mod: i32, width: usize) -> Vec<(i8, u32)> {
    if w_mod == 0 {
        return Vec::new();
    }
    let neg = w_mod < 0;
    let mut mag = u64::from(w_mod.unsigned_abs());
    let mut terms = Vec::new();
    let mut shift = 0u32;
    while mag > 0 && (shift as usize) < width {
        if (mag & 1) == 0 {
            mag >>= 1;
        } else {
            let digit: i8 = if (mag & 3) == 3 {
                mag = (mag + 1) >> 1;
                -1
            } else {
                mag = (mag - 1) >> 1;
                1
            };
            terms.push((if neg { -digit } else { digit }, shift));
        }
        shift += 1;
    }
    terms
}

pub(crate) fn min_signed_width(lo: i64, hi: i64) -> usize {
    for w in 1..=32usize {
        let min_w = -(1i64 << (w - 1));
        let max_w = (1i64 << (w - 1)) - 1;
        if lo >= min_w && hi <= max_w {
            return w;
        }
    }
    33
}

pub(crate) fn check_chain_overflow(
    layers: &[LinearLayer],
    offsets: &[LayerOffset],
    width: usize,
    in_range: (i32, i32),
    overflow: SiliconOverflow,
    base_layer_idx: usize,
) -> Result<(i32, i32), ImportError> {
    if overflow == SiliconOverflow::ModularWrap {
        return Ok((QMIN, QMAX));
    }
    let mut cur_range = in_range;
    for (local_idx, (l, &(_eff_za, eff_zy, relu))) in layers.iter().zip(offsets).enumerate() {
        let layer_idx = base_layer_idx + local_idx;
        let (acc_lo, acc_hi) = acc_range_for(l, cur_range, layer_idx)?;
        let req_acc = min_signed_width(i64::from(acc_lo), i64::from(acc_hi));
        if req_acc > width {
            return refuse(format!(
                "layer {layer_idx} accumulator range [{acc_lo}, {acc_hi}] overflows signed {width}-bit register (requires width >= {req_acc}); pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        let (post_lo, post_hi) = if relu {
            (acc_lo.max(0), acc_hi.max(0))
        } else {
            (acc_lo, acc_hi)
        };
        let reg_lo = i64::from(post_lo) + i64::from(eff_zy);
        let reg_hi = i64::from(post_hi) + i64::from(eff_zy);
        let req_reg = min_signed_width(reg_lo, reg_hi);
        if req_reg > width {
            return refuse(format!(
                "layer {layer_idx} output range [{reg_lo}, {reg_hi}] overflows signed {width}-bit register (requires width >= {req_reg}); pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        let q_lo = i64::from(post_lo) + i64::from(l.zy);
        let q_hi = i64::from(post_hi) + i64::from(l.zy);
        if !matches!(l.requant, LinearRequant::Exact)
            && (q_lo < i64::from(QMIN) || q_hi > i64::from(QMAX))
        {
            return refuse(format!(
                "layer {layer_idx} quantized output range [{q_lo}, {q_hi}] saturates ONNX int8 [{QMIN}, {QMAX}]; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        let next_lo = i32::try_from(q_lo).map_err(|_| ImportError::Range {
            layer: layer_idx,
            lo: q_lo,
            hi: q_hi,
        })?;
        let next_hi = i32::try_from(q_hi).map_err(|_| ImportError::Range {
            layer: layer_idx,
            lo: q_lo,
            hi: q_hi,
        })?;
        cur_range = (next_lo, next_hi);
    }
    Ok(cur_range)
}

pub(crate) fn check_revnet_overflow(
    net: &RevNet,
    branch_offsets: &[BranchOffsets],
    width: usize,
    in_range: (i32, i32),
    overflow: SiliconOverflow,
) -> Result<(), ImportError> {
    if overflow == SiliconOverflow::ModularWrap {
        return Ok(());
    }
    let mut s1_range = in_range;
    let mut s2_range = in_range;
    let mut base_idx = 0usize;
    for (bi, (blk, (f_off, g_off))) in net.blocks.iter().zip(branch_offsets).enumerate() {
        let (df_lo, df_hi) =
            check_chain_overflow(&blk.f.layers, f_off, width, s2_range, overflow, base_idx)?;
        base_idx += blk.f.layers.len();
        let next_s1_lo = i64::from(s1_range.0) + i64::from(df_lo);
        let next_s1_hi = i64::from(s1_range.1) + i64::from(df_hi);
        if next_s1_lo < i64::from(QMIN) || next_s1_hi > i64::from(QMAX) {
            return refuse(format!(
                "RevNet block {bi} stream s1 range [{next_s1_lo}, {next_s1_hi}] exceeds ONNX int8 [{QMIN}, {QMAX}] after residual addition; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        let req_s1 = min_signed_width(next_s1_lo, next_s1_hi);
        if req_s1 > width {
            return refuse(format!(
                "RevNet block {bi} stream s1 range [{next_s1_lo}, {next_s1_hi}] overflows signed {width}-bit register (requires width >= {req_s1}); pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        s1_range = (next_s1_lo as i32, next_s1_hi as i32);

        let (dg_lo, dg_hi) =
            check_chain_overflow(&blk.g.layers, g_off, width, s1_range, overflow, base_idx)?;
        base_idx += blk.g.layers.len();
        let next_s2_lo = i64::from(s2_range.0) + i64::from(dg_lo);
        let next_s2_hi = i64::from(s2_range.1) + i64::from(dg_hi);
        if next_s2_lo < i64::from(QMIN) || next_s2_hi > i64::from(QMAX) {
            return refuse(format!(
                "RevNet block {bi} stream s2 range [{next_s2_lo}, {next_s2_hi}] exceeds ONNX int8 [{QMIN}, {QMAX}] after residual addition; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        let req_s2 = min_signed_width(next_s2_lo, next_s2_hi);
        if req_s2 > width {
            return refuse(format!(
                "RevNet block {bi} stream s2 range [{next_s2_lo}, {next_s2_hi}] overflows signed {width}-bit register (requires width >= {req_s2}); pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        s2_range = (next_s2_lo as i32, next_s2_hi as i32);
    }
    Ok(())
}
