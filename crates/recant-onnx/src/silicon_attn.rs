#![doc = "Pure-register reversible ReLU self-attention and two-stream reversible Transformer block IR and evaluators."]

use crate::ImportError;
use crate::emit_linear::validate_linear_chain;
use crate::graph::QParams;
use crate::linear::LinearLayer;
use crate::qparams::refuse;
use crate::silicon_eval::{
    eval_chain_modular, fits_signed_width, folded_silicon_layer, layer_relu, relu_modular,
    width_mask,
};

#[doc = "Quantized pure-register ReLU self-attention block with optional causal mask, power-of-two shifts, and `Wo`."]
#[derive(Clone, Debug, PartialEq)]
pub struct SiliconRevAttention {
    #[doc = "Sequence length `S`."]
    pub seq_len: usize,
    #[doc = "Input feature width `d_in`."]
    pub d_in: usize,
    #[doc = "Combined query/key projection width `d_qk` (`d_qk % num_heads == 0`)."]
    pub d_qk: usize,
    #[doc = "Combined value projection width `d_v` (`d_v % num_heads == 0`)."]
    pub d_v: usize,
    #[doc = "Number of attention heads `H >= 1`."]
    pub num_heads: usize,
    #[doc = "Whether upper-triangular attention pairs (`j > i`) are masked to zero."]
    pub causal: bool,
    #[doc = "Exact power-of-two right shift applied to non-negative `ReLU(Q * K^T)` scores."]
    pub score_shift: u8,
    #[doc = "True when ONNX semantics for `score_shift` use exact floor/integer division (`>> k`)."]
    pub score_shift_exact_floor: bool,
    #[doc = "True when `Q * K^T` scores pass through `QLinearMatMul` (INT8 saturation boundary)."]
    pub scores_quantized_i8: bool,
    #[doc = "Optional INT8 zero point if `A = ReLU(S) >> score_shift` is quantized before `A * V`."]
    pub score_quant_zp: Option<i32>,
    #[doc = "Exact power-of-two arithmetic right shift applied to `A * V` context before `Wo` or output."]
    pub ctx_shift: u8,
    #[doc = "True when ONNX semantics for `ctx_shift` use exact floor division."]
    pub ctx_shift_exact_floor: bool,
    #[doc = "True when `Ctx` passes through `QuantizeLinear` into INT8."]
    pub ctx_quantized: bool,
    #[doc = "Zero point of the attention context tensor `Ctx`."]
    pub ctx_zp: i32,
    #[doc = "Exact power-of-two arithmetic right shift applied after `Wo` (0 when absent)."]
    pub out_shift: u8,
    #[doc = "True when ONNX semantics for `out_shift` use exact floor division."]
    pub out_shift_exact_floor: bool,
    #[doc = "True when every contributing float32 scale and intermediate scale product/quotient is an exact normal positive power of two."]
    pub float_scales_exact_pow2: bool,
    #[doc = "True when the attention block executes any projection, bilinear matmul, or shift in float32."]
    pub uses_float_path: bool,
    #[doc = "Query projection `W_Q` (`d_in -> d_qk`)."]
    pub wq: LinearLayer,
    #[doc = "Key projection `W_K` (`d_in -> d_qk`)."]
    pub wk: LinearLayer,
    #[doc = "Value projection `W_V` (`d_in -> d_v`)."]
    pub wv: LinearLayer,
    #[doc = "Optional output projection `W_O` (`d_v -> d_out`)."]
    pub wo: Option<LinearLayer>,
}

impl SiliconRevAttention {
    #[doc = "Output feature width per token."]
    pub fn d_out(&self) -> usize {
        self.wo.as_ref().map_or(self.d_v, |w| w.n)
    }

    #[doc = "Number of active `(i, j)` pairs per head (upper triangle omitted when causal)."]
    pub fn active_pairs_per_head(&self) -> usize {
        if self.causal {
            self.seq_len * (self.seq_len + 1) / 2
        } else {
            self.seq_len * self.seq_len
        }
    }

    #[doc = "Total linear projection layers inside this attention block (`3` or `4`)."]
    pub fn layer_count(&self) -> usize {
        3 + usize::from(self.wo.is_some())
    }
}

#[doc = "One two-stream reversible Transformer block: `x1' = x1 + RevReLUAttn(x2)`, `x2' = x2 + RevFFN(x1')`."]
#[derive(Clone, Debug, PartialEq)]
pub struct SiliconRevTransformerBlock {
    #[doc = "Stream-1 reversible ReLU self-attention update applied to stream 2."]
    pub attention: SiliconRevAttention,
    #[doc = "Stream-2 two-layer feed-forward update (`ffn[0]` with ReLU, `ffn[1]` linear) applied to updated stream 1."]
    pub ffn: [LinearLayer; 2],
    #[doc = "True when every contributing float32 scale in the FFN branch is an exact normal positive power of two."]
    pub ffn_scales_exact_pow2: bool,
    #[doc = "True when the FFN branch executes in float32 QDQ."]
    pub ffn_uses_float: bool,
}

#[doc = "A stack of pure-register two-stream reversible Transformer blocks over `[seq_len, 2 * stream_width]`."]
#[derive(Clone, Debug, PartialEq)]
pub struct SiliconRevTransformer {
    #[doc = "Sequence length `S`."]
    pub seq_len: usize,
    #[doc = "Feature width `D` of each stream (total width is `2 * D`)."]
    pub stream_width: usize,
    #[doc = "Reversible Transformer blocks in forward order."]
    pub blocks: Vec<SiliconRevTransformerBlock>,
    #[doc = "Optional head `QuantizeLinear` parameters."]
    pub input: Option<QParams>,
    #[doc = "Optional tail `DequantizeLinear` parameters."]
    pub output: Option<QParams>,
}

pub(crate) const fn asr_modular(x: u32, shift: u8, width: usize) -> u32 {
    let mask = width_mask(width);
    let v = x & mask;
    let k = shift as usize;
    if k == 0 {
        return v;
    }
    let sign = if width >= 32 {
        (v >> 31) != 0
    } else {
        ((v >> (width - 1)) & 1) != 0
    };
    if k >= width {
        return if sign { mask } else { 0 };
    }
    let shifted = v >> k;
    if sign {
        (shifted | (u32::MAX << (width - k))) & mask
    } else {
        shifted & mask
    }
}

pub(crate) const fn relu_shift_modular(x: u32, shift: u8, width: usize) -> u32 {
    let r = relu_modular(x, width);
    let k = shift as usize;
    if k >= width.saturating_sub(1) {
        0
    } else {
        r >> k
    }
}

pub(crate) fn validate_rev_attention(
    attn: &SiliconRevAttention,
    width: usize,
) -> Result<usize, ImportError> {
    if !(2..=32).contains(&width) {
        return refuse(format!(
            "reversible ReLU attention requires register width in 2..=32, got {width}"
        ));
    }
    if attn.seq_len == 0 || attn.d_in == 0 || attn.d_qk == 0 || attn.d_v == 0 || attn.num_heads == 0
    {
        return refuse("attention dimensions and num_heads must be positive".into());
    }
    if !attn.d_qk.is_multiple_of(attn.num_heads) || !attn.d_v.is_multiple_of(attn.num_heads) {
        return refuse(format!(
            "attention dimensions (d_qk={}, d_v={}) must be divisible by num_heads={}",
            attn.d_qk, attn.d_v, attn.num_heads
        ));
    }
    if attn.score_shift > 30 || attn.ctx_shift > 30 || attn.out_shift > 30 {
        return refuse("attention shift exceeds maximum supported shift 30".into());
    }
    if attn.wo.is_none() && attn.out_shift != 0 {
        return refuse("out_shift requires Wo output projection".into());
    }
    let mut total_taps = 0usize;
    for (tag, l, want_n) in [
        ("Q", &attn.wq, attn.d_qk),
        ("K", &attn.wk, attn.d_qk),
        ("V", &attn.wv, attn.d_v),
    ] {
        let taps = validate_linear_chain(std::slice::from_ref(l), attn.seq_len)?;
        if l.k != attn.d_in || l.n != want_n {
            return refuse(format!(
                "attention {tag} projection shape {}->{} does not match {}->{want_n}",
                l.k, l.n, attn.d_in
            ));
        }
        if layer_relu(l.requant)? {
            return refuse(format!("attention {tag} projection cannot fuse ReLU"));
        }
        total_taps = total_taps
            .checked_add(taps)
            .ok_or_else(|| ImportError::Graph("attention tap count overflow".into()))?;
    }
    if let Some(wo) = &attn.wo {
        let taps = validate_linear_chain(std::slice::from_ref(wo), attn.seq_len)?;
        if wo.k != attn.d_v {
            return refuse(format!(
                "attention Wo input width {} does not match d_v={}",
                wo.k, attn.d_v
            ));
        }
        if wo.za != attn.ctx_zp {
            return refuse(format!(
                "attention Wo input zero point {} does not match context zero point {}",
                wo.za, attn.ctx_zp
            ));
        }
        if layer_relu(wo.requant)? {
            return refuse("attention Wo projection cannot fuse ReLU".into());
        }
        if wo.zy != 0 && !fits_signed_width(wo.zy, width) {
            return refuse(format!(
                "attention Wo output zero point {} does not fit signed {width}-bit register",
                wo.zy
            ));
        }
        total_taps = total_taps
            .checked_add(taps)
            .ok_or_else(|| ImportError::Graph("attention tap count overflow".into()))?;
    } else if attn.ctx_zp != 0 && !fits_signed_width(attn.ctx_zp, width) {
        return refuse(format!(
            "attention context zero point {} does not fit signed {width}-bit register",
            attn.ctx_zp
        ));
    }
    Ok(total_taps)
}

fn eval_affine_centered(
    l: &LinearLayer,
    eff_za: i32,
    eff_zy: i32,
    x: &[u32],
    width: usize,
    idx: usize,
) -> Result<Vec<u32>, ImportError> {
    let (wf, bf) = folded_silicon_layer(l, eff_za, idx)?;
    let mask = width_mask(width);
    let mut out = Vec::with_capacity(l.tokens * l.n);
    for tok in 0..l.tokens {
        let base = tok * l.k;
        for (j, &bias) in bf.iter().enumerate() {
            let mut acc = (bias as u32) & mask;
            let row = j * l.k;
            for i in 0..l.k {
                let prod = (x[base + i] & mask).wrapping_mul(wf[row + i] as u32);
                acc = acc.wrapping_add(prod) & mask;
            }
            out.push(acc.wrapping_add(eff_zy as u32) & mask);
        }
    }
    Ok(out)
}

#[doc = "Evaluate a `SiliconRevAttention` block in exact `width`-bit modular two's-complement arithmetic."]
pub fn eval_rev_attention_modular(
    attn: &SiliconRevAttention,
    x: &[u32],
    width: usize,
) -> Result<Vec<u32>, ImportError> {
    validate_rev_attention(attn, width)?;
    let expected_in = attn
        .seq_len
        .checked_mul(attn.d_in)
        .ok_or_else(|| ImportError::Graph("attention input size overflow".into()))?;
    if x.len() != expected_in {
        return refuse(format!(
            "attention input length {} does not match expected {expected_in}",
            x.len()
        ));
    }
    let mask = width_mask(width);
    let q = eval_affine_centered(&attn.wq, attn.wq.za, 0, x, width, 0)?;
    let k = eval_affine_centered(&attn.wk, attn.wk.za, 0, x, width, 1)?;
    let v = eval_affine_centered(&attn.wv, attn.wv.za, 0, x, width, 2)?;
    let (s, h) = (attn.seq_len, attn.num_heads);
    let (dk, dv) = (attn.d_qk / h, attn.d_v / h);
    let mut ctx = vec![0u32; s * attn.d_v];
    for head in 0..h {
        let qk_off = head * dk;
        let v_off = head * dv;
        for i in 0..s {
            let j_end = if attn.causal { i + 1 } else { s };
            for j in 0..j_end {
                let mut sc = 0u32;
                for u in 0..dk {
                    let qv = q[i * attn.d_qk + qk_off + u];
                    let kv = k[j * attn.d_qk + qk_off + u];
                    sc = sc.wrapping_add(qv.wrapping_mul(kv)) & mask;
                }
                let aw = relu_shift_modular(sc, attn.score_shift, width);
                for c in 0..dv {
                    let vv = v[j * attn.d_v + v_off + c];
                    let idx = i * attn.d_v + v_off + c;
                    ctx[idx] = ctx[idx].wrapping_add(aw.wrapping_mul(vv)) & mask;
                }
            }
        }
    }
    if attn.ctx_shift > 0 {
        for slot in &mut ctx {
            *slot = asr_modular(*slot, attn.ctx_shift, width);
        }
    }
    match &attn.wo {
        None => {
            if attn.ctx_zp != 0 {
                for slot in &mut ctx {
                    *slot = slot.wrapping_add(attn.ctx_zp as u32) & mask;
                }
            }
            Ok(ctx)
        }
        Some(wo) => {
            let mut out = eval_affine_centered(
                wo,
                0,
                if attn.out_shift == 0 { wo.zy } else { 0 },
                &ctx,
                width,
                3,
            )?;
            if attn.out_shift > 0 {
                for slot in &mut out {
                    *slot =
                        asr_modular(*slot, attn.out_shift, width).wrapping_add(wo.zy as u32) & mask;
                }
            }
            Ok(out)
        }
    }
}

#[doc = "Evaluate a `SiliconRevTransformer` forward or algebraically backward in exact `width`-bit modular arithmetic."]
pub fn eval_rev_transformer_modular(
    net: &SiliconRevTransformer,
    x: &[u32],
    width: usize,
    inverse: bool,
) -> Result<Vec<u32>, ImportError> {
    if net.blocks.is_empty() || net.seq_len == 0 || net.stream_width == 0 {
        return refuse("RevTransformer requires positive dimensions and at least one block".into());
    }
    let (s, d) = (net.seq_len, net.stream_width);
    let total = s
        .checked_mul(d)
        .and_then(|v| v.checked_mul(2))
        .ok_or_else(|| ImportError::Graph("RevTransformer stream dimensions overflow".into()))?;
    if x.len() != total {
        return refuse(format!(
            "RevTransformer input length {} does not match expected {total}",
            x.len()
        ));
    }
    let mask = width_mask(width);
    let mut s1 = Vec::with_capacity(s * d);
    let mut s2 = Vec::with_capacity(s * d);
    for tok in 0..s {
        let base = tok * 2 * d;
        for &v in &x[base..base + d] {
            s1.push(v & mask);
        }
        for &v in &x[base + d..base + 2 * d] {
            s2.push(v & mask);
        }
    }
    if inverse {
        for blk in net.blocks.iter().rev() {
            let df = eval_chain_modular(&blk.ffn, &s1, width)?;
            for (b, dv) in s2.iter_mut().zip(df) {
                *b = b.wrapping_sub(dv) & mask;
            }
            let da = eval_rev_attention_modular(&blk.attention, &s2, width)?;
            for (a, dv) in s1.iter_mut().zip(da) {
                *a = a.wrapping_sub(dv) & mask;
            }
        }
    } else {
        for blk in &net.blocks {
            let da = eval_rev_attention_modular(&blk.attention, &s2, width)?;
            for (a, dv) in s1.iter_mut().zip(da) {
                *a = a.wrapping_add(dv) & mask;
            }
            let df = eval_chain_modular(&blk.ffn, &s1, width)?;
            for (b, dv) in s2.iter_mut().zip(df) {
                *b = b.wrapping_add(dv) & mask;
            }
        }
    }
    let mut out = Vec::with_capacity(total);
    for tok in 0..s {
        out.extend_from_slice(&s1[tok * d..(tok + 1) * d]);
        out.extend_from_slice(&s2[tok * d..(tok + 1) * d]);
    }
    Ok(out)
}
