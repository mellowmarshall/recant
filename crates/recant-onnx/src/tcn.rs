//! Quantized causal dilated 1D Temporal Convolutional Network (TCN) stream
//! classifier specification, fail-closed validation, and integer reference
//! evaluator.

mod error;
mod eval;
mod quant;
mod validate;

pub use error::TcnError;
pub use eval::{TcnReferenceOutput, ceil_log2, eval_tcn_argmax, eval_tcn_reference};
pub use quant::{TcnHeadRequant, TcnPool, TcnPoolKind, TcnPoolRequant, TcnRequant};

/// Maximum causal sliding window length in frames.
pub const MAX_TCN_WINDOW: usize = 64;
/// Maximum channel count for input and dilated TCN stages.
pub const MAX_TCN_CHANNELS: usize = 16;
/// Maximum number of stacked dilated causal 1D convolution stages.
pub const MAX_TCN_LAYERS: usize = 8;
/// Maximum 1D convolution kernel width.
pub const MAX_TCN_KERNEL: usize = 5;
/// Maximum number of discrete output classes.
pub const MAX_TCN_CLASSES: usize = 16;
/// Maximum allowed power-of-two dilation factor.
pub const MAX_TCN_DILATION: usize = 32;
/// Maximum allowed causal receptive field in frames.
pub const MAX_TCN_RECEPTIVE_FIELD: usize = 256;
/// Maximum total multiply-accumulate operations per streaming step.
pub const MAX_TCN_TOTAL_MACS: usize = 16_384;
/// Maximum total store words allowed for lowered R-MIR execution.
pub const MAX_TCN_STORE_WORDS: usize = 2_048;

/// Canonical five-class stream status labels for the Baby Jev classifier.
pub const DEFAULT_BABY_JEV_LABELS: &[&str] = &[
    "RUNNING",
    "SUCCEEDED",
    "FAILED",
    "NEEDS_INPUT",
    "STUCK_LOOP",
];

/// One dilated causal 1D convolution stage with optional ReLU and residual skip.
#[derive(Clone, Debug, PartialEq)]
pub struct TcnLayer {
    /// Input channel count.
    pub in_channels: usize,
    /// Output channel count.
    pub out_channels: usize,
    /// 1D kernel width (`1..=5`).
    pub kernel_size: usize,
    /// Power-of-two dilation factor (`1, 2, 4, ...`).
    pub dilation: usize,
    /// Explicit left padding (must equal `(kernel_size - 1) * dilation`).
    pub pad_left: usize,
    /// Explicit right padding (must equal `0` for strict causality).
    pub pad_right: usize,
    /// Quantized weights laid out `[out_channels, in_channels, kernel_size]`.
    pub weights: Vec<i8>,
    /// Per-output-channel `i32` biases (`[out_channels]`).
    pub biases: Vec<i32>,
    /// Stage requantization parameters.
    pub requant: TcnRequant,
    /// Fused ReLU clamp at `output_zero`.
    pub relu: bool,
    /// Residual saturating int8 skip addition (`out_channels == in_channels`).
    pub residual: bool,
}

impl TcnLayer {
    /// Construct a strictly causal dilated 1D TCN stage with exact causal padding.
    #[allow(clippy::too_many_arguments)]
    pub fn causal(
        in_channels: usize,
        out_channels: usize,
        kernel_size: usize,
        dilation: usize,
        weights: Vec<i8>,
        biases: Vec<i32>,
        requant: TcnRequant,
        relu: bool,
        residual: bool,
    ) -> Self {
        let pad_left = kernel_size.saturating_sub(1).saturating_mul(dilation);
        Self {
            in_channels,
            out_channels,
            kernel_size,
            dilation,
            pad_left,
            pad_right: 0,
            weights,
            biases,
            requant,
            relu,
            residual,
        }
    }

    /// Visit every in-bounds causal tap `(input_flat_idx, weight_flat_idx)` for `(oc, t)`.
    pub(crate) fn for_each_causal_tap(
        &self,
        window_len: usize,
        oc: usize,
        t: usize,
        mut f: impl FnMut(usize, usize),
    ) {
        for ic in 0..self.in_channels {
            let ib = ic * window_len;
            let wb = (oc * self.in_channels + ic) * self.kernel_size;
            for m in 0..self.kernel_size {
                let lag = (self.kernel_size - 1 - m) * self.dilation;
                if t >= lag {
                    let src_t = t - lag;
                    f(ib + src_t, wb + m);
                }
            }
        }
    }
}

/// Quantized linear classification head mapping `[in_channels]` to `[num_classes]`.
#[derive(Clone, Debug, PartialEq)]
pub struct TcnHead {
    /// Input feature count (must match final TCN layer output channels).
    pub in_channels: usize,
    /// Number of output classes (`2..=16`).
    pub num_classes: usize,
    /// Weights laid out row-major `[num_classes, in_channels]`.
    pub weights: Vec<i8>,
    /// Per-class `i32` biases (`[num_classes]`).
    pub biases: Vec<i32>,
    /// Final head requantization mode.
    pub requant: TcnHeadRequant,
}

/// Complete fixed-weight causal dilated TCN stream classifier specification.
#[derive(Clone, Debug, PartialEq)]
pub struct TcnStreamSpec {
    /// Canonical model identifier.
    pub name: String,
    /// Fixed causal sliding window length (`1..=64`).
    pub window_len: usize,
    /// Input feature channels per time frame (`1..=16`).
    pub in_channels: usize,
    /// Stacked dilated causal 1D convolution stages (`1..=8`).
    pub layers: Vec<TcnLayer>,
    /// Global temporal pooling stage across the window.
    pub pool: TcnPool,
    /// Quantized linear classification head.
    pub head: TcnHead,
    /// Discrete output enum class names (`2..=16`).
    pub class_labels: Vec<String>,
}

/// Validated geometry and Landauer horizon accounting of a [`TcnStreamSpec`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcnGeometry {
    /// Total causal receptive field in frames.
    pub receptive_field: usize,
    /// Total multiply-accumulate operations per streaming step.
    pub macs_per_step: usize,
    /// Intermediate activation cells materialized during one forward pass.
    pub naive_activation_cells: usize,
    /// Peak reversible scratch plus hidden cells live before Bennett uncomputation.
    pub reversible_peak_scratch_cells: usize,
    /// Total R-MIR store variable words.
    pub store_words: usize,
    /// Bits evicted per step as one oldest frame leaves the sliding window.
    pub input_horizon_bits: u64,
    /// Minimum bits required to represent the copied enum class ID (`ceil(log2(num_classes))`).
    pub output_horizon_bits: u64,
}
