//! Quantized reversible transformer reference kernels.
//!
//! Each token contains two consecutive d_model-byte streams. The update
//! branches use per-token RMSNorm and LayerNorm respectively, with Q4
//! normalized values. Each projection rounds to nearest (ties up) and
//! saturates to a byte. Only the coupling updates wrap. The inverse
//! recomputes G before F, without saving any per-layer activations.

use crate::qgemm::Lcg;
use alloc::{vec, vec::Vec};

/// Dimensions shared by all layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Tokens in a sequence.
    pub seq_len: usize,
    /// Features per stream.
    pub d_model: usize,
    /// Equal contiguous feature groups in each projection.
    pub num_heads: usize,
    /// Intermediate width of the ReLU branch.
    pub ffn_dim: usize,
    /// Coupling pairs.
    pub num_layers: usize,
}

/// Invalid dimensions or tensor lengths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Zero or incompatible dimensions.
    Shape,
    /// Arithmetic overflow or reference kernel size limit.
    Size,
}

/// Live tensor payloads in bytes. Excludes weights, gradients, scalar
/// temporaries, allocation metadata and the caller's optional copies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActivationMemoryReport {
    /// One complete pair at the output boundary.
    pub boundary_bytes: usize,
    /// Standard training retains each pair of inputs, both normalized
    /// streams, Q/K/V, context, byte probabilities and ReLU outputs.
    pub saved_per_layer_bytes: usize,
    /// Peak extra live tensor bytes during in-place inverse evaluation.
    pub workspace_bytes: usize,
    /// Boundary plus all saved layer tensors.
    pub standard_bytes: usize,
    /// Boundary plus the larger of the attention and FFN workspaces.
    pub reversible_bytes: usize,
    /// First positive depth at which reconstruction uses strictly less.
    pub crossover_layers: usize,
    /// Standard bytes divided by reconstruction bytes.
    pub reduction_factor: f64,
}

impl Config {
    fn check(self) -> Result<(), Error> {
        if self.seq_len == 0
            || self.d_model == 0
            || self.num_heads == 0
            || !self.d_model.is_multiple_of(self.num_heads)
            || self.ffn_dim == 0
            || self.num_layers == 0
        {
            return Err(Error::Shape);
        }
        Ok(())
    }

    /// Compare an all-layers tape with reconstruction of the preceding
    /// boundary. Attention recycles a single i32 score row as weights.
    /// Q/K/V plus context overlap that row. The FFN overlaps one stream
    /// and its hidden tensor. These two phases reuse the same memory.
    pub fn activation_memory(self) -> Result<ActivationMemoryReport, Error> {
        self.check()?;
        let calc = || -> Option<ActivationMemoryReport> {
            let n = self.seq_len.checked_mul(self.d_model)?;
            let h = self.seq_len.checked_mul(self.ffn_dim)?;
            let probabilities = self
                .seq_len
                .checked_mul(self.seq_len)?
                .checked_mul(self.num_heads)?;
            let boundary_bytes = n.checked_mul(2)?;
            let saved_per_layer_bytes = n
                .checked_mul(8)?
                .checked_add(h)?
                .checked_add(probabilities)?;
            let workspace_bytes = n
                .checked_add(self.seq_len)?
                .checked_mul(4)?
                .max(n.checked_add(h)?);
            let standard_bytes =
                boundary_bytes.checked_add(self.num_layers.checked_mul(saved_per_layer_bytes)?)?;
            let reversible_bytes = boundary_bytes.checked_add(workspace_bytes)?;
            Some(ActivationMemoryReport {
                boundary_bytes,
                saved_per_layer_bytes,
                workspace_bytes,
                standard_bytes,
                reversible_bytes,
                crossover_layers: workspace_bytes / saved_per_layer_bytes + 1,
                reduction_factor: standard_bytes as f64 / reversible_bytes as f64,
            })
        };
        calc().ok_or(Error::Size)
    }
}

/// One set of deterministically generated int8 projection matrices.
struct Layer {
    qkv: [Vec<i8>; 3],
    output: Vec<i8>,
    up: Vec<i8>,
    down: Vec<i8>,
}

/// Seeded weights and dimensions. Forward and inverse share the same model.
pub struct RevTransformer {
    config: Config,
    layers: Vec<Layer>,
}

fn project(input: &[i8], width: usize, w: &[i8], relu: bool) -> Vec<i8> {
    let mut out = Vec::with_capacity(input.len() / width * (w.len() / width));
    for row in input.chunks_exact(width) {
        for weights in w.chunks_exact(width) {
            let dot: i32 = row
                .iter()
                .zip(weights)
                .map(|(&x, &y)| i32::from(x) * i32::from(y))
                .sum();
            out.push(((dot + 4) >> 3).clamp(if relu { 0 } else { -128 }, 127) as i8);
        }
    }
    out
}

fn normalize(state: &[i8], d: usize, layer: bool) -> Vec<i8> {
    let mut out = Vec::with_capacity(state.len() / 2);
    let width = d as i64;
    for token in state.chunks_exact(2 * d) {
        let row = if layer { &token[..d] } else { &token[d..] };
        let sum = if layer {
            row.iter().map(|&x| i64::from(x)).sum()
        } else {
            0
        };
        let sq: i64 = row.iter().map(|&x| i64::from(x).pow(2)).sum();
        let root = (width * sq - sum * sum + 1).isqrt();
        let inv = (1i64 << 24) / root;
        for &x in row {
            let numerator = i64::from(x) * width - sum;
            out.push(((numerator * inv + (1 << 19)) >> 20).clamp(-128, 127) as i8);
        }
    }
    out
}

/// Integer exp(-distance) rounded in Q8. All distances above six round to zero.
fn softmax(row: &mut [i32]) {
    let max = row.iter().copied().max().unwrap_or_default();
    let mut sum = 0;
    for x in &mut *row {
        *x = [256, 94, 35, 13, 5, 2, 1, 0][(max - *x).min(7) as usize];
        sum += *x;
    }
    for x in row {
        *x = *x * 128 / sum;
    }
}

fn context(c: Config, [q, k, v]: [Vec<i8>; 3]) -> Vec<i8> {
    let d = c.d_model;
    let width = d / c.num_heads;
    let divisor = (width as i32 * 65536).isqrt();
    let mut out = vec![0; c.seq_len * d];
    let mut scores = vec![0; c.seq_len];
    for head in 0..c.num_heads {
        let start = head * width;
        for i in 0..c.seq_len {
            for (j, score) in scores.iter_mut().enumerate() {
                let mut dot = 0;
                for col in start..start + width {
                    dot += i32::from(q[i * d + col]) * i32::from(k[j * d + col]);
                }
                *score = dot.div_euclid(divisor);
            }
            softmax(&mut scores);
            for col in start..start + width {
                let sum: i32 = scores
                    .iter()
                    .enumerate()
                    .map(|(j, &a)| a * i32::from(v[j * d + col]))
                    .sum();
                out[i * d + col] = ((sum + 64) >> 7) as i8;
            }
        }
    }
    out
}

fn attention(c: Config, l: &Layer, input: Vec<i8>) -> Vec<i8> {
    let qkv = l
        .qkv
        .each_ref()
        .map(|w| project(&input, c.d_model, w, false));
    drop(input);
    let joined = context(c, qkv);
    project(&joined, c.d_model, &l.output, false)
}

fn update(dest: &mut [i8], delta: &[i8], inverse: bool) {
    for (x, &v) in dest.iter_mut().zip(delta) {
        *x = if inverse {
            x.wrapping_sub(v)
        } else {
            x.wrapping_add(v)
        };
    }
}

impl RevTransformer {
    /// Draw small signed weights in projection order from the suite LCG.
    /// Bound dimensions and weight count before allocating any tensors.
    pub fn seeded(config: Config, seed: u32) -> Result<Self, Error> {
        config.check()?;
        let Config {
            seq_len,
            d_model: d,
            ffn_dim: h,
            num_layers,
            ..
        } = config;
        if seq_len > 4096
            || d > 4096
            || h > 16384
            || num_layers > 1024
            || num_layers > (1 << 26) / (4 * d * d + 2 * h * d)
        {
            return Err(Error::Size);
        }
        let mut rng = Lcg(seed);
        let mut draw = |n| {
            (0..n)
                .map(|_| (rng.next_u32() % 9) as i8 - 4)
                .collect::<Vec<_>>()
        };
        let layers = (0..num_layers)
            .map(|_| Layer {
                qkv: core::array::from_fn(|_| draw(d * d)),
                output: draw(d * d),
                up: draw(h * d),
                down: draw(d * h),
            })
            .collect();
        Ok(Self { config, layers })
    }

    /// Compute the selected layer's projected multi-head attention on Q4 bytes.
    pub fn attention(&self, layer: usize, input: &[i8]) -> Result<Vec<i8>, Error> {
        if input.len() != self.config.seq_len * self.config.d_model {
            return Err(Error::Shape);
        }
        let l = self.layers.get(layer).ok_or(Error::Shape)?;
        Ok(attention(self.config, l, input.to_vec()))
    }

    /// Add attention to a separate byte tensor, preserving the source.
    pub fn attention_forward(&self, layer: usize, src: &[i8], dst: &mut [i8]) -> Result<(), Error> {
        if src.len() != dst.len() {
            return Err(Error::Shape);
        }
        update(dst, &self.attention(layer, src)?, false);
        Ok(())
    }

    /// Undo the additive attention update using the original source.
    pub fn attention_inverse(&self, layer: usize, src: &[i8], dst: &mut [i8]) -> Result<(), Error> {
        if src.len() != dst.len() {
            return Err(Error::Shape);
        }
        update(dst, &self.attention(layer, src)?, true);
        Ok(())
    }

    fn branch(&self, l: &Layer, state: &mut [i8], ffn: bool, inverse: bool) {
        let c = self.config;
        let d = c.d_model;
        let normalized = normalize(state, d, ffn);
        let delta = if ffn {
            let hidden = project(&normalized, d, &l.up, true);
            drop(normalized);
            project(&hidden, c.ffn_dim, &l.down, false)
        } else {
            attention(c, l, normalized)
        };
        for (token, row) in state.chunks_exact_mut(2 * d).zip(delta.chunks_exact(d)) {
            let start = if ffn { d } else { 0 };
            update(&mut token[start..start + d], row, inverse);
        }
    }

    pub(crate) fn config(&self) -> Config {
        self.config
    }

    pub(crate) fn coupling(&self, layer: usize, state: &mut [i8], ffn: bool, inverse: bool) {
        self.branch(&self.layers[layer], state, ffn, inverse);
    }

    pub(crate) fn check_state(&self, state: &[i8]) -> Result<(), Error> {
        if state.len() != 2 * self.config.d_model * self.config.seq_len {
            return Err(Error::Shape);
        }
        Ok(())
    }

    /// Apply every attention and feed-forward coupling in place.
    pub fn forward(&self, state: &mut [i8]) -> Result<(), Error> {
        self.check_state(state)?;
        for l in &self.layers {
            self.branch(l, state, false, false);
            self.branch(l, state, true, false);
        }
        Ok(())
    }

    /// Reconstruct the input in place, using only the final boundary.
    pub fn inverse(&self, state: &mut [i8]) -> Result<(), Error> {
        self.check_state(state)?;
        for l in self.layers.iter().rev() {
            self.branch(l, state, true, true);
            self.branch(l, state, false, true);
        }
        Ok(())
    }
}
