//! Reversible transformer stacks with two signed-byte streams per token.
//!
//! The two residual Adds operate modulo 256. Their inputs share a
//! zero-centered byte encoding. Quantization and clipping occur only
//! inside the recomputable branches. Saturating residuals are refused.

use crate::ImportError;
use crate::attention::{MultiHeadAttention, eval_multi_head};
use crate::emit::{Layout, Rom};
use crate::emit_linear::{MAX_EMIT_OPS, acc_range_for, validate_linear_chain};
use crate::graph::QParams;
use crate::linear::{LinearLayer, LinearRequant, eval_layer};
use crate::norm::{self, Norm};
use crate::proto::Model;
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN};

/// One attention update followed by one feed-forward update.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Normalization of the second stream.
    pub norm1: Norm,
    /// Attention increment for the first stream.
    pub attention: MultiHeadAttention,
    /// Normalization of the updated first stream.
    pub norm2: Norm,
    /// Two projections, with a fused ReLU on the first.
    pub ffn: [LinearLayer; 2],
}

/// A single sample with shape [tokens, 2 * width].
#[derive(Clone, Debug, PartialEq)]
pub struct RevTransformer {
    /// Both streams and all branch outputs use these parameters.
    pub stream: QParams,
    /// Number of tokens.
    pub tokens: usize,
    /// Width of one stream.
    pub width: usize,
    /// Couplings in forward order.
    pub blocks: Vec<Block>,
}

/// Verified program with a single in-place pair of streams.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Recant source.
    pub source: String,
    /// Immutable parameters and tables.
    pub rom: Rom,
    /// Store layout with shared input and output.
    pub layout: Layout,
    /// Matched graph.
    pub net: RevTransformer,
}

pub(crate) const MAX_BLOCKS: usize = 32;

impl RevTransformer {
    pub(crate) fn validate(&self) -> Result<usize, ImportError> {
        if self.blocks.is_empty() || self.blocks.len() > MAX_BLOCKS || self.stream.zero != 0 {
            return refuse("expected 1 to 32 zero-centered transformer blocks".into());
        }
        let (s, d) = (self.tokens, self.width);
        let mut ops = 0;
        let mut workspace = 0;
        for (i, b) in self.blocks.iter().enumerate() {
            for n in [&b.norm1, &b.norm2] {
                n.validate()?;
                if n.tokens != s || n.gain.len() != d || n.input != self.stream {
                    return refuse("normalization does not match the stream".into());
                }
            }
            ops += b.attention.validate()?;
            let [up, down] = &b.ffn;
            let relu = |l: &LinearLayer| match l.requant {
                LinearRequant::StepTable { relu, .. } | LinearRequant::Shift { relu, .. } => {
                    Some(relu)
                }
                LinearRequant::Exact => None,
            };
            if b.attention.attn.seq_len != s
                || b.attention.wo.n != d
                || b.attention.qkv[0].za != b.norm1.output.zero
                || b.attention.wo.zy != 0
                || up.k != d
                || up.n > 512
                || up.za != b.norm2.output.zero
                || up.zy != down.za
                || down.n != d
                || down.zy != 0
                || relu(up) != Some(true)
                || relu(down) != Some(false)
            {
                return refuse("invalid transformer projection, activation or encoding".into());
            }
            ops += validate_linear_chain(&b.ffn, s)?;
            for l in &b.ffn {
                acc_range_for(l, (QMIN, QMAX), i)?;
            }
            workspace = workspace.max(s * (d + (4 * d).max(up.n)));
            if ops > MAX_EMIT_OPS || workspace > 4096 {
                return refuse("transformer exceeds operation or workspace limit".into());
            }
        }
        Ok(workspace)
    }
}

fn apply(stream: &mut [i32], delta: Vec<i32>, inverse: bool) {
    for (a, b) in stream.iter_mut().zip(delta) {
        *a = i32::from(if inverse {
            (*a as i8).wrapping_sub(b as i8)
        } else {
            (*a as i8).wrapping_add(b as i8)
        });
    }
}

fn run(net: &RevTransformer, input: &[i32], inverse: bool) -> Vec<i32> {
    let d = net.width;
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for row in input.chunks_exact(2 * d) {
        a.extend_from_slice(&row[..d]);
        b.extend_from_slice(&row[d..]);
    }
    for i in 0..net.blocks.len() {
        let block = &net.blocks[if inverse { net.blocks.len() - 1 - i } else { i }];
        let f = |x: &[i32]| eval_multi_head(&block.attention, &norm::eval(&block.norm1, x));
        let g = |x: &[i32]| {
            let hidden = eval_layer(&block.ffn[0], &norm::eval(&block.norm2, x));
            eval_layer(&block.ffn[1], &hidden)
        };
        if inverse {
            apply(&mut b, g(&a), true);
            apply(&mut a, f(&b), true);
        } else {
            apply(&mut a, f(&b), false);
            apply(&mut b, g(&a), false);
        }
    }
    a.chunks_exact(d)
        .zip(b.chunks_exact(d))
        .flat_map(|(x, y)| x.iter().chain(y).copied())
        .collect()
}

/// Evaluate the matched stack on signed bytes in token-major order.
pub fn forward(net: &RevTransformer, x: &[i32]) -> Vec<i32> {
    run(net, x, false)
}

/// Recover the input by recomputing the feed-forward update before attention.
pub fn inverse(net: &RevTransformer, y: &[i32]) -> Vec<i32> {
    run(net, y, true)
}

/// Match the split, pre-normalized coupling pairs and final concatenation.
pub fn parse(model: &Model) -> Result<RevTransformer, ImportError> {
    crate::parse_transformer::parse(model)
}

/// Lower a checked stack with reusable branch workspace.
pub fn lower(net: &RevTransformer) -> Result<Program, ImportError> {
    crate::emit_transformer::lower(net)
}

/// Import a serialized quantized transformer stack.
pub fn import(bytes: &[u8]) -> Result<Program, ImportError> {
    lower(&parse(&crate::proto::model(bytes)?)?)
}
