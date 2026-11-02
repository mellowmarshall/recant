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
//! (ChaCha20-Poly1305) and [`x25519`]; the sensor DSP kernels [`fft`]
//! (radix-2 FFT/IFFT, Q15 and f64), [`fir`] (Q15 FIR), [`iir`] (Q14 biquad
//! cascade), [`xcorr`] (cross-correlation, direct and via the FFT, with the
//! peak lag) and [`wavelet`] (Haar and D4, integer lifting and f64 filter
//! banks); the compression kernels [`inflate`] and [`deflate`] (RFC 1951,
//! with the [`lz77`] match finder and [`huffman`] code construction) and
//! their containers [`gzip`] (RFC 1952) and [`zlib`] (RFC 1950, with
//! [`adler32`]); and the control kernel [`pid`] (fixed-point PID with
//! anti-windup, and f64).
//!
//! The integer DSP and control kernels are the bit-exact golden models: each
//! module states its number format, rounding and overflow rule. Their f64
//! counterparts are oracles for tests only. The DEFLATE encoder is
//! deterministic: its module docs fix the match search, block splitting,
//! block-type choice and Huffman construction, so its output bytes are part
//! of the model too.

pub mod adler32;
pub mod aead;
pub mod aes128;
pub mod chacha20;
pub mod crc32;
pub mod deflate;
pub mod fft;
pub mod fir;
pub mod gzip;
pub mod huffman;
pub mod iir;
pub mod inflate;
pub mod lz77;
pub mod pid;
pub mod poly1305;
pub mod sha256;
pub mod wavelet;
pub mod x25519;
pub mod xcorr;
pub mod zlib;
