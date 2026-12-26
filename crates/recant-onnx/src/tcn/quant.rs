//! Quantization and global pooling operators for dilated TCN stream classifiers.

use super::TcnError;
use crate::graph::QParams;
use crate::requant::{QMAX, QMIN, requant};

/// Per-stage requantization contract for dilated convolution stages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TcnRequant {
    /// ONNX QDQ floating-point ratio requantization (`round_half_even(acc * s) + zy`).
    StepTable {
        /// Input activation parameters.
        input: QParams,
        /// Weight tensor parameters.
        weight: QParams,
        /// Output activation parameters.
        output: QParams,
    },
    /// Fixed power-of-two arithmetic right shift requantization.
    Shift {
        /// Input zero point (`-128..=127`).
        input_zero: i32,
        /// Weight zero point (`-128..=127`).
        weight_zero: i32,
        /// Output zero point (`-128..=127`).
        output_zero: i32,
        /// Right-shift exponent (`0..=30`).
        shift: u8,
    },
}

fn check_qparams_valid(qp: QParams, context: &str) -> Result<(), TcnError> {
    if !(qp.scale.is_finite() && qp.scale > 0.0) {
        return Err(TcnError::InvalidQParams {
            context: context.to_string(),
            why: "scale must be finite and strictly positive",
        });
    }
    check_zero_point(qp.zero, context)
}

fn check_zero_point(z: i32, context: &str) -> Result<(), TcnError> {
    if !(QMIN..=QMAX).contains(&z) {
        return Err(TcnError::InvalidQParams {
            context: context.to_string(),
            why: "zero point must be within -128..=127",
        });
    }
    Ok(())
}

fn apply_shift_requant(acc: i32, output_zero: i32, shift: u8, relu: bool) -> i32 {
    let shifted = match shift {
        0 => acc,
        s => {
            let round = 1i64 << (s - 1);
            ((i64::from(acc) + round) >> s) as i32
        }
    };
    let zy = output_zero.clamp(QMIN, QMAX);
    let lo = if relu { zy } else { QMIN };
    shifted.saturating_add(zy).clamp(lo, QMAX)
}

impl TcnRequant {
    /// Input activation zero point.
    pub fn input_zero(&self) -> i32 {
        match *self {
            Self::StepTable { input, .. } => input.zero,
            Self::Shift { input_zero, .. } => input_zero,
        }
    }

    /// Weight tensor zero point.
    pub fn weight_zero(&self) -> i32 {
        match *self {
            Self::StepTable { weight, .. } => weight.zero,
            Self::Shift { weight_zero, .. } => weight_zero,
        }
    }

    /// Output activation zero point.
    pub fn output_zero(&self) -> i32 {
        match *self {
            Self::StepTable { output, .. } => output.zero,
            Self::Shift { output_zero, .. } => output_zero,
        }
    }

    /// Optional input `QParams` when using ONNX QDQ step tables.
    pub fn input_qparams(&self) -> Option<QParams> {
        match *self {
            Self::StepTable { input, .. } => Some(input),
            Self::Shift { .. } => None,
        }
    }

    /// Optional output `QParams` when using ONNX QDQ step tables.
    pub fn output_qparams(&self) -> Option<QParams> {
        match *self {
            Self::StepTable { output, .. } => Some(output),
            Self::Shift { .. } => None,
        }
    }

    /// Validate scales, zero points, and shift exponents.
    pub fn validate(&self, context: &str) -> Result<(), TcnError> {
        match *self {
            Self::StepTable {
                input,
                weight,
                output,
            } => {
                check_qparams_valid(input, context)?;
                check_qparams_valid(weight, context)?;
                check_qparams_valid(output, context)?;
                let s = (input.scale * weight.scale) / output.scale;
                if !(s.is_finite() && s > 0.0) {
                    return Err(TcnError::InvalidQParams {
                        context: context.to_string(),
                        why: "effective requantization scale is not finite and positive",
                    });
                }
                Ok(())
            }
            Self::Shift {
                input_zero,
                weight_zero,
                output_zero,
                shift,
            } => {
                check_zero_point(input_zero, context)?;
                check_zero_point(weight_zero, context)?;
                check_zero_point(output_zero, context)?;
                if shift > 30 {
                    return Err(TcnError::InvalidQParams {
                        context: context.to_string(),
                        why: "shift exceeds 30 bits",
                    });
                }
                Ok(())
            }
        }
    }

    /// Apply exact integer requantization to an `i32` accumulator.
    pub fn apply(&self, acc: i32, relu: bool) -> i32 {
        match *self {
            Self::StepTable {
                input,
                weight,
                output,
            } => {
                let s = (input.scale * weight.scale) / output.scale;
                requant(acc, s, output.zero, relu)
            }
            Self::Shift {
                output_zero, shift, ..
            } => apply_shift_requant(acc, output_zero, shift, relu),
        }
    }
}

/// Requantization mode for the final linear classification head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TcnHeadRequant {
    /// Quantized int8 logits via ONNX QDQ step table.
    StepTable {
        /// Pooled feature parameters.
        input: QParams,
        /// Head weight parameters.
        weight: QParams,
        /// Output logit parameters.
        output: QParams,
    },
    /// Quantized int8 logits via power-of-two shift.
    Shift {
        /// Pooled input zero point.
        input_zero: i32,
        /// Head weight zero point.
        weight_zero: i32,
        /// Output logit zero point.
        output_zero: i32,
        /// Right-shift exponent (`0..=30`).
        shift: u8,
    },
    /// Exact signed 32-bit accumulator logits without final requantization.
    Exact {
        /// Pooled input zero point.
        input_zero: i32,
        /// Head weight zero point.
        weight_zero: i32,
    },
}

impl TcnHeadRequant {
    /// Input zero point.
    pub fn input_zero(&self) -> i32 {
        match *self {
            Self::StepTable { input, .. } => input.zero,
            Self::Shift { input_zero, .. } | Self::Exact { input_zero, .. } => input_zero,
        }
    }

    /// Weight zero point.
    pub fn weight_zero(&self) -> i32 {
        match *self {
            Self::StepTable { weight, .. } => weight.zero,
            Self::Shift { weight_zero, .. } | Self::Exact { weight_zero, .. } => weight_zero,
        }
    }

    /// Optional input `QParams`.
    pub fn input_qparams(&self) -> Option<QParams> {
        match *self {
            Self::StepTable { input, .. } => Some(input),
            Self::Shift { .. } | Self::Exact { .. } => None,
        }
    }

    /// Validate head requantization parameters.
    pub fn validate(&self, context: &str) -> Result<(), TcnError> {
        match *self {
            Self::StepTable {
                input,
                weight,
                output,
            } => TcnRequant::StepTable {
                input,
                weight,
                output,
            }
            .validate(context),
            Self::Shift {
                input_zero,
                weight_zero,
                output_zero,
                shift,
            } => TcnRequant::Shift {
                input_zero,
                weight_zero,
                output_zero,
                shift,
            }
            .validate(context),
            Self::Exact {
                input_zero,
                weight_zero,
            } => {
                check_zero_point(input_zero, context)?;
                check_zero_point(weight_zero, context)
            }
        }
    }

    /// Apply head requantization to an `i32` logit accumulator.
    pub fn apply(&self, acc: i32) -> i32 {
        match *self {
            Self::StepTable {
                input,
                weight,
                output,
            } => {
                let s = (input.scale * weight.scale) / output.scale;
                requant(acc, s, output.zero, false)
            }
            Self::Shift {
                output_zero, shift, ..
            } => apply_shift_requant(acc, output_zero, shift, false),
            Self::Exact { .. } => acc,
        }
    }
}

/// Global temporal pooling mode across the causal sliding window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TcnPoolKind {
    /// Global average pooling across all `window_len` frames per channel.
    GlobalAvg,
    /// Global sum pooling across all `window_len` frames per channel.
    GlobalSum,
}

/// Requantization parameters for global temporal pooling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TcnPoolRequant {
    /// ONNX QDQ input and output quantization parameters.
    QParams {
        /// Pool input parameters.
        input: QParams,
        /// Pool output parameters.
        output: QParams,
    },
    /// Fixed integer shift requantization.
    Shift {
        /// Pool input zero point.
        input_zero: i32,
        /// Pool output zero point.
        output_zero: i32,
        /// Right-shift exponent (`0..=30`).
        shift: u8,
    },
}

/// Global pooling stage collapsing `[C, L]` to `[C]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TcnPool {
    /// Average or sum reduction across the window.
    pub kind: TcnPoolKind,
    /// Pool output requantization.
    pub requant: TcnPoolRequant,
}

impl TcnPool {
    /// Input zero point.
    pub fn input_zero(&self) -> i32 {
        match self.requant {
            TcnPoolRequant::QParams { input, .. } => input.zero,
            TcnPoolRequant::Shift { input_zero, .. } => input_zero,
        }
    }

    /// Output zero point.
    pub fn output_zero(&self) -> i32 {
        match self.requant {
            TcnPoolRequant::QParams { output, .. } => output.zero,
            TcnPoolRequant::Shift { output_zero, .. } => output_zero,
        }
    }

    /// Optional input `QParams`.
    pub fn input_qparams(&self) -> Option<QParams> {
        match self.requant {
            TcnPoolRequant::QParams { input, .. } => Some(input),
            TcnPoolRequant::Shift { .. } => None,
        }
    }

    /// Optional output `QParams`.
    pub fn output_qparams(&self) -> Option<QParams> {
        match self.requant {
            TcnPoolRequant::QParams { output, .. } => Some(output),
            TcnPoolRequant::Shift { .. } => None,
        }
    }

    /// Validate pooling parameters against `window_len`.
    pub fn validate(&self, window_len: usize) -> Result<(), TcnError> {
        match self.requant {
            TcnPoolRequant::QParams { input, output } => {
                check_qparams_valid(input, "pool")?;
                check_qparams_valid(output, "pool")?;
                let s = match self.kind {
                    TcnPoolKind::GlobalAvg => input.scale / (output.scale * window_len as f32),
                    TcnPoolKind::GlobalSum => input.scale / output.scale,
                };
                if !(s.is_finite() && s > 0.0) {
                    return Err(TcnError::InvalidQParams {
                        context: "pool".to_string(),
                        why: "pool scale is not finite and positive",
                    });
                }
                if self.kind == TcnPoolKind::GlobalAvg && !(2f32.powi(-32)..256.0).contains(&s) {
                    return Err(TcnError::InvalidQParams {
                        context: "pool".to_string(),
                        why: "global average pool scale outside [2^-32, 256)",
                    });
                }
                Ok(())
            }
            TcnPoolRequant::Shift {
                input_zero,
                output_zero,
                shift,
            } => {
                check_zero_point(input_zero, "pool")?;
                check_zero_point(output_zero, "pool")?;
                if shift > 30 {
                    return Err(TcnError::InvalidQParams {
                        context: "pool".to_string(),
                        why: "pool shift exceeds 30 bits",
                    });
                }
                Ok(())
            }
        }
    }

    /// Evaluate the monotone pooling map on the raw sum of `window_len` int8 values.
    pub fn eval_raw_sum(&self, raw_sum: i32, window_len: usize) -> i32 {
        let k = (i64::from(raw_sum) - i64::from(self.input_zero()) * window_len as i64) as i32;
        match (self.kind, self.requant) {
            (TcnPoolKind::GlobalAvg, TcnPoolRequant::QParams { input, output }) => {
                let s = input.scale / (output.scale * window_len as f32);
                requant(k, s, output.zero, false)
            }
            (TcnPoolKind::GlobalSum, TcnPoolRequant::QParams { input, output }) => {
                let s = input.scale / output.scale;
                requant(k, s, output.zero, false)
            }
            (
                TcnPoolKind::GlobalAvg,
                TcnPoolRequant::Shift {
                    output_zero, shift, ..
                },
            ) => {
                let s = 1.0 / (window_len as f32 * (1u64 << shift) as f32);
                requant(k, s, output_zero, false)
            }
            (
                TcnPoolKind::GlobalSum,
                TcnPoolRequant::Shift {
                    output_zero, shift, ..
                },
            ) => apply_shift_requant(k, output_zero, shift, false),
        }
    }
}
