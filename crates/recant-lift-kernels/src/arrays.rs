//! The lifter's fourth fixture (#360): real Rust that reads and writes
//! fixed-size arrays and scalars passed by reference
//! (`recant_lift::memory`). The tests compile this file alone, as the
//! crate `arrays` (it is no module of the fixture crate, so the
//! fixture's functions and counts stay as they are). The kernel is the
//! workload suite's own ChaCha20 rounds (`chacha20::rounds`, from the
//! workloads' source file), lifted by its path `arrays::chacha20::rounds`;
//! the table kernel (#361) is the suite's table-driven CRC-32 of a block,
//! `arrays::crc32::update_block`; the byte-table kernel (#368) is the
//! suite's AES SubBytes by S-box lookups, `arrays::aes128::sub_bytes_table`;
//! the kernel with stores at a run-time index (#387) is the suite's
//! DEFLATE code-length count, `arrays::huffman::count_lengths`.
#![cfg_attr(target_os = "none", no_std)]
// the workloads' sources name `alloc::vec::Vec`
extern crate alloc;

#[path = "../../recant-workloads/src/aes128.rs"]
pub mod aes128;
#[path = "../../recant-workloads/src/chacha20.rs"]
pub mod chacha20;
#[path = "../../recant-workloads/src/crc32.rs"]
pub mod crc32;
#[path = "../../recant-workloads/src/huffman.rs"]
pub mod huffman;

/// A result written through a `&mut` scalar (#263): a load, an add and a
/// store back.
#[inline(never)]
pub fn accumulate(x: &mut u32, y: u32) {
    *x = x.wrapping_add(y);
}

/// Two arrays, one written and one read, and a returned word: the
/// layout puts `a` at words 0..4 and `b` at 4..8.
#[inline(never)]
pub fn mix(a: &mut [u32; 4], b: &[u32; 4]) -> u32 {
    a[0] = a[0].wrapping_add(b[3]);
    a[3] ^= b[0].rotate_left(7);
    a[1].wrapping_sub(b[1])
}

/// Narrow words: `u8` elements, each in its own data word.
#[inline(never)]
pub fn bytes(s: &mut [u8; 4]) {
    s.swap(0, 3);
    s[1] = s[1].wrapping_add(s[2]);
}

/// Refused: a store in a loop (not in the block that returns).
#[inline(never)]
pub fn refused_loop_store(s: &mut [u32; 4], n: u32) {
    for k in 0..n {
        s[(k & 3) as usize] = k;
    }
}

/// A load at a run-time index the lifter bounds (`i & 7` below 8, #361):
/// MXOR from the read-only array.
#[inline(never)]
pub fn lookup(t: &[u32; 8], i: u32) -> u32 {
    t[(i & 7) as usize]
}

/// A store at a run-time index (#387): the shadow and a history word.
#[inline(never)]
pub fn store_index(t: &mut [u32; 8], i: u32, v: u32) {
    t[(i & 7) as usize] = v;
}
