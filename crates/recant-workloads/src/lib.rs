//! Reference implementations of the shared workload suite (#21).
//!
//! Every kernel here is the plain, sequential definition of a standard
//! algorithm, checked against its published test vectors. These are the
//! golden models: the CMOS baseline (#22), the engine-array model (#35), the
//! Recant-Core model (#36) and the compiler (#1, #4) are all compared against
//! them. Speed is not a goal; clarity and exactness are.
//!
//! Kernels: [`crc32`], [`sha256`], [`aes128`], [`chacha20`], and the
//! authenticator and key-agreement kernels [`poly1305`], [`aead`]
//! (ChaCha20-Poly1305), [`hmac`] (HMAC-SHA-256 for a key of at most one
//! block) and [`x25519`]; the sensor DSP kernels [`fft`]
//! (radix-2 FFT/IFFT, Q15 and f64) with the IEEE 519 [`harmonic`] detector
//! on its Q15 spectrum, [`fir`] (Q15 FIR), [`iir`] (Q14 biquad
//! cascade), [`xcorr`] (cross-correlation, direct and via the FFT, with the
//! peak lag), [`beamform`] (delay-and-sum beams of a line array, their
//! powers and the peak beam), [`spike`] (neural spike detection, template
//! sorting and the wavelet band energy of a seizure detector) and
//! [`wavelet`] (Haar and D4, integer lifting and f64 filter
//! banks); the compression kernels [`inflate`] and [`deflate`] (RFC 1951,
//! with the [`lz77`] match finder and [`huffman`] code construction) and
//! their containers [`gzip`] (RFC 1952) and [`zlib`] (RFC 1950, with
//! [`adler32`]); the control kernel [`pid`] (fixed-point PID with
//! anti-windup, and f64); the navigation kernel [`ekf`] (f64 extended
//! Kalman filter with the Joseph-form update, on the small dense
//! [`matrix`] routines) with its range-bearing model [`ekf_nav`], and its
//! fixed-point counterpart [`ekf_q16`] (Q16.16 state, Q32.32 covariance,
//! a range-only fallback within 1 m of the beacon) for the integer Recant-Core
//! (on [`q16`] scalars, [`qmatrix`] matrices and [`cordic`] atan2 and
//! hypot), composed with [`pid`] in [`auv_tick`] (one AUV control tick:
//! the EKF and a cascaded PID for each axis); and the
//! TinyML kernels [`quant`] (TFLite INT8 affine quantization and the
//! gemmlowp fixed-point requantization), [`qgemm`] (INT8 GEMM), [`qconv`]
//! (INT8 conv2d, direct and im2col, and max pooling) and the fixed INT8
//! CNN [`qcnn`].
//!
//! The integer DSP, control and INT8 kernels are the bit-exact golden
//! models: each module states its number format, rounding and overflow
//! rule. Their f64 counterparts are oracles for tests only. The f64 EKF is
//! compared with tolerances: its module docs fix the operation order, but
//! its results depend on the platform's `atan2` and `hypot`. The
//! fixed-point EKF is bit-exact: one rounding rule, overflow as an error, CORDIC
//! instead of the platform's functions, and the f64 filter's operation
//! order, so the f64 EKF is its oracle step by step.
//! The DEFLATE encoder is deterministic: its module docs fix the match
//! search, block splitting, block-type choice and Huffman construction, so
//! its output bytes are part of the model too.
//!
//! The crate is `no_std` with `alloc`, so the bare-metal baseline (#22,
//! #135) runs these very kernels. The default `std` feature adds what needs
//! the platform's floating-point functions (`cos`, `sqrt`, `hypot`, …):
//! the f64 oracles (`ekf`, `ekf_nav`, `matrix`, the f64 FFT and D4
//! filter banks) and the conversions of f64 model constants to fixed point.
//! The Q15 FFT's twiddle table is evaluated on the host by the build script.
//!
//! The `xcv` feature, on `riscv32` only, adds [`xcv`]: CORE-V SIMD paths
//! of the FIR, the FFT, the GEMM and the direct convolution for Baseline
//! B (#49), which give the golden bits or decline to the golden code.
#![no_std]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod adler32;
pub mod aead;
pub mod aes128;
pub mod auv_tick;
pub mod beamform;
pub mod chacha20;
pub mod cordic;
pub mod crc32;
pub mod deflate;
#[cfg(feature = "std")]
pub mod ekf;
#[cfg(feature = "std")]
pub mod ekf_nav;
pub mod ekf_q16;
pub mod fft;
pub mod fir;
pub mod fixed;
pub mod gzip;
pub mod harmonic;
pub mod hmac;
pub mod huffman;
pub mod iir;
pub mod inflate;
pub mod lz77;
#[cfg(feature = "std")]
pub mod matrix;
#[cfg(feature = "std")]
pub mod native_bench;
pub mod pid;
pub mod poly1305;
pub mod q16;
pub mod qcnn;
pub mod qconv;
pub mod qgemm;
pub mod qmatrix;
pub mod quant;
pub mod rev_transformer;
pub mod sha256;
#[cfg(feature = "std")]
pub mod spatial_apps;
pub mod spatial_pipelines;
pub mod spike;
pub mod swar;
pub mod wavelet;
pub mod x25519;
pub mod xcorr;
#[cfg(all(feature = "xcv", target_arch = "riscv32"))]
pub mod xcv;
pub mod zlib;

#[cfg(test)]
mod reversible_tests;
