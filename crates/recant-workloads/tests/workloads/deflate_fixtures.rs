//! The inflater against real tool output (fixtures described in
//! `deflate_data/mod.rs`): every GNU gzip `-1` and `-9` file inflates to its
//! input exactly, with the trailer CRC-32 and ISIZE equal to the CRC-32
//! ([`crc32`], checked against published vectors elsewhere) and length of
//! the input; Python zlib output unwraps with its Adler-32; and two
//! hand-assembled streams whose every byte is explained here.

use crate::deflate_data;

use deflate_data::{inputs, random64k, read};
use recant_workloads::inflate::{self, BlockKind};
use recant_workloads::{adler32, crc32, gzip, zlib};

/// Each `.gz` fixture: gunzip gives the input; the trailer holds its CRC-32
/// and length; the raw DEFLATE data between the 10-byte header (no optional
/// fields with `-n`) and the 8-byte trailer inflates on its own and fills
/// that span exactly.
#[test]
fn gzip_fixtures_inflate_exactly() {
    for (name, input) in inputs() {
        for level in [1, 9] {
            let gz = read(&format!("{name}.{level}.gz"));
            let what = format!("{name} -{level}");
            assert_eq!(gzip::decompress(&gz).expect(&what), input, "{what}");
            let n = gz.len();
            let crc = u32::from_le_bytes(gz[n - 8..n - 4].try_into().unwrap());
            let isize = u32::from_le_bytes(gz[n - 4..].try_into().unwrap());
            assert_eq!(crc, crc32::checksum(&input), "{what} CRC");
            assert_eq!(isize, input.len() as u32, "{what} ISIZE");
            assert_eq!(gz[3], 0, "{what}: -n writes no optional fields");
            let raw = inflate::decompress(&gz[10..n - 8]).expect(&what);
            assert_eq!(raw, input, "{what} raw");
        }
    }
}

/// The block types gzip chose, as the inflater reports them: the RFC text,
/// the short text and the zeros are dynamic-Huffman, the tiny text
/// fixed-Huffman, the pseudo-random bytes stored (gzip's own stored path,
/// two blocks), the empty input one fixed block holding only end of block.
#[test]
fn gzip_fixture_block_types() {
    let kinds = |name: &str| {
        let gz = read(name);
        inflate::inflate(&gz[10..]).unwrap().blocks
    };
    for level in [1, 9] {
        let rfc = kinds(&format!("rfc1951.txt.{level}.gz"));
        assert!(rfc.iter().all(|&k| k == BlockKind::Dynamic), "{rfc:?}");
        assert_eq!(
            kinds(&format!("short.txt.{level}.gz")),
            [BlockKind::Dynamic]
        );
        assert_eq!(kinds(&format!("tiny.txt.{level}.gz")), [BlockKind::Fixed]);
        let zeros = kinds(&format!("zeros100k.bin.{level}.gz"));
        assert!(zeros.iter().all(|&k| k == BlockKind::Dynamic), "{zeros:?}");
        let random = kinds(&format!("random64k.bin.{level}.gz"));
        assert_eq!(random, [BlockKind::Stored, BlockKind::Stored]);
        assert_eq!(kinds(&format!("empty.bin.{level}.gz")), [BlockKind::Fixed]);
    }
}

/// The gzip header fields of a file made without `-n`: FNAME, MTIME, XFL = 2
/// (`-9`), OS = 3 (Unix).
#[test]
fn gzip_fname_header() {
    let members = gzip::members(&read("short.txt.name.gz")).unwrap();
    assert_eq!(members.len(), 1);
    let h = &members[0].header;
    assert_eq!(h.name.as_deref(), Some(&b"short.txt"[..]));
    assert_eq!((h.mtime, h.xfl, h.os), (1_793_577_600, 2, 3));
    assert_eq!(
        (h.extra.clone(), h.comment.clone(), h.header_crc),
        (None, None, false)
    );
    assert_eq!(members[0].data, read("short.txt"));
}

/// A gzip file is a series of members (RFC 1952 §2.2): three fixtures back
/// to back give their inputs back to back, and each member is reported.
#[test]
fn gzip_multiple_members() {
    let mut cat = read("short.txt.9.gz");
    cat.extend(read("empty.bin.1.gz"));
    cat.extend(read("rfc1951.txt.1.gz"));
    let mut want = read("short.txt");
    want.extend(read("rfc1951.txt"));
    assert_eq!(gzip::decompress(&cat).unwrap(), want);
    assert_eq!(gzip::members(&cat).unwrap().len(), 3);
}

/// The zlib fixtures unwrap to their inputs; the trailer is the Adler-32 of
/// the input, big-endian. The RFC text is long enough that both Adler sums
/// wrap modulo 65521 many times.
#[test]
fn zlib_fixtures_inflate_exactly() {
    for name in ["rfc1951.txt", "short.txt"] {
        let z = read(&format!("{name}.zlib"));
        let input = read(name);
        assert_eq!((z[0], z[1]), (0x78, 0xDA), "{name}: level 9 header");
        assert_eq!(zlib::decompress(&z).unwrap(), input, "{name}");
        let n = z.len();
        let stored = u32::from_be_bytes(z[n - 4..].try_into().unwrap());
        assert_eq!(stored, adler32::checksum(&input), "{name}");
    }
}

/// Adler-32 of "Wikipedia" is 0x11E60398 (the worked example of the
/// Wikipedia article on Adler-32: a = 920 = 0x398, b = 4582 = 0x11E6). The
/// empty string gives 1. Bytes fed in two parts give the same result.
#[test]
fn adler32_published_value() {
    assert_eq!(adler32::checksum(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(adler32::checksum(b""), 1);
    let data = random64k();
    let (a, b) = data.split_at(12_345);
    assert_eq!(
        adler32::update(adler32::checksum(a), b),
        adler32::checksum(&data)
    );
}

/// A stream of two stored blocks, assembled byte by byte from RFC 1951
/// §3.2.3–3.2.4:
///
/// ```text
/// 00        BFINAL = 0 (bit 0), BTYPE = 00 (bits 1–2), 5 padding bits
/// 02 00     LEN = 2, little-endian
/// FD FF     NLEN = !2 = 0xFFFD
/// 48 69     the two bytes "Hi"
/// 01        BFINAL = 1, BTYPE = 00, padding
/// 00 00     LEN = 0
/// FF FF     NLEN = 0xFFFF
/// ```
///
/// Wrapped in zlib: CMF = 0x78, FLG = 0x01 (0x7801 = 30721 = 31·991; FLEVEL
/// = 0, FDICT = 0), then the Adler-32 of "Hi": a = 1 + 72 + 105 = 178 =
/// 0xB2, b = (1 + 72) + 178 = 251 = 0xFB, so 00 FB 00 B2.
#[test]
fn hand_assembled_stored_blocks() {
    let raw = [
        0x00, 0x02, 0x00, 0xFD, 0xFF, b'H', b'i', 0x01, 0x00, 0x00, 0xFF, 0xFF,
    ];
    let r = inflate::inflate(&raw).unwrap();
    assert_eq!(r.data, b"Hi");
    assert_eq!(r.blocks, [BlockKind::Stored, BlockKind::Stored]);
    assert_eq!(r.consumed, raw.len());
    let mut z = vec![0x78, 0x01];
    z.extend_from_slice(&raw);
    z.extend_from_slice(&[0x00, 0xFB, 0x00, 0xB2]);
    assert_eq!(zlib::decompress(&z).unwrap(), b"Hi");
}

/// A fixed-Huffman block assembled bit by bit from RFC 1951 §3.2.6: "a"
/// then a match of length 3 at distance 1, so "aaaa".
///
/// ```text
/// bit 0      BFINAL = 1
/// bits 1–2   BTYPE = 01 (LSB first: 1, 0)
/// 'a' = 97   8-bit code 0x30 + 97 = 0x91 = 10010001, sent MSB first
/// 257        7-bit code 0000001 (length 3, no extra bits)
/// dist 1     5-bit code 00000 (symbol 0, no extra bits)
/// 256        7-bit code 0000000
/// ```
///
/// Packed LSB first: 1,1,0 | 1,0,0,1,0 → byte 0 = 0b0100_1011 = 0x4B;
/// 0,0,1 | 0,0,0,0,0 → byte 1 = 0b0000_0100 = 0x04; 0,1 | 0,0,0,0,0 |
/// 0 → byte 2 = 0b0000_0010 = 0x02; 0,0,0,0,0,0 then padding → byte 3 =
/// 0x00.
///
/// The same block with distance 2 (5-bit code 00001) reaches one byte before
/// the start: byte 2 becomes 0,1 | 0,0,0,0,1 | 0 = 0x42, and the error
/// reports distance 2 with 1 byte available (the exact boundary).
#[test]
fn hand_assembled_fixed_block() {
    let raw = [0x4B, 0x04, 0x02, 0x00];
    let r = inflate::inflate(&raw).unwrap();
    assert_eq!(r.data, b"aaaa");
    assert_eq!(r.blocks, [BlockKind::Fixed]);
    assert_eq!(r.consumed, 4);
    let far = inflate::inflate(&[0x4B, 0x04, 0x42, 0x00]).unwrap_err();
    let want = inflate::Error::DistanceTooFar {
        distance: 2,
        available: 1,
    };
    assert_eq!(far, want);
}

/// The alphabet tables, typed from RFC 1951 as published: §3.2.5 (length
/// codes 257..285 with their extra bits and lengths, distance codes 0..29
/// with their extra bits and distances), §3.2.6 (fixed code lengths) and
/// §3.2.7 (code-length code order).
#[test]
fn rfc1951_tables() {
    // (code, extra bits, first length) rows of the §3.2.5 length table.
    let lengths: [(u16, u8, u16); 29] = [
        (257, 0, 3),
        (258, 0, 4),
        (259, 0, 5),
        (260, 0, 6),
        (261, 0, 7),
        (262, 0, 8),
        (263, 0, 9),
        (264, 0, 10),
        (265, 1, 11),
        (266, 1, 13),
        (267, 1, 15),
        (268, 1, 17),
        (269, 2, 19),
        (270, 2, 23),
        (271, 2, 27),
        (272, 2, 31),
        (273, 3, 35),
        (274, 3, 43),
        (275, 3, 51),
        (276, 3, 59),
        (277, 4, 67),
        (278, 4, 83),
        (279, 4, 99),
        (280, 4, 115),
        (281, 5, 131),
        (282, 5, 163),
        (283, 5, 195),
        (284, 5, 227),
        (285, 0, 258),
    ];
    for (i, &(code, extra, base)) in lengths.iter().enumerate() {
        assert_eq!(usize::from(code - 257), i);
        assert_eq!(
            (inflate::LENGTH_BASE[i], inflate::LENGTH_EXTRA[i]),
            (base, extra),
            "{code}"
        );
    }
    // (code, extra bits, first distance) rows of the §3.2.5 distance table.
    let dists: [(u8, u16); 30] = [
        (0, 1),
        (0, 2),
        (0, 3),
        (0, 4),
        (1, 5),
        (1, 7),
        (2, 9),
        (2, 13),
        (3, 17),
        (3, 25),
        (4, 33),
        (4, 49),
        (5, 65),
        (5, 97),
        (6, 129),
        (6, 193),
        (7, 257),
        (7, 385),
        (8, 513),
        (8, 769),
        (9, 1025),
        (9, 1537),
        (10, 2049),
        (10, 3073),
        (11, 4097),
        (11, 6145),
        (12, 8193),
        (12, 12289),
        (13, 16385),
        (13, 24577),
    ];
    for (i, &(extra, base)) in dists.iter().enumerate() {
        assert_eq!(
            (inflate::DIST_BASE[i], inflate::DIST_EXTRA[i]),
            (base, extra),
            "{i}"
        );
    }
    let order = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    assert_eq!(inflate::CODE_LENGTH_ORDER, order);
    let fixed = inflate::fixed_litlen_lengths();
    let runs = [(0..144, 8), (144..256, 9), (256..280, 7), (280..288, 8)];
    for (range, len) in runs {
        assert!(fixed[range].iter().all(|&l| l == len));
    }
    assert_eq!(inflate::FIXED_DIST_BITS, 5);
}
