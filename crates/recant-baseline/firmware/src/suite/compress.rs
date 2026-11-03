//! The compression workloads: raw DEFLATE decoding and encoding, the zlib
//! encoder, the gzip decoder and the length-limited Huffman construction,
//! on recant-workloads' own short test fixture (121 bytes of text) and its
//! zlib and gzip encodings, read from the fixture files themselves.

use super::{Emit, emit_bytes};
use core::hint::black_box;
use recant_workloads::lz77::Params;
use recant_workloads::{deflate as de, gzip as gz, huffman as hf, inflate as inf, zlib as zl};

/// The text fixture.
pub const TEXT: &[u8] = include_bytes!("../../../../recant-workloads/tests/data/deflate/short.txt");
/// Its zlib encoding (a 2-byte header, the raw DEFLATE stream, a 4-byte
/// Adler-32 trailer).
pub const TEXT_ZLIB: &[u8] =
    include_bytes!("../../../../recant-workloads/tests/data/deflate/short.txt.zlib");
/// Its gzip encoding (level 9).
pub const TEXT_GZIP: &[u8] =
    include_bytes!("../../../../recant-workloads/tests/data/deflate/short.txt.9.gz");

/// The raw DEFLATE stream inside [`TEXT_ZLIB`], decoded: the length, then
/// the bytes.
pub fn inflate(emit: Emit) {
    let z = black_box(TEXT_ZLIB);
    let out = inf::decompress(&z[2..z.len() - 4]).expect("a valid DEFLATE stream");
    emit(out.len() as u32);
    emit_bytes(emit, &out);
}

/// [`TEXT`] encoded as raw DEFLATE with the default parameters: the
/// length, then the bytes.
pub fn deflate(emit: Emit) {
    let out = de::compress(black_box(TEXT), Params::DEFAULT);
    emit(out.len() as u32);
    emit_bytes(emit, &out);
}

/// [`TEXT`] encoded as zlib: the length, then the bytes.
pub fn zlib(emit: Emit) {
    let out = zl::compress(black_box(TEXT));
    emit(out.len() as u32);
    emit_bytes(emit, &out);
}

/// [`TEXT_GZIP`] decoded, with its header parsed and its CRC-32 checked:
/// the length, then the bytes.
pub fn gzip(emit: Emit) {
    let out = gz::decompress(black_box(TEXT_GZIP)).expect("a valid gzip member");
    emit(out.len() as u32);
    emit_bytes(emit, &out);
}

/// The longest code DEFLATE allows.
pub const CODE_LIMIT: u8 = 15;

/// The length-limited Huffman code of [`TEXT`]'s byte histogram: the code
/// lengths, then the canonical codes, of the 256 byte values.
pub fn huffman(emit: Emit) {
    let mut freqs = [0u32; 256];
    for &b in black_box(TEXT) {
        freqs[usize::from(b)] += 1;
    }
    let lengths = hf::limited_lengths(&freqs, CODE_LIMIT);
    let codes = hf::canonical_codes(&lengths);
    emit_bytes(emit, &lengths);
    for pair in codes.chunks(2) {
        emit(u32::from(pair[0]) | u32::from(pair.get(1).copied().unwrap_or(0)) << 16);
    }
}
