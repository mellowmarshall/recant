//! Error definitions for dilated TCN validation, parsing, lowering, and streaming execution.

use crate::ImportError;
use std::fmt;

/// Errors returned while validating, parsing, lowering, or running a TCN stream classifier.
#[derive(Clone, Debug, PartialEq)]
pub enum TcnError {
    /// A structural dimension is zero or outside its allowed bounds.
    InvalidDimension {
        /// Dimension field name.
        field: &'static str,
        /// Supplied value.
        value: usize,
        /// Inclusive lower bound.
        min: usize,
        /// Inclusive upper bound.
        max: usize,
    },
    /// A layer dilation is zero, not a power of two, or exceeds the limit.
    InvalidDilation {
        /// Zero-based layer index.
        layer: usize,
        /// Supplied dilation value.
        dilation: usize,
        /// Explanation.
        why: &'static str,
    },
    /// Padding breaks strict causality for a dilated 1D convolution.
    NonCausalPadding {
        /// Zero-based layer index.
        layer: usize,
        /// Supplied left pad.
        pad_left: usize,
        /// Supplied right pad.
        pad_right: usize,
        /// Required causal left pad `(kernel_size - 1) * dilation`.
        expected_left: usize,
    },
    /// Cumulative receptive field overflowed or exceeded the cap.
    ReceptiveFieldOverflow {
        /// Computed receptive field (saturated on overflow).
        receptive_field: usize,
        /// Allowed cap.
        limit: usize,
    },
    /// A tensor, weight, bias, or input buffer shape does not match.
    ShapeMismatch {
        /// Context describing the mismatched value.
        context: &'static str,
        /// Expected element count.
        expected: usize,
        /// Actual element count.
        actual: usize,
    },
    /// Quantization scale, zero point, or shift parameter is invalid.
    InvalidQParams {
        /// Stage or parameter location.
        context: String,
        /// Reason for rejection.
        why: &'static str,
    },
    /// Discrete class labels are empty, duplicated, or out of range.
    InvalidLabels {
        /// Reason for rejection.
        why: &'static str,
    },
    /// Worst-case integer accumulator or folded bias overflows `i32`.
    AccumulatorOverflow {
        /// Stage description.
        stage: String,
        /// Minimum reachable accumulator in `i64`.
        lo: i64,
        /// Maximum reachable accumulator in `i64`.
        hi: i64,
    },
    /// A resource or complexity cap was exceeded.
    LimitExceeded {
        /// Name of the exceeded resource.
        what: &'static str,
        /// Observed quantity.
        actual: usize,
        /// Maximum allowed quantity.
        limit: usize,
    },
    /// A residual skip connection has incompatible dimensions or quantization.
    IncompatibleResidual {
        /// Zero-based layer index.
        layer: usize,
        /// Explanation.
        why: &'static str,
    },
    /// The ONNX graph or spec feature is not supported for TCN conversion.
    UnsupportedOnnx {
        /// Detailed reason.
        why: String,
    },
    /// Underlying ONNX protobuf or graph error.
    Import(ImportError),
    /// Lowering or R-MIR verification failed.
    Emit(String),
    /// Reversible execution failed.
    Execution(String),
    /// Reversible execution output disagreed with the reference evaluator.
    ParityMismatch {
        /// Streaming step index.
        step: usize,
        /// Expected class ID from the integer reference.
        expected: usize,
        /// Observed class ID from reversible execution.
        actual: usize,
    },
    /// Non-zero hidden or scratch cells remained after Bennett uncomputation.
    NonZeroScratch {
        /// Streaming step index.
        step: usize,
        /// Number of non-zero scratch or hidden words.
        nonzero_cells: usize,
    },
    /// Reverse execution did not restore the initial store bit-for-bit.
    ReverseRoundtripMismatch {
        /// Streaming step index.
        step: usize,
    },
}

impl From<ImportError> for TcnError {
    fn from(value: ImportError) -> Self {
        Self::Import(value)
    }
}

impl fmt::Display for TcnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimension {
                field,
                value,
                min,
                max,
            } => write!(f, "invalid {field} {value}: expected {min}..={max}"),
            Self::InvalidDilation {
                layer,
                dilation,
                why,
            } => write!(f, "layer {layer}: invalid dilation {dilation}: {why}"),
            Self::NonCausalPadding {
                layer,
                pad_left,
                pad_right,
                expected_left,
            } => write!(
                f,
                "layer {layer}: non-causal pads [{pad_left}, {pad_right}], expected [{expected_left}, 0]"
            ),
            Self::ReceptiveFieldOverflow {
                receptive_field,
                limit,
            } => write!(f, "receptive field {receptive_field} exceeds limit {limit}"),
            Self::ShapeMismatch {
                context,
                expected,
                actual,
            } => write!(f, "{context}: expected {expected} elements, got {actual}"),
            Self::InvalidQParams { context, why } => {
                write!(f, "{context}: invalid quantization parameters: {why}")
            }
            Self::InvalidLabels { why } => write!(f, "invalid class labels: {why}"),
            Self::AccumulatorOverflow { stage, lo, hi } => {
                write!(f, "{stage}: accumulator range {lo}..={hi} overflows i32")
            }
            Self::LimitExceeded {
                what,
                actual,
                limit,
            } => write!(f, "{what} {actual} exceeds limit {limit}"),
            Self::IncompatibleResidual { layer, why } => {
                write!(f, "layer {layer}: incompatible residual skip: {why}")
            }
            Self::UnsupportedOnnx { why } => write!(f, "unsupported TCN ONNX graph: {why}"),
            Self::Import(err) => write!(f, "ONNX import error: {err}"),
            Self::Emit(why) => write!(f, "TCN lowering error: {why}"),
            Self::Execution(why) => write!(f, "TCN execution error: {why}"),
            Self::ParityMismatch {
                step,
                expected,
                actual,
            } => write!(
                f,
                "step {step}: class ID parity mismatch (expected {expected}, got {actual})"
            ),
            Self::NonZeroScratch {
                step,
                nonzero_cells,
            } => write!(
                f,
                "step {step}: {nonzero_cells} non-zero scratch/hidden cells remained after uncompute"
            ),
            Self::ReverseRoundtripMismatch { step } => {
                write!(
                    f,
                    "step {step}: reverse run failed to restore initial store"
                )
            }
        }
    }
}

impl std::error::Error for TcnError {}
