//! Consolidated integration tests for `recant-workloads`.

#[path = "../common/mod.rs"]
mod common;
#[path = "../q16_ref/cordic.rs"]
mod cordic_ref;
#[path = "../deflate_bits/mod.rs"]
mod deflate_bits;
#[path = "../deflate_data/mod.rs"]
mod deflate_data;
#[path = "../q16_ref/ekf.rs"]
mod ekf_ref;
#[path = "../gauss/mod.rs"]
mod gauss;
#[path = "../quant_ref/mod.rs"]
mod quant_ref;
#[path = "../q16_ref/round.rs"]
mod round;
#[path = "../q16_ref/scalar.rs"]
mod scalar;

mod auv_tick;
mod cordic_q16;
mod deflate_fixtures;
mod deflate_huffman;
mod deflate_malformed_header;
mod deflate_malformed_stream;
mod deflate_roundtrip;
mod dsp_beamform;
mod dsp_fft;
mod dsp_fir;
mod dsp_harmonic;
mod dsp_iir;
mod dsp_spike;
mod dsp_wavelet;
mod dsp_xcorr;
mod ekf_linear;
mod ekf_q16;
mod ekf_range_bearing;
mod native_bench;
mod pid_f64;
mod pid_fixed;
mod q16_scalar;
mod qcnn;
mod qgemm_conv;
mod quant_tflite;
mod rev_transformer;
mod rfc4231_vectors;
mod rfc7748_vectors;
mod rfc8439_vectors;
mod spatial_pipelines;
mod standard_vectors;
