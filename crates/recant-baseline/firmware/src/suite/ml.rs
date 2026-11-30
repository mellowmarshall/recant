//! The TinyML workloads: the fixed INT8 CNN of recant-workloads' `qcnn`
//! module (its documented weights, multipliers and input), whose
//! convolutions run on `qconv` and `qgemm` and requantize with `quant`,
//! its forward pass on both convolution paths; and the INT8 GEMM tile
//! (`qgemm::GemmInput::tile`), the engine array's GEMM case.

use super::Emit;
use core::hint::black_box;
use recant_workloads::qcnn::{Cnn, ConvPath, input};
use recant_workloads::qgemm::GemmInput;

/// Build the network (its multipliers from the float scales, in software
/// floating point on the core) and run the documented input with `path`:
/// the int8 logits, one per word.
fn forward(emit: Emit, path: ConvPath) {
    for v in Cnn::fixed().forward(&input(), black_box(path)) {
        emit(u32::from(v as u8));
    }
}

/// The forward pass with the direct convolution loops.
pub fn qcnn(emit: Emit) {
    forward(emit, ConvPath::Direct);
}

/// The forward pass with im2col and the GEMM.
pub fn qcnn_im2col(emit: Emit) {
    forward(emit, ConvPath::Im2col);
}

/// The 4 × 16 · (4 × 16)ᵀ GEMM tile with per-channel requantization and
/// ReLU (its multipliers precomputed as integers): the int8 outputs,
/// row-major, one per word.
pub fn qgemm(emit: Emit) {
    for v in black_box(GemmInput::tile()).qgemm() {
        emit(u32::from(v as u8));
    }
}
