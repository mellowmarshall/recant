//! Huffman code construction for the DEFLATE encoder: length-limited code
//! lengths by package-merge, and canonical code assignment (RFC 1951
//! §3.2.2).
//!
//! # Code lengths
//!
//! [`limited_lengths`] returns, for symbol frequencies f[s] and a limit L,
//! code lengths that minimise Σ f[s]·len[s] subject to len[s] ≤ L (the
//! package-merge algorithm of Larmore and Hirschberg, 1990). Symbols with
//! f[s] = 0 get length 0 (no code). Package-merge has free choices on equal
//! weights, so the procedure is fixed as follows:
//!
//! 1. The leaves are the used symbols sorted by (frequency, symbol value),
//!    ascending.
//! 2. List 1 is the leaves. List k + 1 is the stable merge, by weight, of
//!    the leaves with the packages of list k, where the packages are the
//!    pairs (items 0 and 1), (items 2 and 3), … of list k (an odd last item
//!    is dropped) and a package weighs the sum of its two items. On equal
//!    weight a leaf comes before a package, and both inputs keep their order.
//! 3. With n used symbols, the first 2n − 2 items of list L are selected;
//!    len[s] is the number of selected items that contain leaf s.
//!
//! DEFLATE needs at least two codes in a tree (a single code would be
//! incomplete unless it has one bit, and zlib's encoder never sends that
//! form), so with fewer than two used symbols the lowest-numbered unused
//! symbols are added until two are used, and every used symbol gets length 1.
//! With exactly two used symbols both get length 1 by package-merge too.

use alloc::vec;
use alloc::vec::Vec;

/// Code lengths for `freqs` limited to `limit` bits (module docs). `freqs`
/// must have at least two entries and at most 2^limit used symbols.
pub fn limited_lengths(freqs: &[u32], limit: u8) -> Vec<u8> {
    assert!(freqs.len() >= 2, "a DEFLATE tree has at least two symbols");
    let mut lengths = vec![0u8; freqs.len()];
    let used: Vec<usize> = (0..freqs.len()).filter(|&s| freqs[s] > 0).collect();
    if used.len() < 2 {
        let mut chosen = used;
        for s in 0..freqs.len() {
            if chosen.len() == 2 {
                break;
            }
            if !chosen.contains(&s) {
                chosen.push(s);
            }
        }
        for s in chosen {
            lengths[s] = 1;
        }
        return lengths;
    }
    assert!(
        used.len() <= 1 << limit,
        "too many symbols for the length limit"
    );
    let mut leaves: Vec<(u64, Vec<usize>)> = used
        .iter()
        .map(|&s| (u64::from(freqs[s]), vec![s]))
        .collect();
    leaves.sort_by_key(|(w, syms)| (*w, syms[0]));
    let mut list = leaves.clone();
    for _ in 1..limit {
        let packages: Vec<(u64, Vec<usize>)> = list
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let mut syms = pair[0].1.clone();
                syms.extend_from_slice(&pair[1].1);
                (pair[0].0 + pair[1].0, syms)
            })
            .collect();
        list = merge(&leaves, packages);
    }
    for (_, syms) in &list[..2 * used.len() - 2] {
        for &s in syms {
            lengths[s] += 1;
        }
    }
    lengths
}

/// Stable merge by weight; on equal weight the leaf comes first.
fn merge(leaves: &[(u64, Vec<usize>)], packages: Vec<(u64, Vec<usize>)>) -> Vec<(u64, Vec<usize>)> {
    let mut out = Vec::with_capacity(leaves.len() + packages.len());
    let mut leaves = leaves.iter().cloned().peekable();
    let mut packages = packages.into_iter().peekable();
    loop {
        let take_leaf = match (leaves.peek(), packages.peek()) {
            (Some(l), Some(p)) => l.0 <= p.0,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return out,
        };
        let next = if take_leaf {
            leaves.next()
        } else {
            packages.next()
        };
        out.extend(next);
    }
}

/// Step 1 of [`canonical_codes`] (RFC 1951 §3.2.2) on 16 code lengths:
/// add one to the count of each length. A DEFLATE code length is at most
/// 15, so its count is the one at its low 4 bits. The lifter's kernel with
/// stores at a run-time index (#387): 16 read-modify-writes of `counts`.
pub fn count_lengths(lengths: &[u8; 16], counts: &mut [u16; 16]) {
    // an index loop, not an iterator (as `aes128::sub_bytes_table`)
    #[allow(clippy::needless_range_loop)]
    for i in 0..16 {
        let l = usize::from(lengths[i] & 15);
        counts[l] = counts[l].wrapping_add(1);
    }
}

/// Canonical codes for code lengths (RFC 1951 §3.2.2): codes of each length
/// are consecutive in symbol order, and all codes of length l precede, as
/// numbers shifted to a common length, all codes of length l + 1. Unused
/// symbols (length 0) get code 0. The code is a number of `lengths[s]` bits
/// to be sent most significant bit first.
pub fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    // a DEFLATE code length is at most 15: `count_lengths` masks it to 4
    // bits, the leftover lengths index with it
    debug_assert!(lengths.iter().all(|&l| l <= 15), "a code length above 15");
    let mut bl_count = [0u16; 16];
    let (chunks, rest) = lengths.as_chunks::<16>();
    for c in chunks {
        count_lengths(c, &mut bl_count);
    }
    for &l in rest {
        bl_count[usize::from(l)] += 1;
    }
    bl_count[0] = 0;
    let mut next_code = [0u16; 16];
    let mut code = 0u16;
    for bits in 1..16 {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next_code[usize::from(l)];
            next_code[usize::from(l)] += 1;
            c
        })
        .collect()
}
