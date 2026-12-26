#![doc = "Quantized scaled dot-product attention IR, deterministic softmax-LUT, and reference evaluation."]

use crate::ImportError;
use crate::emit::{Layout, Rom};
use crate::emit_attention;
use crate::emit_linear::{MAX_EMIT_OPS, validate_linear_chain};
use crate::linear::{LinearLayer, LinearRequant, eval_layer};
use crate::parse_attention;
use crate::proto::Model;
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN};
use crate::tensor::MAX_ELEMENTS;

pub(crate) const MAX_ATTN_SEQ: usize = 64;

#[doc = "Number of entries in the deterministic exponential lookup table."]
pub const LUT_SIZE: usize = 256;

#[doc = "Fixed-point scale of EXP_LUT[0] (exp(0) = 1.0)."]
pub const EXP_SCALE: i32 = 256;

#[doc = "Fixed-point scale of normalized integer attention weights (2^ATTN_SHIFT)."]
pub const ATTN_SCALE: i32 = 128;

#[doc = "Arithmetic right-shift applied after attn * V accumulation."]
pub const ATTN_SHIFT: u8 = 7;

#[doc = "Deterministic integer score scaling: (dot * mul) >>$ shift (zero floating point, Law L9)."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleSpec {
    #[doc = "Positive integer multiplier."]
    pub mul: i32,
    #[doc = "Non-negative arithmetic right shift."]
    pub shift: u8,
}

impl ScaleSpec {
    #[doc = "Quantize a positive real scale factor into deterministic integer (mul, shift) and LUT temperature."]
    pub fn from_real(eff: f32) -> Result<(Self, u32), ImportError> {
        if !(eff.is_finite() && eff > 0.0) {
            return refuse(format!("attention scale {eff} is not finite and positive"));
        }
        let (temp, scaled) = match eff <= 0.125 {
            true => (16u32, f64::from(eff) * 16.0),
            false => (1u32, f64::from(eff)),
        };
        let mut best_mul = 1i32;
        let mut best_shift = 0u8;
        let mut best_err = f64::INFINITY;
        for sh in 0u8..=20 {
            let m = (scaled * (1u64 << sh) as f64).round();
            if (1.0..=256.0).contains(&m) {
                let approx = m / (1u64 << sh) as f64;
                let err = (approx - scaled).abs() / scaled;
                if err < best_err - 1e-12 {
                    best_err = err;
                    best_mul = m as i32;
                    best_shift = sh;
                }
            }
        }
        if !best_err.is_finite() {
            return refuse(format!(
                "attention scale {eff} is outside fixed-point range"
            ));
        }
        while best_mul % 2 == 0 && best_shift > 0 {
            best_mul /= 2;
            best_shift -= 1;
        }
        Ok((
            Self {
                mul: best_mul,
                shift: best_shift,
            },
            temp,
        ))
    }

    #[doc = "Apply deterministic integer scaling to a 32-bit dot product."]
    pub fn apply(self, dot: i32) -> i32 {
        let p = dot.wrapping_mul(self.mul);
        match self.shift {
            0 => p,
            s => p >> s,
        }
    }
}

#[doc = "Deterministic integer exp(-d / temp) lookup table stored in read-only ROM."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoftmaxLut {
    #[doc = "256 non-negative integer entries with table[0] == EXP_SCALE."]
    pub table: Vec<i32>,
    #[doc = "Integer fixed-point denominator for LUT index spacing."]
    pub temp: u32,
}

#[doc = "Build a deterministic 256-entry integer softmax exponential LUT."]
pub fn softmax_lut(temp: u32) -> SoftmaxLut {
    let t = temp.max(1);
    let mut table = Vec::with_capacity(LUT_SIZE);
    for d in 0..LUT_SIZE {
        let v = if d == 0 {
            EXP_SCALE
        } else {
            let e = f64::from(EXP_SCALE) * (-(d as f64) / f64::from(t)).exp();
            (e.round() as i32).clamp(0, EXP_SCALE)
        };
        table.push(v);
    }
    SoftmaxLut { table, temp: t }
}

#[doc = "Configuration for quantized scaled dot-product attention over [S, d_k] and [S, d_v]."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttnConfig {
    #[doc = "Sequence length S."]
    pub seq_len: usize,
    #[doc = "Query and key feature dimension d_k."]
    pub d_k: usize,
    #[doc = "Value feature dimension d_v."]
    pub d_v: usize,
    #[doc = "Query zero point."]
    pub zq: i32,
    #[doc = "Key zero point."]
    pub zk: i32,
    #[doc = "Value zero point."]
    pub zv: i32,
    #[doc = "Deterministic integer score scale."]
    pub scale: ScaleSpec,
    #[doc = "Deterministic integer softmax-LUT."]
    pub lut: SoftmaxLut,
}

#[doc = "Self-attention block: X -> (W_Q, W_K, W_V) -> Attn(Q, K, V) -> optional W_O."]
#[derive(Clone, Debug, PartialEq)]
pub struct SelfAttnBlock {
    #[doc = "Query linear projection."]
    pub wq: LinearLayer,
    #[doc = "Key linear projection."]
    pub wk: LinearLayer,
    #[doc = "Value linear projection."]
    pub wv: LinearLayer,
    #[doc = "Optional output linear projection."]
    pub wo: Option<LinearLayer>,
    #[doc = "Core scaled dot-product attention configuration."]
    pub attn: AttnConfig,
}

#[doc = "Parsed attention block specification."]
#[derive(Clone, Debug, PartialEq)]
pub enum AttnSpec {
    #[doc = "Direct (Q, K, V) scaled dot-product attention."]
    Qkv(AttnConfig),
    #[doc = "Single-input X self-attention with W_Q, W_K, W_V and optional W_O."]
    SelfAttn(Box<SelfAttnBlock>),
    /// Multi-head attention with a shared output projection.
    MultiHead(Box<MultiHeadAttention>),
}

#[doc = "A lowered zero-burn reversible quantized attention Recant program."]
#[derive(Clone, Debug, PartialEq)]
pub struct AttnProgram {
    #[doc = "Generated Recant source."]
    pub source: String,
    #[doc = "Read-only ROM image (contains Softmax-LUT and optional projection weights)."]
    pub rom: Rom,
    #[doc = "Store layout."]
    pub layout: Layout,
    #[doc = "Parsed attention specification."]
    pub spec: AttnSpec,
}

#[doc = "Parse a quantized ONNX attention graph (direct Q/K/V or self-attention from X)."]
pub fn parse(model: &Model) -> Result<AttnSpec, ImportError> {
    parse_attention::parse(model)
}

#[doc = "Reference integer attention scores (Q * K^T) scaled deterministically."]
pub fn eval_scores(cfg: &AttnConfig, q: &[i32], k: &[i32]) -> Vec<i32> {
    let mut out = Vec::with_capacity(cfg.seq_len * cfg.seq_len);
    for i in 0..cfg.seq_len {
        for j in 0..cfg.seq_len {
            let mut dot = 0i32;
            for u in 0..cfg.d_k {
                let qv = q[i * cfg.d_k + u].wrapping_sub(cfg.zq);
                let kv = k[j * cfg.d_k + u].wrapping_sub(cfg.zk);
                dot = dot.wrapping_add(qv.wrapping_mul(kv));
            }
            out.push(cfg.scale.apply(dot));
        }
    }
    out
}

#[doc = "Reference deterministic integer softmax-LUT evaluation of one score row."]
pub fn eval_softmax_row(lut: &SoftmaxLut, scores: &[i32]) -> Vec<i32> {
    let mx = scores.iter().copied().max().unwrap_or(0);
    let mut exps = Vec::with_capacity(scores.len());
    let mut sum = 0u32;
    for &s in scores {
        let d = mx.wrapping_sub(s) as u32;
        let idx = d.min((LUT_SIZE - 1) as u32) as usize;
        let e = lut.table[idx] as u32;
        exps.push(e);
        sum = sum.wrapping_add(e);
    }
    exps.into_iter()
        .map(|e| ((e * ATTN_SCALE as u32) / sum) as i32)
        .collect()
}

#[doc = "Reference integer evaluation of direct (Q, K, V) scaled dot-product attention."]
pub fn eval_qkv(cfg: &AttnConfig, q: &[i32], k: &[i32], v: &[i32]) -> Vec<i32> {
    let scores = eval_scores(cfg, q, k);
    let mut out = Vec::with_capacity(cfg.seq_len * cfg.d_v);
    let half = 1i32 << (ATTN_SHIFT - 1);
    for i in 0..cfg.seq_len {
        let weights = eval_softmax_row(&cfg.lut, &scores[i * cfg.seq_len..(i + 1) * cfg.seq_len]);
        for c in 0..cfg.d_v {
            let mut acc = 0i32;
            for (j, &a) in weights.iter().enumerate() {
                acc = acc.wrapping_add(a.wrapping_mul(v[j * cfg.d_v + c].wrapping_sub(cfg.zv)));
            }
            out.push(((acc.wrapping_add(half)) >> ATTN_SHIFT).wrapping_add(cfg.zv));
        }
    }
    out
}

#[doc = "Reference integer evaluation of a self-attention block on flat [S, d_in] input X."]
pub fn eval_self_attn(block: &SelfAttnBlock, x: &[i32]) -> Vec<i32> {
    let q = eval_layer(&block.wq, x);
    let k = eval_layer(&block.wk, x);
    let v = eval_layer(&block.wv, x);
    let ctx = eval_qkv(&block.attn, &q, &k, &v);
    match &block.wo {
        Some(wo) => eval_layer(wo, &ctx),
        None => ctx,
    }
}

#[doc = "Lower an AttnSpec into a verified zero-burn Recant program."]
pub fn lower(spec: &AttnSpec) -> Result<AttnProgram, ImportError> {
    emit_attention::lower(spec)
}

#[doc = "Import ONNX bytes of a quantized attention block into a verified zero-burn Recant program."]
pub fn import(bytes: &[u8]) -> Result<AttnProgram, ImportError> {
    let model = crate::proto::model(bytes)?;
    let spec = parse(&model)?;
    lower(&spec)
}

pub(crate) fn check_attn_bounds(cfg: &AttnConfig) -> Result<usize, ImportError> {
    if cfg.seq_len == 0 || cfg.d_k == 0 || cfg.d_v == 0 {
        return Err(ImportError::Graph(
            "attention dimensions must be positive".into(),
        ));
    }
    if cfg.seq_len > MAX_ATTN_SEQ {
        return Err(ImportError::Graph(format!(
            "attention sequence length {} exceeds {MAX_ATTN_SEQ}",
            cfg.seq_len
        )));
    }
    let in_i8 = |z: i32| (QMIN..=QMAX).contains(&z);
    if !in_i8(cfg.zq) || !in_i8(cfg.zk) || !in_i8(cfg.zv) {
        return Err(ImportError::Graph(
            "attention zero points must lie in int8 range -128..=127".into(),
        ));
    }
    if cfg.scale.mul <= 0 || cfg.scale.shift > 30 {
        return Err(ImportError::Graph("invalid attention integer scale".into()));
    }
    if cfg.lut.table.len() != LUT_SIZE
        || cfg.lut.table[0] != EXP_SCALE
        || cfg.lut.table.iter().any(|&v| !(0..=EXP_SCALE).contains(&v))
    {
        return Err(ImportError::Graph(
            "softmax LUT must have 256 entries in 0..=EXP_SCALE with table[0] == EXP_SCALE".into(),
        ));
    }
    let q_el = cfg
        .seq_len
        .checked_mul(cfg.d_k)
        .filter(|&e| e <= MAX_ELEMENTS);
    let v_el = cfg
        .seq_len
        .checked_mul(cfg.d_v)
        .filter(|&e| e <= MAX_ELEMENTS);
    if q_el.is_none() || v_el.is_none() {
        return Err(ImportError::Graph(
            "attention tensor dimensions exceed element limit".into(),
        ));
    }
    let attn_ops = cfg
        .seq_len
        .checked_mul(cfg.seq_len)
        .and_then(|ss| {
            let dk_dv = cfg.d_k.checked_add(cfg.d_v)?;
            ss.checked_mul(dk_dv)
        })
        .filter(|&ops| ops <= MAX_EMIT_OPS)
        .ok_or_else(|| {
            ImportError::Graph(format!(
                "attention exceeds {MAX_EMIT_OPS} unrolled MAC operations"
            ))
        })?;
    let max_dot = i64::try_from(cfg.d_k)
        .unwrap_or(i64::MAX)
        .saturating_mul(255 * 255);
    let max_scaled = max_dot.saturating_mul(i64::from(cfg.scale.mul));
    if max_scaled > i64::from(i32::MAX) {
        return Err(ImportError::Range {
            layer: 0,
            lo: -max_scaled,
            hi: max_scaled,
        });
    }
    let score_bound = max_scaled >> cfg.scale.shift;
    if score_bound.saturating_mul(2) > i64::from(i32::MAX) {
        return Err(ImportError::Range {
            layer: 0,
            lo: -score_bound,
            hi: score_bound,
        });
    }
    let max_sum = i64::try_from(cfg.seq_len)
        .unwrap_or(i64::MAX)
        .saturating_mul(i64::from(EXP_SCALE));
    if max_sum > i64::from(i32::MAX) {
        return Err(ImportError::Range {
            layer: 0,
            lo: 0,
            hi: max_sum,
        });
    }
    Ok(attn_ops)
}

pub(crate) fn check_self_attn(block: &SelfAttnBlock) -> Result<(), ImportError> {
    let cfg = &block.attn;
    let mut total_ops = check_attn_bounds(cfg)?;
    let d_in = block.wq.k;
    if d_in == 0 {
        return Err(ImportError::Graph(
            "self-attention input dimension must be positive".into(),
        ));
    }
    for (l, want_n) in [
        (&block.wq, cfg.d_k),
        (&block.wk, cfg.d_k),
        (&block.wv, cfg.d_v),
    ] {
        let ops = validate_linear_chain(std::slice::from_ref(l), cfg.seq_len)?;
        if l.k != d_in || l.n != want_n || matches!(l.requant, LinearRequant::Exact) {
            return Err(ImportError::Graph(
                "invalid self-attention Q/K/V projection shape or requant mode".into(),
            ));
        }
        total_ops = total_ops
            .checked_add(ops)
            .filter(|&sum| sum <= MAX_EMIT_OPS)
            .ok_or_else(|| {
                ImportError::Graph(format!(
                    "self-attention exceeds {MAX_EMIT_OPS} unrolled MAC operations"
                ))
            })?;
    }
    if let Some(wo) = &block.wo {
        let ops = validate_linear_chain(std::slice::from_ref(wo), cfg.seq_len)?;
        if wo.k != cfg.d_v {
            return Err(ImportError::Graph(
                "invalid self-attention output projection shape".into(),
            ));
        }
        total_ops
            .checked_add(ops)
            .filter(|&sum| sum <= MAX_EMIT_OPS)
            .ok_or_else(|| {
                ImportError::Graph(format!(
                    "self-attention exceeds {MAX_EMIT_OPS} unrolled MAC operations"
                ))
            })?;
    }
    Ok(())
}

/// Four token-wise square projections and a shared per-head attention rule.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiHeadAttention {
    /// Query, key and value projections in that order.
    pub qkv: [LinearLayer; 3],
    /// Projection after concatenating the head contexts.
    pub wo: LinearLayer,
    /// Number of contiguous feature groups.
    pub num_heads: usize,
    /// Dimensions and score scaling for one head.
    pub attn: AttnConfig,
}

impl MultiHeadAttention {
    pub(crate) fn validate(&self) -> Result<usize, ImportError> {
        let c = &self.attn;
        let d = self.wo.k;
        let h = self.num_heads;
        if !(1..=128).contains(&d)
            || h == 0
            || !d.is_multiple_of(h)
            || c.d_k != d / h
            || c.d_v != d / h
            || self.wo.za != c.zv
            || self.qkv.each_ref().map(|l| l.zy) != [c.zq, c.zk, c.zv]
            || self.qkv.iter().any(|l| l.za != self.qkv[0].za)
        {
            return refuse("invalid multi-head dimensions or zero points".into());
        }
        let mut ops = check_attn_bounds(c)? * h;
        for (idx, l) in self.qkv.iter().chain([&self.wo]).enumerate() {
            if l.k != d || l.n != d || matches!(l.requant, LinearRequant::Exact) {
                return refuse("expected square quantized attention projections".into());
            }
            ops += validate_linear_chain(std::slice::from_ref(l), c.seq_len)?;
            crate::emit_linear::acc_range_for(l, (QMIN, QMAX), idx)?;
        }
        if ops > MAX_EMIT_OPS {
            return Err(ImportError::TooMany {
                what: "attention operations",
                limit: MAX_EMIT_OPS,
            });
        }
        Ok(ops)
    }
}

/// Evaluate token-major projections, independent heads and the joined output.
pub fn eval_multi_head(block: &MultiHeadAttention, x: &[i32]) -> Vec<i32> {
    let projections = block.qkv.each_ref().map(|l| eval_layer(l, x));
    let d = block.wo.k;
    let width = block.attn.d_k;
    let mut joined = vec![0; block.attn.seq_len * d];
    for head in 0..block.num_heads {
        let start = head * width;
        let range = start..start + width;
        let [q, k, v] = projections.each_ref().map(|p| {
            p.chunks_exact(d)
                .flat_map(|row| row[range.clone()].iter().copied())
                .collect::<Vec<_>>()
        });
        let context = eval_qkv(&block.attn, &q, &k, &v);
        for (row, part) in joined.chunks_exact_mut(d).zip(context.chunks_exact(width)) {
            row[range.clone()].copy_from_slice(part);
        }
    }
    eval_layer(&block.wo, &joined)
}
