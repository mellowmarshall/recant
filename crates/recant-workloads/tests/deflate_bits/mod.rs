//! Bit-level editing of DEFLATE streams for the malformed-input tests: a
//! stream as a vector of bits in RFC 1951 order (each byte least
//! significant bit first), field readers and writers, and splicing one field
//! for another (later bits move if the lengths differ).

/// The bits of `bytes`, least significant bit of each byte first.
pub fn to_bits(bytes: &[u8]) -> Vec<bool> {
    bytes
        .iter()
        .flat_map(|&b| (0..8).map(move |i| (b >> i) & 1 == 1))
        .collect()
}

/// Pack bits back into bytes, zero-padding the last byte.
fn to_bytes(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |b, (i, &x)| b | (u8::from(x) << i))
        })
        .collect()
}

/// `n` bits at `pos` as a number, least significant bit first (header
/// fields and extra bits).
pub fn num(bits: &[bool], pos: usize, n: usize) -> u32 {
    (0..n).fold(0, |v, i| v | (u32::from(bits[pos + i]) << i))
}

/// `n` bits at `pos` as a number, most significant bit first (Huffman
/// codes).
pub fn msb_num(bits: &[bool], pos: usize, n: usize) -> u32 {
    (0..n).fold(0, |v, i| (v << 1) | u32::from(bits[pos + i]))
}

/// A field of `n` bits holding `v`, least significant bit first.
pub fn lsb(v: u32, n: usize) -> Vec<bool> {
    (0..n).map(|i| (v >> i) & 1 == 1).collect()
}

/// A Huffman code of `n` bits, most significant bit first.
pub fn msb(code: u32, n: usize) -> Vec<bool> {
    (0..n).rev().map(|i| (code >> i) & 1 == 1).collect()
}

/// Replace `bits[at..at + old_len]` with `new` and pack to bytes.
pub fn splice(bits: &[bool], at: usize, old_len: usize, new: &[bool]) -> Vec<u8> {
    let mut v = bits[..at].to_vec();
    v.extend_from_slice(new);
    v.extend_from_slice(&bits[at + old_len..]);
    to_bytes(&v)
}
