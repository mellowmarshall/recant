//! Dynamic-header errors, each from a real stream with one field changed.
//!
//! The base stream is the raw DEFLATE data of `rfc1951.txt.9.gz` (GNU gzip
//! 1.14, `-9 -n`; see `deflate_data/mod.rs`), whose first block is
//! dynamic. The test parses that block's header with its own reader (below,
//! written from RFC 1951 §3.2.7), then replaces exactly one field: a header
//! count, one 3-bit code-length code length, or one code-length symbol (its
//! Huffman code and extra bits). A replaced symbol may have a different bit
//! length; the bits after it move but are otherwise unchanged.
//!
//! Hand-assembled streams cover the single-code rules (zlib accepts an
//! incomplete code only when it is one code of one bit, or an empty distance
//! code).

use crate::deflate_bits;

use deflate_bits::{lsb, msb, msb_num, num, splice, to_bits};
use recant_workloads::inflate::{self, Error, Tree};

/// The code-length code order (RFC 1951 §3.2.7).
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// One code-length symbol in the header.
#[derive(Debug)]
struct ClSym {
    /// Bit position of its Huffman code.
    pos: usize,
    /// Bits of code plus extra bits.
    len: usize,
    /// The symbol, 0..=18.
    sym: u8,
    /// The first length entry it sets (literal/length entries, then
    /// distance entries from HLIT on).
    index: usize,
}

/// A parsed dynamic header.
struct Header {
    hlit: usize,
    cl_len: [u8; 19],
    cl_code: [u16; 19],
    syms: Vec<ClSym>,
}

impl Header {
    /// The bits of symbol `s` in the code-length code (it must have one).
    fn code(&self, s: u8) -> Vec<bool> {
        let l = self.cl_len[usize::from(s)];
        assert!(l > 0, "symbol {s} has no code-length code");
        msb(self.cl_code[usize::from(s)].into(), l.into())
    }

    /// Whether symbol `s` has a code.
    fn has(&self, s: u8) -> bool {
        self.cl_len[usize::from(s)] > 0
    }
}

/// Canonical codes (RFC 1951 §3.2.2), written here independently.
fn canonical(lengths: &[u8; 19]) -> [u16; 19] {
    let mut codes = [0u16; 19];
    let mut code = 0u16;
    for len in 1..=7 {
        for s in 0..19 {
            if lengths[s] == len {
                codes[s] = code;
                code += 1;
            }
        }
        code <<= 1;
    }
    codes
}

/// Parse the dynamic header of the block starting at bit 0.
fn parse(bits: &[bool]) -> Header {
    assert_eq!(num(bits, 1, 2), 2, "the first block is dynamic");
    let hlit = num(bits, 3, 5) as usize + 257;
    let hdist = num(bits, 8, 5) as usize + 1;
    let hclen = num(bits, 13, 4) as usize + 4;
    let mut cl_len = [0u8; 19];
    for (i, &s) in ORDER.iter().enumerate().take(hclen) {
        cl_len[s] = num(bits, 17 + 3 * i, 3) as u8;
    }
    let cl_code = canonical(&cl_len);
    let mut pos = 17 + 3 * hclen;
    let mut syms = Vec::new();
    let mut index = 0;
    while index < hlit + hdist {
        let (sym, clen) = (1..=7)
            .find_map(|l| {
                let c = msb_num(bits, pos, l.into());
                (0..19)
                    .find(|&s| cl_len[s] == l && u32::from(cl_code[s]) == c)
                    .map(|s| (s as u8, usize::from(l)))
            })
            .expect("a valid code-length code");
        let (extra, base) = match sym {
            16 => (2, 3),
            17 => (3, 3),
            18 => (7, 11),
            _ => (0, 1),
        };
        let count = base + num(bits, pos + clen, extra) as usize;
        syms.push(ClSym {
            pos,
            len: clen + extra,
            sym,
            index,
        });
        pos += clen + extra;
        index += count;
    }
    assert_eq!(index, hlit + hdist);
    Header {
        hlit,
        cl_len,
        cl_code,
        syms,
    }
}

/// A fixture file (the directory is described in `deflate_data/mod.rs`).
fn read(name: &str) -> Vec<u8> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/deflate");
    std::fs::read(format!("{dir}/{name}")).unwrap()
}

/// The base stream's bits and header.
fn base() -> (Vec<bool>, Header) {
    let gz = read("rfc1951.txt.9.gz");
    let bits = to_bits(&gz[10..gz.len() - 8]);
    let h = parse(&bits);
    (bits, h)
}

/// The unchanged base stream inflates (so each error below comes from the
/// one change).
#[test]
fn base_stream_is_valid() {
    let gz = read("rfc1951.txt.9.gz");
    let raw = &gz[10..gz.len() - 8];
    assert_eq!(inflate::decompress(raw).unwrap(), read("rfc1951.txt"));
    let (bits, _) = base();
    assert_eq!(splice(&bits, 0, 0, &[]), raw);
}

/// HLIT set to 30 (287 codes) or HDIST to 30 (31 codes): too many codes.
#[test]
fn too_many_codes() {
    let (bits, _) = base();
    let r = inflate::inflate(&splice(&bits, 3, 5, &lsb(30, 5)));
    assert_eq!(
        r.unwrap_err(),
        Error::TooManyCodes {
            hlit: 287,
            hdist: num(&bits, 8, 5) as usize + 1
        }
    );
    let r = inflate::inflate(&splice(&bits, 8, 5, &lsb(30, 5)));
    assert!(
        matches!(r, Err(Error::TooManyCodes { hdist: 31, .. })),
        "{r:?}"
    );
}

/// The code-length code: one length of 2 or more lowered by one gives a
/// Kraft sum above 1 (the base code is complete); one nonzero length set to
/// 0 leaves it incomplete, which is never allowed for this code.
#[test]
fn code_length_code_kraft() {
    let (bits, h) = base();
    let i = ORDER.iter().position(|&s| h.cl_len[s] >= 2).unwrap();
    let v = u32::from(h.cl_len[ORDER[i]]);
    let over = splice(&bits, 17 + 3 * i, 3, &lsb(v - 1, 3));
    assert_eq!(
        inflate::inflate(&over).unwrap_err(),
        Error::OverSubscribed(Tree::CodeLength)
    );
    let i = ORDER.iter().position(|&s| h.cl_len[s] > 0).unwrap();
    let under = splice(&bits, 17 + 3 * i, 3, &lsb(0, 3));
    assert_eq!(
        inflate::inflate(&under).unwrap_err(),
        Error::Incomplete(Tree::CodeLength)
    );
}

/// A repeat (16) as the first symbol has no previous length; the last
/// symbol replaced by an 18 for 138 zeros runs past HLIT + HDIST.
#[test]
fn bad_repeats() {
    let (bits, h) = base();
    assert!(h.has(16) && h.has(18));
    let first = &h.syms[0];
    let mut new = h.code(16);
    new.extend(lsb(0, 2));
    let r = inflate::inflate(&splice(&bits, first.pos, first.len, &new));
    assert_eq!(r.unwrap_err(), Error::BadRepeat);
    let last = h.syms.last().unwrap();
    let mut new = h.code(18);
    new.extend(lsb(127, 7));
    let r = inflate::inflate(&splice(&bits, last.pos, last.len, &new));
    assert_eq!(r.unwrap_err(), Error::BadRepeat);
}

/// The symbol that gives end of block (entry 256) its length, replaced by
/// a literal 0: no end-of-block code.
#[test]
fn missing_end_of_block() {
    let (bits, h) = base();
    let s = h
        .syms
        .iter()
        .find(|s| s.index == 256)
        .expect("a symbol starts at 256");
    assert!(s.sym <= 15 && h.has(0), "{s:?}");
    let r = inflate::inflate(&splice(&bits, s.pos, s.len, &h.code(0)));
    assert_eq!(r.unwrap_err(), Error::MissingEndOfBlock);
}

/// In the entries of `tree` (literal/length below HLIT, avoiding 256, or
/// distance from HLIT on): the first literal length symbol v ≥ 2 replaced
/// by a shorter one that has a code, w in 1..v (Kraft sum above 1), and the
/// first literal length v ≥ 1 replaced by 0 (Kraft sum below 1).
fn kraft_errors(tree: Tree) {
    let (bits, h) = base();
    let in_tree = |s: &&ClSym| match tree {
        Tree::LitLen => s.index < 256,
        _ => s.index >= h.hlit,
    };
    let s = h
        .syms
        .iter()
        .filter(in_tree)
        .find(|s| (2..=15).contains(&s.sym))
        .unwrap();
    let w = (1..s.sym).rev().find(|&w| h.has(w)).unwrap();
    let r = inflate::inflate(&splice(&bits, s.pos, s.len, &h.code(w)));
    assert_eq!(r.unwrap_err(), Error::OverSubscribed(tree), "{s:?} -> {w}");
    let s = h
        .syms
        .iter()
        .filter(in_tree)
        .find(|s| (1..=15).contains(&s.sym))
        .unwrap();
    let r = inflate::inflate(&splice(&bits, s.pos, s.len, &h.code(0)));
    assert_eq!(r.unwrap_err(), Error::Incomplete(tree), "{s:?} -> 0");
}

/// Kraft errors in the literal/length code.
#[test]
fn litlen_code_kraft() {
    kraft_errors(Tree::LitLen);
}

/// Kraft errors in the distance code.
#[test]
fn distance_code_kraft() {
    kraft_errors(Tree::Distance);
}

/// A dynamic block assembled from RFC 1951 §3.2.7 whose distance code has
/// the single length `dist_len` (0 = no distance codes), followed by the
/// data bits `data`. Literal/length lengths: 'a' (97) 1 bit, 256 and 257 2
/// bits (codes 0, 10, 11). Code-length code: 18 → 1 bit (0), 2 → 2 bits
/// (10), 0 and 1 → 3 bits (110, 111). Lengths sent: 18+86 (97 zeros), 1,
/// 18+127 (138 zeros), 18+9 (20 zeros), 2, 2, then `dist_len`.
fn hand_stream(dist_len: u32, data: &[bool]) -> Vec<u8> {
    let mut b = lsb(1, 1); // BFINAL
    b.extend(lsb(2, 2)); // BTYPE = 10
    b.extend(lsb(1, 5)); // HLIT = 258
    b.extend(lsb(0, 5)); // HDIST = 1
    b.extend(lsb(14, 4)); // HCLEN = 18: up to symbol 1 in ORDER
    for &s in &ORDER[..18] {
        let l = match s {
            18 => 1,
            2 => 2,
            0 | 1 => 3,
            _ => 0,
        };
        b.extend(lsb(l, 3));
    }
    let code = |s: u32| match s {
        18 => msb(0, 1),
        2 => msb(0b10, 2),
        0 => msb(0b110, 3),
        _ => msb(0b111, 3),
    };
    for (s, extra) in [
        (18, Some(86)),
        (1, None),
        (18, Some(127)),
        (18, Some(9)),
        (2, None),
        (2, None),
        (dist_len, None),
    ] {
        b.extend(code(s));
        b.extend(extra.map_or(vec![], |e| lsb(e, 7)));
    }
    b.extend_from_slice(data);
    splice(&b, 0, 0, &[])
}

/// A code-length code with one code of one bit (only symbol 18) or none at
/// all is rejected: zlib allows the one-bit single code only for the
/// literal/length and distance codes. The header: BFINAL 1, BTYPE 10, HLIT
/// 257, HDIST 1, HCLEN 4 (lengths of 16, 17, 18, 0 follow), then 0, 0, 1, 0
/// or all zeros.
#[test]
fn code_length_code_single_or_empty() {
    for l18 in [1, 0] {
        let mut b = [lsb(1, 1), lsb(2, 2), lsb(0, 5), lsb(0, 5), lsb(0, 4)].concat();
        for l in [0, 0, l18, 0] {
            b.extend(lsb(l, 3));
        }
        b.extend(vec![false; 64]);
        let e = inflate::inflate(&splice(&b, 0, 0, &[])).unwrap_err();
        assert_eq!(
            e,
            Error::Incomplete(Tree::CodeLength),
            "length of 18 = {l18}"
        );
    }
}

/// A single distance code of one bit is accepted (code 0, so bit 1 is no
/// code); a single code of two bits is incomplete; no distance codes at all
/// is accepted until a distance is needed.
#[test]
fn single_code_rules() {
    let (a, len3, eob) = (msb(0, 1), msb(0b11, 2), msb(0b10, 2));
    let data = [a.clone(), len3.clone(), msb(0, 1), eob.clone()].concat();
    assert_eq!(
        inflate::decompress(&hand_stream(1, &data)).unwrap(),
        b"aaaa"
    );
    let data = [a.clone(), len3.clone(), msb(1, 1), eob.clone()].concat();
    assert_eq!(
        inflate::inflate(&hand_stream(1, &data)).unwrap_err(),
        Error::InvalidCode(Tree::Distance)
    );
    assert_eq!(
        inflate::inflate(&hand_stream(2, &data)).unwrap_err(),
        Error::Incomplete(Tree::Distance)
    );
    let data = [a.clone(), eob].concat();
    assert_eq!(inflate::decompress(&hand_stream(0, &data)).unwrap(), b"a");
    let data = [a, len3, vec![false; 16]].concat();
    assert_eq!(
        inflate::inflate(&hand_stream(0, &data)).unwrap_err(),
        Error::InvalidCode(Tree::Distance)
    );
}
