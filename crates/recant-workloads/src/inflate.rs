//! DEFLATE decoder (RFC 1951): stored, fixed-Huffman and dynamic-Huffman
//! blocks, with the RFC's alphabet tables shared by the encoder.
//!
//! # Bit order
//!
//! Bits are read from each byte least significant first (RFC 1951 §3.1.1).
//! Header fields and extra bits are numbers packed least significant bit
//! first; Huffman codes are packed most significant bit first, so a code is
//! read one bit at a time and shifted in from the right.
//!
//! # Decoding
//!
//! Huffman codes are canonical (§3.2.2): a code is fully described by its
//! code lengths, and the decoder walks the lengths 1 to 15, comparing the
//! code read so far with the first code of each length (the method of zlib's
//! `puff.c`). No lookup table is built, so there is no table-size limit.
//!
//! # Validity rules
//!
//! These are the rules zlib's `inflate` applies (`inftrees.c`, `inflate.c`),
//! checked in this order for a dynamic block:
//!
//! 1. HLIT > 286 or HDIST > 30 codes: [`Error::TooManyCodes`].
//! 2. The code-length code must be complete (Kraft sum exactly 1). Over-
//!    subscribed is [`Error::OverSubscribed`]; incomplete, including empty, is
//!    [`Error::Incomplete`]. (zlib accepts an empty code-length code but then
//!    every literal/length code it can produce lacks end-of-block, so both
//!    reject the block.)
//! 3. A repeat code 16 with no previous length, or any repeat (16, 17, 18)
//!    past HLIT + HDIST lengths: [`Error::BadRepeat`]. The lengths form one
//!    sequence, so a repeat may cross from the literal/length lengths into
//!    the distance lengths.
//! 4. Symbol 256 (end of block) must have a nonzero length:
//!    [`Error::MissingEndOfBlock`].
//! 5. The literal/length code, then the distance code: over-subscribed is an
//!    error; incomplete is an error unless the code is a single code of
//!    length 1. A distance code with no codes at all is allowed (a block of
//!    literals only); decoding a distance from it is [`Error::InvalidCode`].
//!
//! While decoding: literal/length symbols 286 and 287 and distance symbols
//! 30 and 31 (reachable only with the fixed code) are errors; a distance
//! greater than the bytes produced so far by this stream (or than the window,
//! 32 KiB unless the container says less) is [`Error::DistanceTooFar`]; input
//! ending before the final block ends is [`Error::Truncated`]. A stored block
//! whose NLEN is not the one's complement of LEN is
//! [`Error::StoredLengthMismatch`]; block type 3 is [`Error::BadBlockType`].

use alloc::vec;
use alloc::vec::Vec;

/// Base match length for length symbols 257..=285 (RFC 1951 §3.2.5).
pub const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];

/// Extra bits after length symbols 257..=285. Symbol 285 is length 258 with
/// no extra bits, not 227 + 31.
pub const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

/// Base distance for distance symbols 0..=29.
pub const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

/// Extra bits after distance symbols 0..=29.
pub const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// The order in which a dynamic header lists the code-length code lengths.
pub const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The DEFLATE window: the largest distance a match may reach back.
pub const WINDOW: usize = 32_768;

/// The longest code any DEFLATE Huffman code may use.
pub const MAX_BITS: usize = 15;

/// The fixed literal/length code lengths (§3.2.6): 8 bits for 0..=143, 9 for
/// 144..=255, 7 for 256..=279, 8 for 280..=287.
pub fn fixed_litlen_lengths() -> [u8; 288] {
    core::array::from_fn(|s| match s {
        0..=143 => 8,
        144..=255 => 9,
        256..=279 => 7,
        _ => 8,
    })
}

/// The fixed distance code: 5 bits for each of the 32 symbols (30 and 31 are
/// invalid if they occur).
pub const FIXED_DIST_BITS: u8 = 5;

/// The three Huffman codes of a dynamic block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tree {
    /// The code-length code (symbols 0..=18).
    CodeLength,
    /// The literal/length code.
    LitLen,
    /// The distance code.
    Distance,
}

/// The three block types (BTYPE 00, 01, 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// No compression.
    Stored,
    /// The fixed Huffman codes of §3.2.6.
    Fixed,
    /// Huffman codes sent in the block header.
    Dynamic,
}

/// Why a stream is not valid DEFLATE (module docs give the rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input ended before the final block did.
    Truncated,
    /// BTYPE = 11, the reserved block type.
    BadBlockType,
    /// A stored block's NLEN is not the one's complement of its LEN.
    StoredLengthMismatch {
        /// LEN as read.
        len: u16,
        /// NLEN as read.
        nlen: u16,
    },
    /// HLIT + 257 > 286 or HDIST + 1 > 30.
    TooManyCodes {
        /// Literal/length codes declared.
        hlit: usize,
        /// Distance codes declared.
        hdist: usize,
    },
    /// The code lengths give a Kraft sum above 1.
    OverSubscribed(Tree),
    /// The code lengths give a Kraft sum below 1 where that is not allowed.
    Incomplete(Tree),
    /// A repeat code with no previous length, or one running past the end.
    BadRepeat,
    /// The literal/length code has no code for end of block (256).
    MissingEndOfBlock,
    /// Literal/length symbol 286 or 287.
    InvalidLitLen(u16),
    /// Distance symbol 30 or 31.
    InvalidDistance(u16),
    /// Bits that are no code of an incomplete (or empty) code.
    InvalidCode(Tree),
    /// A match reaching before the start of the output or the window.
    DistanceTooFar {
        /// The distance decoded.
        distance: usize,
        /// How far back the match could reach.
        available: usize,
    },
    /// Bytes after the final block where none are allowed.
    TrailingData,
}

/// A decoded stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inflated {
    /// The decompressed bytes.
    pub data: Vec<u8>,
    /// Input bytes used, counting the final partial byte.
    pub consumed: usize,
    /// The type of every block, in order.
    pub blocks: Vec<BlockKind>,
}

/// An LSB-first bit reader over a byte slice.
struct BitReader<'a> {
    data: &'a [u8],
    /// Position in bits.
    pos: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Result<u32, Error> {
        let byte = self.data.get(self.pos / 8).ok_or(Error::Truncated)?;
        let b = (byte >> (self.pos % 8)) & 1;
        self.pos += 1;
        Ok(u32::from(b))
    }

    /// `n` bits as a number, least significant bit first.
    fn bits(&mut self, n: u8) -> Result<u32, Error> {
        (0..n).try_fold(0, |v, i| Ok(v | (self.bit()? << i)))
    }

    /// Skip to the next byte boundary.
    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    /// Bytes touched so far, counting a partial byte.
    fn bytes_used(&self) -> usize {
        self.pos.div_ceil(8)
    }
}

/// A canonical Huffman decoder: codes per length and symbols in code order.
struct Decoder {
    tree: Tree,
    count: [u16; MAX_BITS + 1],
    /// Symbols sorted by (code length, symbol value).
    symbols: Vec<u16>,
}

impl Decoder {
    /// Build from code lengths (0 = unused), applying the module-doc rules.
    fn new(lengths: &[u8], tree: Tree) -> Result<Self, Error> {
        let mut count = [0u16; MAX_BITS + 1];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        let mut left: i32 = 1;
        for &c in &count[1..] {
            left = 2 * left - i32::from(c);
            if left < 0 {
                return Err(Error::OverSubscribed(tree));
            }
        }
        let codes: u16 = count.iter().sum();
        // Empty, or one code of length 1; never for the code-length code.
        let may_be_incomplete =
            tree != Tree::CodeLength && (codes == 0 || (codes == 1 && count[1] == 1));
        if left > 0 && !may_be_incomplete {
            return Err(Error::Incomplete(tree));
        }
        let mut symbols = Vec::with_capacity(usize::from(codes));
        for len in 1..=MAX_BITS {
            for (s, &l) in lengths.iter().enumerate() {
                if usize::from(l) == len {
                    symbols.push(s as u16);
                }
            }
        }
        Ok(Self {
            tree,
            count,
            symbols,
        })
    }

    /// Read one symbol. `first` is the first code of the current length and
    /// `index` the position of its symbol in `symbols`. Reading stops at the
    /// longest length in use, so bits that are no code of an incomplete code
    /// fail there (an empty code fails before reading any bit).
    fn decode(&self, br: &mut BitReader) -> Result<u16, Error> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        let longest = self.count.iter().rposition(|&c| c > 0).unwrap_or(0);
        for &count in &self.count[1..=longest] {
            code |= br.bit()? as i32;
            let count = i32::from(count);
            if code - first < count {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::InvalidCode(self.tree))
    }
}

/// Decode one stream that may reach back at most `window` bytes. Stops after
/// the final block; bytes after it are not read.
pub fn inflate_window(input: &[u8], window: usize) -> Result<Inflated, Error> {
    let mut br = BitReader {
        data: input,
        pos: 0,
    };
    let mut out = Vec::new();
    let mut blocks = Vec::new();
    loop {
        let last = br.bit()? == 1;
        match br.bits(2)? {
            0 => {
                blocks.push(BlockKind::Stored);
                stored(&mut br, &mut out)?;
            }
            1 => {
                blocks.push(BlockKind::Fixed);
                let lit = Decoder::new(&fixed_litlen_lengths(), Tree::LitLen)?;
                let dist = Decoder::new(&[FIXED_DIST_BITS; 32], Tree::Distance)?;
                codes(&mut br, &mut out, &lit, &dist, window)?;
            }
            2 => {
                blocks.push(BlockKind::Dynamic);
                let (lit, dist) = dynamic_header(&mut br)?;
                codes(&mut br, &mut out, &lit, &dist, window)?;
            }
            _ => return Err(Error::BadBlockType),
        }
        if last {
            break;
        }
    }
    Ok(Inflated {
        data: out,
        consumed: br.bytes_used(),
        blocks,
    })
}

/// Decode one stream with the full 32 KiB window.
pub fn inflate(input: &[u8]) -> Result<Inflated, Error> {
    inflate_window(input, WINDOW)
}

/// Decode a raw DEFLATE stream that must fill `input` exactly (only the
/// padding bits of the last byte may follow the final block).
pub fn decompress(input: &[u8]) -> Result<Vec<u8>, Error> {
    let r = inflate(input)?;
    if r.consumed != input.len() {
        return Err(Error::TrailingData);
    }
    Ok(r.data)
}

/// A stored block: align, LEN, NLEN, then LEN raw bytes.
fn stored(br: &mut BitReader, out: &mut Vec<u8>) -> Result<(), Error> {
    br.align();
    let len = br.bits(16)? as u16;
    let nlen = br.bits(16)? as u16;
    if nlen != !len {
        return Err(Error::StoredLengthMismatch { len, nlen });
    }
    let start = br.pos / 8;
    let bytes = input_slice(br.data, start, usize::from(len))?;
    out.extend_from_slice(bytes);
    br.pos += 8 * usize::from(len);
    Ok(())
}

/// `data[start..start + len]`, or [`Error::Truncated`].
fn input_slice(data: &[u8], start: usize, len: usize) -> Result<&[u8], Error> {
    data.get(start..start + len).ok_or(Error::Truncated)
}

/// Read a dynamic block header and build its two codes.
fn dynamic_header(br: &mut BitReader) -> Result<(Decoder, Decoder), Error> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(Error::TooManyCodes { hlit, hdist });
    }
    let mut cl_lengths = [0u8; 19];
    for &sym in &CODE_LENGTH_ORDER[..hclen] {
        cl_lengths[sym] = br.bits(3)? as u8;
    }
    let cl = Decoder::new(&cl_lengths, Tree::CodeLength)?;
    let total = hlit + hdist;
    let mut lengths = vec![0u8; total];
    let mut i = 0;
    while i < total {
        let sym = cl.decode(br)?;
        let (value, repeat) = match sym {
            0..=15 => (sym as u8, 1),
            16 => {
                let prev = *i
                    .checked_sub(1)
                    .map(|p| &lengths[p])
                    .ok_or(Error::BadRepeat)?;
                (prev, 3 + br.bits(2)? as usize)
            }
            17 => (0, 3 + br.bits(3)? as usize),
            _ => (0, 11 + br.bits(7)? as usize),
        };
        if i + repeat > total {
            return Err(Error::BadRepeat);
        }
        lengths[i..i + repeat].fill(value);
        i += repeat;
    }
    if lengths[256] == 0 {
        return Err(Error::MissingEndOfBlock);
    }
    let lit = Decoder::new(&lengths[..hlit], Tree::LitLen)?;
    let dist = Decoder::new(&lengths[hlit..], Tree::Distance)?;
    Ok((lit, dist))
}

/// Decode literals and matches up to end of block.
fn codes(
    br: &mut BitReader,
    out: &mut Vec<u8>,
    lit: &Decoder,
    dist: &Decoder,
    window: usize,
) -> Result<(), Error> {
    loop {
        let sym = lit.decode(br)?;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Ok(()),
            _ => {
                let i = usize::from(sym - 257);
                if i >= LENGTH_BASE.len() {
                    return Err(Error::InvalidLitLen(sym));
                }
                let len = usize::from(LENGTH_BASE[i]) + br.bits(LENGTH_EXTRA[i])? as usize;
                let d = usize::from(dist.decode(br)?);
                if d >= DIST_BASE.len() {
                    return Err(Error::InvalidDistance(d as u16));
                }
                let distance = usize::from(DIST_BASE[d]) + br.bits(DIST_EXTRA[d])? as usize;
                let available = out.len().min(window);
                if distance > available {
                    return Err(Error::DistanceTooFar {
                        distance,
                        available,
                    });
                }
                // Byte by byte: a match may overlap the bytes it produces.
                for _ in 0..len {
                    out.push(out[out.len() - distance]);
                }
            }
        }
    }
}
