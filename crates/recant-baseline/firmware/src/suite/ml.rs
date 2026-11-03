//! The TinyML workload: the fixed INT8 CNN of recant-workloads' `qcnn`
//! module (its documented weights, multipliers and input), whose
//! convolutions run on `qconv` and `qgemm` and requantize with `quant`.
//! The forward pass runs on both convolution paths.

use super::Emit;
use core::hint::black_box;
use recant_workloads::qcnn::{Cnn, ConvPath, input};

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
