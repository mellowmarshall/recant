//! DEFLATE encoder (RFC 1951): a deterministic compressor whose every choice
//! is fixed by the rules below, so the output is a function of the input and
//! [`Params`] alone.
//!
//! # Rules
//!
//! - Block splitting: block i holds input bytes [16384·i, 16384·(i + 1)),
//!   the last block the rest ([`BLOCK_BYTES`]). Empty input is one empty
//!   block. Only the last block has BFINAL set.
//! - LZ77: [`crate::lz77`] parses each block's bytes (matches may reach back
//!   into earlier blocks, up to 32 KiB, but not forward into later ones).
//! - Block type: each block is encoded all three ways and the one with the
//!   fewest bits is written, counting the stored block's alignment padding
//!   at the actual bit position. On a tie the order is stored, fixed,
//!   dynamic.
//! - Dynamic codes: the literal/length frequencies are the block's literal
//!   and length symbols plus one end of block; the distance frequencies are
//!   its distance symbols. Code lengths come from
//!   [`crate::huffman::limited_lengths`] (limit 15; limit 7 for the
//!   code-length code) and codes from [`crate::huffman::canonical_codes`].
//!   HLIT is the last used literal/length symbol + 1 (at least 257), HDIST
//!   the last used distance symbol + 1, HCLEN the last used code-length
//!   symbol in [`CODE_LENGTH_ORDER`] order + 1 (at least 4).
//! - Code-length run-length coding, over the HLIT + HDIST lengths as one
//!   sequence (runs may cross from one to the other): each maximal run of a
//!   value v of length r is coded as follows. For v = 0: while r ≥ 11, an 18
//!   for min(r, 138) zeros; then if r ≥ 3, a 17 for r zeros; then any
//!   remaining zeros (at most 2) as literal 0s. For v ≠ 0: one literal v,
//!   then while r − 1 ≥ 3 a 16 for min(r − 1, 6) copies, then the remaining
//!   copies (at most 2) as literal v.
//! - Length and distance symbols: the symbol with the largest base not above
//!   the value, so length 258 is symbol 285 (not 284 with extra 31).

use alloc::vec;
use alloc::vec::Vec;

use crate::huffman::{canonical_codes, limited_lengths};
use crate::inflate::{
    BlockKind, CODE_LENGTH_ORDER, DIST_BASE, DIST_EXTRA, FIXED_DIST_BITS, LENGTH_BASE,
    LENGTH_EXTRA, MAX_BITS, fixed_litlen_lengths,
};
use crate::lz77::{self, Matcher, Params, Token};

/// Input bytes per block (the last block may be shorter).
pub const BLOCK_BYTES: usize = 16_384;

/// The code-length code's length limit.
const CL_MAX_BITS: u8 = 7;

/// One encoded block: its input range, tokens, and exact size each way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockPlan {
    /// First input byte.
    pub start: usize,
    /// One past the last input byte.
    pub end: usize,
    /// The LZ77 tokens of `start..end`.
    pub tokens: Vec<Token>,
    /// Bits as a stored, a fixed and a dynamic block, in that order, at the
    /// bit position where the block starts.
    pub bits: [usize; 3],
    /// The type written.
    pub kind: BlockKind,
}

/// An LSB-first bit writer.
struct BitWriter {
    bytes: Vec<u8>,
    nbits: usize,
}

impl BitWriter {
    /// A writer whose first bit lands at bit `offset` (0..8) of a byte, used
    /// to measure a block at the real alignment.
    fn at_offset(offset: usize) -> Self {
        Self {
            bytes: if offset == 0 { Vec::new() } else { vec![0] },
            nbits: offset,
        }
    }

    fn bit(&mut self, b: u32) {
        if self.nbits.is_multiple_of(8) {
            self.bytes.push(0);
        }
        *self.bytes.last_mut().expect("pushed above") |= ((b & 1) as u8) << (self.nbits % 8);
        self.nbits += 1;
    }

    /// `n` bits of `value`, least significant first.
    fn bits(&mut self, value: u32, n: u8) {
        for i in 0..n {
            self.bit(value >> i);
        }
    }

    /// A Huffman code of `len` bits, most significant first.
    fn code(&mut self, code: u16, len: u8) {
        for i in (0..len).rev() {
            self.bit(u32::from(code >> i));
        }
    }

    fn align(&mut self) {
        while !self.nbits.is_multiple_of(8) {
            self.bit(0);
        }
    }
}

/// (index into the length tables, extra value) for a match length.
fn length_index(len: u16) -> (usize, u32) {
    let i = LENGTH_BASE
        .iter()
        .rposition(|&b| b <= len)
        .expect("len >= 3");
    (i, u32::from(len - LENGTH_BASE[i]))
}

/// (distance symbol, extra value) for a distance.
fn dist_index(dist: u16) -> (usize, u32) {
    let i = DIST_BASE
        .iter()
        .rposition(|&b| b <= dist)
        .expect("dist >= 1");
    (i, u32::from(dist - DIST_BASE[i]))
}

/// A literal/length and a distance code: lengths and codes.
struct Codes {
    lit_len: Vec<u8>,
    lit_code: Vec<u16>,
    dist_len: Vec<u8>,
    dist_code: Vec<u16>,
}

impl Codes {
    fn new(lit_len: Vec<u8>, dist_len: Vec<u8>) -> Self {
        Self {
            lit_code: canonical_codes(&lit_len),
            dist_code: canonical_codes(&dist_len),
            lit_len,
            dist_len,
        }
    }

    fn fixed() -> Self {
        Self::new(fixed_litlen_lengths().to_vec(), vec![FIXED_DIST_BITS; 30])
    }

    fn lit(&self, w: &mut BitWriter, sym: usize) {
        w.code(self.lit_code[sym], self.lit_len[sym]);
    }

    /// The tokens, then end of block.
    fn write_tokens(&self, w: &mut BitWriter, tokens: &[Token]) {
        for &t in tokens {
            match t {
                Token::Literal(b) => self.lit(w, usize::from(b)),
                Token::Match { len, dist } => {
                    let (li, lx) = length_index(len);
                    self.lit(w, 257 + li);
                    w.bits(lx, LENGTH_EXTRA[li]);
                    let (di, dx) = dist_index(dist);
                    w.code(self.dist_code[di], self.dist_len[di]);
                    w.bits(dx, DIST_EXTRA[di]);
                }
            }
        }
        self.lit(w, 256);
    }
}

/// Code-length run-length coding (module docs): (symbol, extra value).
fn rle(lengths: &[u8]) -> Vec<(u8, u32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lengths.len() {
        let v = lengths[i];
        let run = lengths[i..].iter().take_while(|&&x| x == v).count();
        i += run;
        let mut r = run;
        if v == 0 {
            while r >= 11 {
                let k = r.min(138);
                out.push((18, (k - 11) as u32));
                r -= k;
            }
            if r >= 3 {
                out.push((17, (r - 3) as u32));
                r = 0;
            }
        } else {
            out.push((v, 0));
            r -= 1;
            while r >= 3 {
                let k = r.min(6);
                out.push((16, (k - 3) as u32));
                r -= k;
            }
        }
        out.extend(core::iter::repeat_n((v, 0), r));
    }
    out
}

/// Extra bits after code-length symbol `sym`.
fn cl_extra_bits(sym: u8) -> u8 {
    match sym {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    }
}

/// Header and data of a dynamic block (after BFINAL and BTYPE).
fn write_dynamic(w: &mut BitWriter, tokens: &[Token]) {
    let mut lit_freq = vec![0u32; 286];
    let mut dist_freq = vec![0u32; 30];
    lit_freq[256] = 1;
    for &t in tokens {
        match t {
            Token::Literal(b) => lit_freq[usize::from(b)] += 1,
            Token::Match { len, dist } => {
                lit_freq[257 + length_index(len).0] += 1;
                dist_freq[dist_index(dist).0] += 1;
            }
        }
    }
    let codes = Codes::new(
        limited_lengths(&lit_freq, MAX_BITS as u8),
        limited_lengths(&dist_freq, MAX_BITS as u8),
    );
    let used = |l: &[u8]| l.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
    let hlit = used(&codes.lit_len).max(257);
    let hdist = used(&codes.dist_len).max(1);
    let mut seq = codes.lit_len[..hlit].to_vec();
    seq.extend_from_slice(&codes.dist_len[..hdist]);
    let runs = rle(&seq);
    let mut cl_freq = vec![0u32; 19];
    for &(sym, _) in &runs {
        cl_freq[usize::from(sym)] += 1;
    }
    let cl_len = limited_lengths(&cl_freq, CL_MAX_BITS);
    let cl_code = canonical_codes(&cl_len);
    let ordered: Vec<u8> = CODE_LENGTH_ORDER.iter().map(|&s| cl_len[s]).collect();
    let hclen = used(&ordered).max(4);
    w.bits((hlit - 257) as u32, 5);
    w.bits((hdist - 1) as u32, 5);
    w.bits((hclen - 4) as u32, 4);
    for &l in &ordered[..hclen] {
        w.bits(u32::from(l), 3);
    }
    for &(sym, extra) in &runs {
        let s = usize::from(sym);
        w.code(cl_code[s], cl_len[s]);
        w.bits(extra, cl_extra_bits(sym));
    }
    codes.write_tokens(w, tokens);
}

/// Write one block of type `kind`.
fn write_block(w: &mut BitWriter, kind: BlockKind, raw: &[u8], tokens: &[Token], last: bool) {
    w.bit(u32::from(last));
    match kind {
        BlockKind::Stored => {
            w.bits(0, 2);
            w.align();
            let len = raw.len() as u32;
            w.bits(len, 16);
            w.bits(!len & 0xFFFF, 16);
            for &b in raw {
                w.bits(u32::from(b), 8);
            }
        }
        BlockKind::Fixed => {
            w.bits(1, 2);
            Codes::fixed().write_tokens(w, tokens);
        }
        BlockKind::Dynamic => {
            w.bits(2, 2);
            write_dynamic(w, tokens);
        }
    }
}

/// Plan and write the whole stream.
fn encode(data: &[u8], params: Params) -> (Vec<u8>, Vec<BlockPlan>) {
    // the bytes compressed (recant-meter, scripts/ship/tiers.md; std only)
    #[cfg(feature = "std")]
    recant_meter::charge(recant_meter::Unit::Deflate, data.len() as u64);
    let mut w = BitWriter::at_offset(0);
    let mut m = Matcher::new(data);
    let mut plans = Vec::new();
    let mut start = 0;
    loop {
        let end = (start + BLOCK_BYTES).min(data.len());
        let last = end == data.len();
        let tokens = lz77::parse(&mut m, start, end, params);
        let raw = &data[start..end];
        let kinds = [BlockKind::Stored, BlockKind::Fixed, BlockKind::Dynamic];
        let bits = kinds.map(|k| {
            let offset = w.nbits % 8;
            let mut s = BitWriter::at_offset(offset);
            write_block(&mut s, k, raw, &tokens, last);
            s.nbits - offset
        });
        let best = (0..3).fold(0, |b, i| if bits[i] < bits[b] { i } else { b });
        write_block(&mut w, kinds[best], raw, &tokens, last);
        plans.push(BlockPlan {
            start,
            end,
            tokens,
            bits,
            kind: kinds[best],
        });
        if last {
            return (w.bytes, plans);
        }
        start = end;
    }
}

/// The blocks [`compress`] writes, with their sizes each way.
pub fn plan(data: &[u8], params: Params) -> Vec<BlockPlan> {
    encode(data, params).1
}

/// Compress `data` into a raw DEFLATE stream (module docs).
pub fn compress(data: &[u8], params: Params) -> Vec<u8> {
    encode(data, params).0
}
