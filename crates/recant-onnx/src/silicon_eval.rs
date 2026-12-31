#![doc = "Exact modular bit-width reference evaluator and parameter folding for ONNX silicon macros."]

use crate::ImportError;
use crate::emit_linear::validate_linear_chain;
use crate::linear::{LinearLayer, LinearRequant};
use crate::qparams::refuse;
use crate::silicon::{SiliconKind, SiliconProgram};
use crate::silicon_attn::{eval_rev_attention_modular, eval_rev_transformer_modular};
use crate::silicon_emit::check_bounds;

pub(crate) const fn width_mask(width: usize) -> u32 {
    if width >= 32 {
        u32::MAX
    } else {
        (1u32 << width) - 1
    }
}

pub(crate) const fn relu_modular(x: u32, width: usize) -> u32 {
    if width <= 1 {
        return 0;
    }
    let v = x & width_mask(width);
    let sign_bit = 1u32 << (width - 1);
    if (v & sign_bit) != 0 { 0 } else { v }
}

pub(crate) fn layer_relu(rq: LinearRequant) -> Result<bool, ImportError> {
    match rq {
        LinearRequant::Exact => Ok(false),
        LinearRequant::Shift { shift: 0, relu } => Ok(relu),
        LinearRequant::StepTable { s_f32: 1.0, relu } => Ok(relu),
        other => refuse(format!(
            "pure-register silicon lowering requires unit requantization scale (s_a * s_w == s_y), got {other:?}"
        )),
    }
}

pub(crate) fn fits_signed_width(val: i32, width: usize) -> bool {
    if width >= 32 {
        return true;
    }
    let lo = -(1i64 << (width - 1));
    let hi = (1i64 << (width - 1)) - 1;
    let v = i64::from(val);
    v >= lo && v <= hi
}

pub(crate) fn folded_silicon_layer(
    l: &LinearLayer,
    eff_za: i32,
    layer_idx: usize,
) -> Result<(Vec<i32>, Vec<i32>), ImportError> {
    let Some(nk) = l.n.checked_mul(l.k) else {
        return refuse(format!("linear layer {layer_idx} dimensions overflow"));
    };
    if l.k == 0 || l.n == 0 || l.w.len() != nk || l.bias.len() != l.n {
        return refuse(format!(
            "linear layer {layer_idx} has malformed weight or bias dimensions"
        ));
    }
    let w: Vec<i32> = l.w.iter().map(|&raw| raw - l.zw).collect();
    let za = i64::from(eff_za);
    let mut b = Vec::with_capacity(l.n);
    for j in 0..l.n {
        let mut fold = i64::from(l.bias[j]);
        let row = j * l.k;
        for i in 0..l.k {
            let term = za
                .checked_mul(i64::from(w[row + i]))
                .ok_or(ImportError::Range {
                    layer: layer_idx,
                    lo: i64::MIN,
                    hi: i64::MAX,
                })?;
            fold = fold.checked_sub(term).ok_or(ImportError::Range {
                layer: layer_idx,
                lo: i64::MIN,
                hi: i64::MAX,
            })?;
        }
        let folded_b = i32::try_from(fold).map_err(|_| ImportError::Range {
            layer: layer_idx,
            lo: fold,
            hi: fold,
        })?;
        b.push(folded_b);
    }
    Ok((w, b))
}

pub(crate) fn chain_offsets(
    layers: &[LinearLayer],
    width: usize,
) -> Result<Vec<(i32, i32, bool)>, ImportError> {
    let mut out = Vec::with_capacity(layers.len());
    let mut prev_stripped_zy = false;
    for (idx, l) in layers.iter().enumerate() {
        let relu = layer_relu(l.requant)?;
        if relu && width < 2 {
            return refuse("ReLU silicon lowering requires register width >= 2".into());
        }
        let eff_za = if prev_stripped_zy { 0 } else { l.za };
        let next_cancels = idx + 1 < layers.len() && layers[idx + 1].za == l.zy;
        let eff_zy = if next_cancels { 0 } else { l.zy };
        if eff_zy != 0 && !fits_signed_width(eff_zy, width) {
            return refuse(format!(
                "layer {idx} output zero point {} does not fit signed {width}-bit register",
                eff_zy
            ));
        }
        out.push((eff_za, eff_zy, relu));
        prev_stripped_zy = next_cancels;
    }
    Ok(out)
}

#[doc = "Evaluate a linear layer chain in exact `width`-bit modular two's-complement arithmetic."]
pub fn eval_chain_modular(
    layers: &[LinearLayer],
    x: &[u32],
    width: usize,
) -> Result<Vec<u32>, ImportError> {
    if width == 0 || width > 32 {
        return refuse(format!(
            "silicon register width {width} is out of range 1..=32"
        ));
    }
    if layers.is_empty() {
        return refuse("empty linear layer chain".into());
    }
    let total_taps = validate_linear_chain(layers, layers[0].tokens)?;
    let offsets = chain_offsets(layers, width)?;
    let expected_in = layers[0]
        .tokens
        .checked_mul(layers[0].k)
        .ok_or_else(|| ImportError::Graph("input dimension overflow".into()))?;
    let last = layers.len() - 1;
    let out_len = layers[last]
        .tokens
        .checked_mul(layers[last].n)
        .ok_or_else(|| ImportError::Graph("output dimension overflow".into()))?;
    let mut total_vars = expected_in
        .checked_add(out_len)
        .ok_or_else(|| ImportError::Graph("variable count overflow".into()))?;
    for l in layers.iter().take(last) {
        let h_len = l
            .tokens
            .checked_mul(l.n)
            .ok_or_else(|| ImportError::Graph("hidden dimension overflow".into()))?;
        total_vars = total_vars
            .checked_add(h_len)
            .ok_or_else(|| ImportError::Graph("variable count overflow".into()))?;
    }
    let max_relu_temps = layers
        .iter()
        .zip(&offsets)
        .filter(|(_, (_, _, relu))| *relu)
        .map(|(l, _)| l.tokens.saturating_mul(l.n))
        .max()
        .unwrap_or(0);
    total_vars = total_vars
        .checked_add(max_relu_temps)
        .ok_or_else(|| ImportError::Graph("variable count overflow".into()))?;
    check_bounds(layers.len(), total_taps, total_vars)?;
    if x.len() != expected_in {
        return refuse(format!(
            "input length {} does not match expected {}",
            x.len(),
            expected_in
        ));
    }
    let mask = width_mask(width);
    let mut cur: Vec<u32> = x.iter().map(|&v| v & mask).collect();
    for (idx, (l, &(eff_za, eff_zy, relu))) in layers.iter().zip(&offsets).enumerate() {
        let (wf, bf_pre) = folded_silicon_layer(l, eff_za, idx)?;
        let mut next = Vec::with_capacity(l.tokens * l.n);
        for tok in 0..l.tokens {
            let base = tok * l.k;
            for (j, &bias_pre) in bf_pre.iter().enumerate() {
                let mut acc = (bias_pre as u32) & mask;
                let row = j * l.k;
                for i in 0..l.k {
                    let prod = cur[base + i].wrapping_mul(wf[row + i] as u32);
                    acc = acc.wrapping_add(prod) & mask;
                }
                let post = if relu {
                    relu_modular(acc, width).wrapping_add(eff_zy as u32) & mask
                } else {
                    acc.wrapping_add(eff_zy as u32) & mask
                };
                next.push(post);
            }
        }
        cur = next;
    }
    Ok(cur)
}

fn check_store(prog: &SiliconProgram, store: &[u32]) -> Result<(), ImportError> {
    if store.len() != prog.vars.len() {
        return refuse(format!(
            "store length {} does not match {} declared variables",
            store.len(),
            prog.vars.len()
        ));
    }
    let mask = prog.mask();
    for idx in prog.zero_indices() {
        if (store[idx] & mask) != 0 {
            return refuse(format!(
                "zero-initialized variable {} is non-zero ({})",
                prog.vars[idx],
                store[idx] & mask
            ));
        }
    }
    Ok(())
}

pub(crate) fn eval_program_dir(
    prog: &SiliconProgram,
    store: &[u32],
    inverse: bool,
) -> Result<Vec<u32>, ImportError> {
    check_store(prog, store)?;
    let mask = prog.mask();
    let mut out: Vec<u32> = store.iter().map(|&v| v & mask).collect();
    match &prog.kind {
        SiliconKind::Linear(layers) => {
            let delta = eval_chain_modular(layers, &out[prog.input_vars.clone()], prog.width)?;
            for (slot, dv) in out[prog.output_vars.clone()].iter_mut().zip(delta) {
                *slot = if inverse {
                    slot.wrapping_sub(dv)
                } else {
                    slot.wrapping_add(dv)
                } & mask;
            }
        }
        SiliconKind::RevNet(net) => {
            let (s, d) = (net.tokens, net.stream_width);
            let mut s1 = Vec::with_capacity(s * d);
            let mut s2 = Vec::with_capacity(s * d);
            for tok in 0..s {
                let base = tok * 2 * d;
                s1.extend_from_slice(&out[base..base + d]);
                s2.extend_from_slice(&out[base + d..base + 2 * d]);
            }
            if inverse {
                for blk in net.blocks.iter().rev() {
                    let dg = eval_chain_modular(&blk.g.layers, &s1, prog.width)?;
                    for (b, dv) in s2.iter_mut().zip(dg) {
                        *b = b.wrapping_sub(dv) & mask;
                    }
                    let df = eval_chain_modular(&blk.f.layers, &s2, prog.width)?;
                    for (a, dv) in s1.iter_mut().zip(df) {
                        *a = a.wrapping_sub(dv) & mask;
                    }
                }
            } else {
                for blk in &net.blocks {
                    let df = eval_chain_modular(&blk.f.layers, &s2, prog.width)?;
                    for (a, dv) in s1.iter_mut().zip(df) {
                        *a = a.wrapping_add(dv) & mask;
                    }
                    let dg = eval_chain_modular(&blk.g.layers, &s1, prog.width)?;
                    for (b, dv) in s2.iter_mut().zip(dg) {
                        *b = b.wrapping_add(dv) & mask;
                    }
                }
            }
            for tok in 0..s {
                let base = tok * 2 * d;
                out[base..base + d].copy_from_slice(&s1[tok * d..(tok + 1) * d]);
                out[base + d..base + 2 * d].copy_from_slice(&s2[tok * d..(tok + 1) * d]);
            }
        }
        SiliconKind::RevAttention(attn) => {
            let delta =
                eval_rev_attention_modular(attn, &out[prog.input_vars.clone()], prog.width)?;
            for (slot, dv) in out[prog.output_vars.clone()].iter_mut().zip(delta) {
                *slot = if inverse {
                    slot.wrapping_sub(dv)
                } else {
                    slot.wrapping_add(dv)
                } & mask;
            }
        }
        SiliconKind::RevTransformer(net) => {
            let res = eval_rev_transformer_modular(
                net,
                &out[prog.input_vars.clone()],
                prog.width,
                inverse,
            )?;
            out[prog.output_vars.clone()].copy_from_slice(&res);
        }
    }
    Ok(out)
}
