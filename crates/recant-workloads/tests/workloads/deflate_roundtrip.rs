//! The deflater: its output inflates back to the input (raw, gzip and zlib)
//! for every fixture input and the edge cases; its documented choices hold
//! (block split, smallest block type, 258-byte matches, the 32 KiB window,
//! stored blocks for incompressible data); and, in the one Tier 2 test
//! (scripts/ship/tiers.md), GNU gzip decodes its gzip output.
//!
//! The always-on tests use the inflater, which is checked against real gzip
//! and zlib output in `deflate_fixtures.rs`. The GNU gzip test fails, never
//! passes, when /usr/bin/gzip is missing.

use crate::deflate_data;

use deflate_data::{inputs, random64k, read};
use recant_workloads::deflate::{self, BLOCK_BYTES, BlockPlan};
use recant_workloads::gzip::{self, Header};
use recant_workloads::inflate::{self, BlockKind};
use recant_workloads::lz77::{Params, Token};
use recant_workloads::{crc32, zlib};
#[cfg(feature = "opt-in")]
use std::io::Write;
#[cfg(feature = "opt-in")]
use std::process::{Command, Stdio};

/// The parameter sets every case runs with.
const PARAMS: [Params; 3] = [
    Params::DEFAULT,
    Params::FAST,
    Params {
        max_chain: 1,
        lazy: true,
    },
];

/// The fixture inputs and the edge cases: empty, 1 byte, a 258-byte run and
/// runs around it, a run long enough for many 258-byte matches, a repeat at
/// exactly 32768 bytes back, one at 32769 (out of reach), and a text with
/// every byte value.
fn cases() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = inputs()
        .into_iter()
        .map(|(n, d)| (n.to_string(), d))
        .collect();
    v.push(("one byte".into(), vec![0x5A]));
    for n in [257, 258, 259, 260, 261, 516, 517, 1000] {
        v.push((format!("run of {n}"), vec![b'x'; n]));
    }
    v.push(("far repeat 32768".into(), far_repeat(32_768)));
    v.push(("far repeat 32769".into(), far_repeat(32_769)));
    v.push(("all bytes".into(), (0..=255u8).cycle().take(5000).collect()));
    v
}

/// `gap` pseudo-random bytes, then their first 300 again: the repeat is
/// exactly `gap` bytes back.
fn far_repeat(gap: usize) -> Vec<u8> {
    let r = random64k();
    let mut d = r[..gap].to_vec();
    d.extend_from_slice(&r[..300]);
    d
}

/// The bytes a block's tokens stand for, given the output before it.
fn expand(out: &mut Vec<u8>, tokens: &[Token]) {
    for &t in tokens {
        match t {
            Token::Literal(b) => out.push(b),
            Token::Match { len, dist } => {
                for _ in 0..len {
                    out.push(out[out.len() - usize::from(dist)]);
                }
            }
        }
    }
}

/// Raw, gzip and zlib streams decode to the input with every parameter set.
#[test]
fn round_trip_all_cases() {
    for (what, data) in cases() {
        for p in PARAMS {
            let raw = deflate::compress(&data, p);
            assert_eq!(inflate::decompress(&raw).unwrap(), data, "{what} {p:?}");
            let gz = gzip::compress_with_header(&data, &Header::MINIMAL, p);
            assert_eq!(gzip::decompress(&gz).unwrap(), data, "{what} {p:?}");
            let z = zlib::compress_with(&data, p);
            assert_eq!(zlib::decompress(&z).unwrap(), data, "{what} {p:?}");
        }
    }
}

/// The plan obeys the module rules: blocks of 16384 input bytes (one empty
/// block for empty input); tokens that expand to exactly the block's bytes,
/// with lengths 3..=258 and distances 1..=32768; the type written is the
/// smallest of the three sizes, first in the order stored, fixed, dynamic on
/// a tie; the sizes add up to the stream length; the inflater sees the same
/// block types.
#[test]
fn plan_follows_the_rules() {
    for (what, data) in cases() {
        for p in PARAMS {
            let plan = deflate::plan(&data, p);
            let starts: Vec<usize> = plan.iter().map(|b| b.start).collect();
            let want: Vec<usize> = (0..data.len().div_ceil(BLOCK_BYTES).max(1))
                .map(|i| i * BLOCK_BYTES)
                .collect();
            assert_eq!(starts, want, "{what}");
            let mut out = Vec::new();
            let mut total_bits = 0;
            for b in &plan {
                assert_eq!(b.end, (b.start + BLOCK_BYTES).min(data.len()), "{what}");
                expand(&mut out, &b.tokens);
                assert_eq!(out.len(), b.end, "{what}");
                for t in &b.tokens {
                    if let Token::Match { len, dist } = *t {
                        assert!((3..=258).contains(&len) && (1..=32768).contains(&dist));
                    }
                }
                let min = *b.bits.iter().min().unwrap();
                let first = b.bits.iter().position(|&x| x == min).unwrap();
                let kinds = [BlockKind::Stored, BlockKind::Fixed, BlockKind::Dynamic];
                assert_eq!(b.kind, kinds[first], "{what} {:?}", b.bits);
                total_bits += min;
            }
            assert_eq!(out, data, "{what}");
            let raw = deflate::compress(&data, p);
            assert_eq!(raw.len(), total_bits.div_ceil(8), "{what}");
            let kinds: Vec<BlockKind> = plan.iter().map(|b| b.kind).collect();
            assert_eq!(inflate::inflate(&raw).unwrap().blocks, kinds, "{what}");
        }
    }
}

/// A stored block's size is exact: 3 header bits, padding to the byte
/// boundary from where the block starts, LEN and NLEN, then the bytes.
#[test]
fn stored_size_is_exact() {
    let data = random64k();
    let plan = deflate::plan(&data, Params::DEFAULT);
    let mut pos = 0;
    for b in &plan {
        let pad = (8 - (pos + 3) % 8) % 8;
        assert_eq!(b.bits[0], 3 + pad + 32 + 8 * (b.end - b.start));
        pos += b.bits[0].min(b.bits[1]).min(b.bits[2]);
    }
}

/// A tie in size goes to the earlier type in the order stored, fixed,
/// dynamic. The 30 distinct bytes 144..=173 (no repeats, so 30 literals)
/// cost 3 + 30·9 + 7 = 280 bits as a fixed block (9-bit literal codes) and
/// 3 + 5 + 32 + 30·8 = 280 bits as a stored block from bit 0, and the
/// dynamic block happens to cost 280 bits too (3 header bits, a 123-bit code
/// description, then 31 equal-frequency codes: 30 of five bits, one of
/// four).
/// All three tie, and the stored block is written.
#[test]
fn size_tie_prefers_stored() {
    let data: Vec<u8> = (144..=173).collect();
    let plan = deflate::plan(&data, Params::DEFAULT);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].bits, [280, 280, 280]);
    assert_eq!(plan[0].kind, BlockKind::Stored);
}

/// Incompressible data forces stored blocks: the pseudo-random input is four
/// stored blocks, and the stream is the input plus 5 bytes per block.
#[test]
fn random_data_is_stored() {
    let data = random64k();
    let raw = deflate::compress(&data, Params::DEFAULT);
    let r = inflate::inflate(&raw).unwrap();
    assert_eq!(r.blocks, [BlockKind::Stored; 4]);
    assert_eq!(r.data, data);
    assert_eq!(raw.len(), data.len() + 4 * 5);
}

/// The expected block types for the fixture texts, as gzip chose them too:
/// the 35-byte text is one fixed block (a dynamic header costs more than it
/// saves there), the 121-byte text one dynamic block, the RFC text three
/// dynamic blocks; empty input is one fixed block of 10 bits (2 bytes).
#[test]
fn block_types_for_texts() {
    let kinds = |d: &[u8]| -> Vec<BlockKind> {
        deflate::plan(d, Params::DEFAULT)
            .iter()
            .map(|b| b.kind)
            .collect()
    };
    assert_eq!(kinds(&read("tiny.txt")), [BlockKind::Fixed]);
    assert_eq!(kinds(&read("short.txt")), [BlockKind::Dynamic]);
    assert_eq!(kinds(&read("rfc1951.txt")), [BlockKind::Dynamic; 3]);
    assert_eq!(kinds(&[]), [BlockKind::Fixed]);
    assert_eq!(deflate::compress(&[], Params::DEFAULT), [0x03, 0x00]);
}

/// Long runs give 258-byte matches at distance 1 (symbol 285): 1 + 258·k
/// bytes are one literal and k matches; 260 bytes leave a 1-byte tail.
#[test]
fn runs_give_258_byte_matches() {
    let tokens = |n: usize| -> Vec<Token> {
        let plan: Vec<BlockPlan> = deflate::plan(&vec![b'x'; n], Params::DEFAULT);
        plan.into_iter().flat_map(|b| b.tokens).collect()
    };
    let m258 = Token::Match { len: 258, dist: 1 };
    assert_eq!(tokens(259), [Token::Literal(b'x'), m258]);
    assert_eq!(tokens(517), [Token::Literal(b'x'), m258, m258]);
    assert_eq!(
        tokens(260),
        [Token::Literal(b'x'), m258, Token::Literal(b'x')]
    );
    let zeros = deflate::plan(&vec![0; 100_000], Params::DEFAULT);
    let full = zeros[0]
        .tokens
        .iter()
        .filter(|&&t| t == Token::Match { len: 258, dist: 1 });
    assert_eq!(full.count(), (16_384 - 1) / 258);
}

/// A match at exactly 32768 bytes back is found (from the third block into
/// the first); one at 32769 is not.
#[test]
fn window_edge() {
    let tokens = |d: &[u8]| -> Vec<Token> {
        deflate::plan(d, Params::DEFAULT)
            .into_iter()
            .flat_map(|b| b.tokens)
            .collect()
    };
    let near = tokens(&far_repeat(32_768));
    assert!(near.contains(&Token::Match {
        len: 258,
        dist: 32_768
    }));
    let far = deflate::plan(&far_repeat(32_769), Params::DEFAULT);
    // The last block is byte 32768 then the out-of-reach repeat: almost all
    // literals (a chance 3-byte match in random data is rare), and no match
    // long enough to be the 300-byte repeat.
    let tail = &far.last().unwrap().tokens;
    assert!(tail.iter().all(|t| match *t {
        Token::Match { len, .. } => len < 10,
        Token::Literal(_) => true,
    }));
    let literals = tail
        .iter()
        .filter(|t| matches!(t, Token::Literal(_)))
        .count();
    assert!(literals >= 280, "{literals} literals");
}

/// The output is a function of the input and the parameters: compressing
/// twice gives the same bytes, and the gzip header fields round-trip.
#[test]
fn deterministic_and_header_fields() {
    let data = read("rfc1951.txt");
    assert_eq!(
        deflate::compress(&data, Params::DEFAULT),
        deflate::compress(&data, Params::DEFAULT)
    );
    let header = full_header();
    let gz = gzip::compress_with_header(&data, &header, Params::FAST);
    let m = gzip::members(&gz).unwrap();
    assert_eq!(m[0].header, header);
    assert_eq!(m[0].data, data);
    assert_eq!(gz[3], 0x1F, "FTEXT | FHCRC | FEXTRA | FNAME | FCOMMENT");
}

/// The exact bytes, since the encoder's output is part of the golden model.
///
/// "abcabcabcabc" is three literals and a match of length 9 at distance 3,
/// in one fixed block, packed by hand from RFC 1951 §3.2.6: BFINAL 1, BTYPE
/// 01; 'a', 'b', 'c' as the 8-bit codes 0x91, 0x92, 0x93; length 9 as
/// symbol 263, 7-bit code 0000111, no extra bits; distance 3 as symbol 2,
/// 5-bit code 00010; end of block 0000000; 46 bits, so 4B 4C 4A 86 23 00.
///
/// The RFC text's streams are pinned by length and CRC-32 for each
/// parameter set: a regression pin made by this encoder (GNU gzip decodes
/// the same bytes in the ignored test), which changes only with a
/// documented rule.
#[test]
fn output_bytes_pinned() {
    let small = deflate::compress(b"abcabcabcabc", Params::DEFAULT);
    assert_eq!(small, [0x4B, 0x4C, 0x4A, 0x86, 0x23, 0x00]);
    let rfc = read("rfc1951.txt");
    let got: Vec<(usize, u32)> = PARAMS
        .iter()
        .map(|&p| {
            let c = deflate::compress(&rfc, p);
            (c.len(), crc32::checksum(&c))
        })
        .collect();
    let want = [
        (11_111, 4_114_108_609),
        (11_814, 762_775_965),
        (12_726, 704_918_699),
    ];
    assert_eq!(got, want);
}

/// A header with every optional field.
fn full_header() -> Header {
    Header {
        text: true,
        mtime: 1_793_577_600,
        xfl: 0,
        os: 3,
        extra: Some(b"RC\x04\x00slc4".to_vec()),
        name: Some(b"rfc1951.txt".to_vec()),
        comment: Some(b"recant workload slice 4".to_vec()),
        header_crc: true,
    }
}

/// GNU gzip decodes the deflater's gzip output, for every case, parameter
/// set, and with every optional header field. Requires /usr/bin/gzip and
/// fails without it.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic workloads deflate sweep"]
fn gnu_gzip_decodes_deflater_output() {
    let gzip_path = std::path::Path::new("/usr/bin/gzip");
    assert!(
        gzip_path.exists(),
        "/usr/bin/gzip is missing: this test needs GNU gzip"
    );
    let decode = |gz: Vec<u8>| -> Vec<u8> {
        let mut child = Command::new(gzip_path)
            .args(["-d", "-c"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run gzip");
        let (mut stdin, n) = (child.stdin.take().unwrap(), gz.len());
        let writer = std::thread::spawn(recant_meter::carry(move || stdin.write_all(&gz).unwrap()));
        let out = child.wait_with_output().unwrap();
        writer.join().unwrap();
        recant_meter::charge(recant_meter::Unit::Extern, (n + out.stdout.len()) as u64);
        assert!(out.status.success(), "gzip -d failed");
        out.stdout
    };
    let mut runs = 0;
    for (what, data) in cases() {
        for p in PARAMS {
            let gz = gzip::compress_with_header(&data, &Header::MINIMAL, p);
            assert_eq!(decode(gz), data, "{what} {p:?}");
            runs += 1;
        }
    }
    let data = read("rfc1951.txt");
    let gz = gzip::compress_with_header(&data, &full_header(), Params::DEFAULT);
    assert_eq!(decode(gz), data, "all header fields");
    println!("GNU gzip decoded {} streams", runs + 1);
}
