//! The workload suite: which kernel runs on which inputs, and the order of
//! its result words. The one source for the firmware (`firmware/src/main.rs`)
//! and for recant-baseline's golden results (`recant_baseline::suite`),
//! which both include this file. Both call the kernels of the
//! recant-workloads crate, the golden models: the firmware builds it
//! without `std` for bare-metal RV32IM, the host with it.
//!
//! The workloads live by domain in `suite/`, each with its inputs. An
//! input is any value the kernel accepts; a published test vector's input
//! is used where there is one, but no expected output is written here:
//! the golden values are the host's run of the same workload.

#[path = "suite/checksum.rs"]
pub mod checksum;
#[path = "suite/compress.rs"]
pub mod compress;
#[path = "suite/control.rs"]
pub mod control;
#[path = "suite/crypto.rs"]
pub mod crypto;
#[path = "suite/dsp.rs"]
pub mod dsp;
#[path = "suite/ml.rs"]
pub mod ml;

/// Where a workload gives its result words, in order.
pub type Emit<'a> = &'a mut dyn FnMut(u32);

/// A workload: it gives each result word to its argument, in order.
pub type Workload = fn(Emit);

/// The workloads, by index (the value of the testbench's select port):
/// name and body. Each body keeps its inputs opaque with `black_box`, so
/// the compiler cannot fold the results at build time.
/// A new workload goes at the end, so the others keep their index.
pub const WORKLOADS: [(&str, Workload); 27] = [
    ("crc32", checksum::crc32),
    ("adler32", checksum::adler32),
    ("pid", control::pid),
    ("cordic", control::cordic),
    ("ekf_q16", control::ekf_q16),
    ("sha256", crypto::sha256),
    ("chacha20", crypto::chacha20),
    ("poly1305", crypto::poly1305),
    ("aead", crypto::aead),
    ("aes128", crypto::aes128),
    ("x25519", crypto::x25519),
    ("fft", dsp::fft),
    ("fir", dsp::fir),
    ("iir", dsp::iir),
    ("xcorr", dsp::xcorr),
    ("xcorr_fft", dsp::xcorr_fft),
    ("wavelet_d4", dsp::wavelet_d4),
    ("wavelet_haar", dsp::wavelet_haar),
    ("inflate", compress::inflate),
    ("deflate", compress::deflate),
    ("zlib", compress::zlib),
    ("gzip", compress::gzip),
    ("huffman", compress::huffman),
    ("qcnn", ml::qcnn),
    ("qcnn_im2col", ml::qcnn_im2col),
    ("crc32_table", checksum::crc32_table),
    ("qgemm", ml::qgemm),
];

/// The workloads' names, as [`WORKLOADS`]. The bare-metal build runs the
/// index it reads and never names one.
#[cfg_attr(target_arch = "riscv32", allow(dead_code))]
pub const NAMES: [&str; WORKLOADS.len()] = {
    let mut n = [""; WORKLOADS.len()];
    let mut i = 0;
    while i < n.len() {
        n[i] = WORKLOADS[i].0;
        i += 1;
    }
    n
};

/// Run workload `index` of [`WORKLOADS`], giving each result word to
/// `emit` in order; an unknown index emits nothing.
pub fn run(index: usize, mut emit: impl FnMut(u32)) {
    if let Some((_, w)) = WORKLOADS.get(index) {
        w(&mut emit);
    }
}

/// Emit `bytes` as little-endian words, the last one zero-padded.
fn emit_bytes(emit: Emit, bytes: &[u8]) {
    for c in bytes.chunks(4) {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        emit(u32::from_le_bytes(w));
    }
}

/// Emit 16-bit values two per word, the first of each pair in the low
/// half; an odd last value fills the low half of the last word.
fn emit_halves(emit: Emit, values: impl IntoIterator<Item = i16>) {
    let mut low = None;
    for v in values {
        match low.take() {
            None => low = Some(v),
            Some(l) => emit(u32::from(l as u16) | (u32::from(v as u16) << 16)),
        }
    }
    if let Some(l) = low {
        emit(u32::from(l as u16));
    }
}

/// Emit 32-bit values, one per word.
fn emit_i32(emit: Emit, values: impl IntoIterator<Item = i32>) {
    for v in values {
        emit(v as u32);
    }
}

/// `N` bytes from a string of 2N hex digits, at compile time (a bad
/// digit or length fails the build).
const fn hex<const N: usize>(s: &str) -> [u8; N] {
    const fn digit(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a lowercase hex digit"),
        }
    }
    let s = s.as_bytes();
    assert!(s.len() == 2 * N, "wrong number of hex digits");
    let mut out = [0u8; N];
    let mut i = 0;
    while i < N {
        out[i] = digit(s[2 * i]) << 4 | digit(s[2 * i + 1]);
        i += 1;
    }
    out
}
