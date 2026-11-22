//! Block, data and container errors, each from a real stream with one field
//! changed (fixtures described in `deflate_data/mod.rs`; the change is
//! stated on each test).
//!
//! Fixed-block corruptions use `tiny.txt.9.gz`, whose single block GNU gzip
//! wrote with the fixed code; the test walks its tokens with its own fixed
//! decoder (written from RFC 1951 §3.2.5–3.2.6) and replaces one code.

use crate::deflate_bits;
use crate::deflate_data;

use deflate_bits::{lsb, msb, msb_num, num, splice, to_bits};
use deflate_data::{inputs, random64k, read};
use recant_workloads::gzip::{self, Header};
use recant_workloads::inflate::{self, Error};
use recant_workloads::lz77::Params;
use recant_workloads::zlib;

/// The raw DEFLATE data of a `-n` gzip fixture (10-byte header, 8-byte
/// trailer).
fn raw(name: &str) -> Vec<u8> {
    let gz = read(name);
    gz[10..gz.len() - 8].to_vec()
}

/// Extra bits of length symbols 257..=285 (RFC 1951 §3.2.5).
const LEN_EXTRA: [usize; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// Base lengths of symbols 257..=285.
const LEN_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];

/// One token of a fixed block.
struct FixedTok {
    /// Bit position of the literal/length code.
    pos: usize,
    /// Its code length.
    code_len: usize,
    /// For a match: bytes produced before it, and the bit position and
    /// length (code + extra) of its distance field.
    dist: Option<(usize, usize, usize)>,
}

/// The tokens of the fixed block at bit 0 (RFC 1951 §3.2.6 codes).
fn fixed_tokens(bits: &[bool]) -> Vec<FixedTok> {
    assert_eq!(num(bits, 1, 2), 1, "a fixed block");
    let mut pos = 3;
    let mut produced = 0;
    let mut out = Vec::new();
    loop {
        let (sym, n) = match msb_num(bits, pos, 7) {
            v @ 0..=23 => (256 + v, 7),
            _ => match msb_num(bits, pos, 8) {
                v @ 48..=191 => (v - 48, 8),
                v @ 192..=199 => (280 + v - 192, 8),
                _ => (144 + msb_num(bits, pos, 9) - 400, 9),
            },
        };
        let start = pos;
        pos += n;
        if sym == 256 {
            return out;
        }
        let dist = if sym > 256 {
            let i = (sym - 257) as usize;
            let len = LEN_BASE[i] + num(bits, pos, LEN_EXTRA[i]);
            pos += LEN_EXTRA[i];
            let dsym = msb_num(bits, pos, 5) as usize;
            let dlen = 5 + dsym.saturating_sub(2) / 2;
            let field = (produced, pos, dlen);
            pos += dlen;
            produced += len as usize;
            Some(field)
        } else {
            produced += 1;
            None
        };
        out.push(FixedTok {
            pos: start,
            code_len: n,
            dist,
        });
    }
}

/// tiny.txt's fixed block: the first literal's code replaced by the 8-bit
/// code of symbol 286 (11000110); the first match's distance code replaced
/// by 5-bit symbol 30 (11110); that distance replaced by symbol 29 with 13
/// extra bits all ones (distance 32768, far beyond the bytes produced).
#[test]
fn fixed_block_symbol_errors() {
    let r = raw("tiny.txt.9.gz");
    let bits = to_bits(&r);
    assert_eq!(inflate::decompress(&r).unwrap(), read("tiny.txt"));
    let toks = fixed_tokens(&bits);
    let lit = toks.iter().find(|t| t.dist.is_none()).unwrap();
    let e = inflate::inflate(&splice(&bits, lit.pos, lit.code_len, &msb(0b1100_0110, 8)));
    assert_eq!(e.unwrap_err(), Error::InvalidLitLen(286));
    let (produced, at, len) = toks
        .iter()
        .find_map(|t| t.dist)
        .expect("tiny.txt has a match");
    let e = inflate::inflate(&splice(&bits, at, len, &msb(30, 5)));
    assert_eq!(e.unwrap_err(), Error::InvalidDistance(30));
    let far = [msb(29, 5), lsb(8191, 13)].concat();
    let e = inflate::inflate(&splice(&bits, at, len, &far));
    let want = Error::DistanceTooFar {
        distance: 32768,
        available: produced,
    };
    assert_eq!(e.unwrap_err(), want);
}

/// BTYPE set to 11 in tiny.txt's block header (bits 1 and 2 of byte 0).
#[test]
fn bad_block_type() {
    let mut r = raw("tiny.txt.9.gz");
    r[0] |= 0b110;
    assert_eq!(inflate::inflate(&r).unwrap_err(), Error::BadBlockType);
}

/// random64k.bin.9.gz starts with a stored block (header byte, then LEN at
/// bytes 1–2, NLEN at bytes 3–4, then the input's first LEN bytes): the low
/// bit of NLEN flipped.
#[test]
fn stored_length_mismatch() {
    let mut r = raw("random64k.bin.9.gz");
    let len = u16::from_le_bytes([r[1], r[2]]);
    assert_eq!(u16::from_le_bytes([r[3], r[4]]), !len);
    assert_eq!(r[5..5 + usize::from(len)], random64k()[..usize::from(len)]);
    r[3] ^= 1;
    let e = inflate::inflate(&r).unwrap_err();
    assert_eq!(
        e,
        Error::StoredLengthMismatch {
            len,
            nlen: !len ^ 1
        }
    );
}

/// Cut short: half of the RFC text's stream, tiny.txt's stream without its
/// last byte, the stored stream inside its first block's bytes, and every
/// gzip fixture without its last byte (inside ISIZE).
#[test]
fn truncated() {
    for (name, _) in inputs() {
        for level in [1, 9] {
            let gz = read(&format!("{name}.{level}.gz"));
            let e = gzip::decompress(&gz[..gz.len() - 1]).unwrap_err();
            assert_eq!(e, gzip::Error::Truncated, "{name} -{level}");
        }
    }
    let r = raw("rfc1951.txt.9.gz");
    assert_eq!(
        inflate::inflate(&r[..r.len() / 2]).unwrap_err(),
        Error::Truncated
    );
    let r = raw("tiny.txt.9.gz");
    assert_eq!(
        inflate::inflate(&r[..r.len() - 1]).unwrap_err(),
        Error::Truncated
    );
    let r = raw("random64k.bin.9.gz");
    assert_eq!(inflate::inflate(&r[..1000]).unwrap_err(), Error::Truncated);
}

/// One byte after the final block: [`inflate::inflate`] stops before it,
/// [`inflate::decompress`] rejects it.
#[test]
fn trailing_data() {
    let mut r = raw("tiny.txt.9.gz");
    let n = r.len();
    r.push(0);
    assert_eq!(inflate::inflate(&r).unwrap().consumed, n);
    assert_eq!(inflate::decompress(&r).unwrap_err(), Error::TrailingData);
}

/// gzip container errors on tiny.txt.9.gz, one byte changed each: ID2,
/// CM, a reserved FLG bit, the trailer CRC, the trailer ISIZE, BTYPE in the
/// data; and cuts: inside the trailer, inside FNAME (short.txt.name.gz),
/// and a stray byte after the member.
#[test]
fn gzip_errors() {
    let gz = read("tiny.txt.9.gz");
    let n = gz.len();
    let with = |i: usize, f: fn(u8) -> u8| {
        let mut g = gz.clone();
        g[i] = f(g[i]);
        gzip::decompress(&g).unwrap_err()
    };
    assert_eq!(with(1, |_| 0x8C), gzip::Error::BadMagic);
    assert_eq!(with(2, |_| 7), gzip::Error::BadMethod(7));
    assert_eq!(with(3, |f| f | 0x20), gzip::Error::ReservedFlags(0x20));
    assert!(matches!(
        with(n - 8, |b| b ^ 1),
        gzip::Error::CrcMismatch { .. }
    ));
    let e = with(n - 1, |b| b ^ 1);
    assert_eq!(
        e,
        gzip::Error::SizeMismatch {
            stored: 35 + (1 << 24),
            computed: 35
        }
    );
    assert_eq!(
        with(10, |b| b | 0b110),
        gzip::Error::Deflate(Error::BadBlockType)
    );
    assert_eq!(
        gzip::decompress(&gz[..n - 3]).unwrap_err(),
        gzip::Error::Truncated
    );
    let named = read("short.txt.name.gz");
    assert_eq!(
        gzip::decompress(&named[..15]).unwrap_err(),
        gzip::Error::Truncated
    );
    let mut extra = gz.clone();
    extra.push(0x1F);
    assert_eq!(
        gzip::decompress(&extra).unwrap_err(),
        gzip::Error::Truncated
    );
    assert_eq!(gzip::decompress(&[]).unwrap_err(), gzip::Error::Truncated);
}

/// FHCRC: the deflater's gzip of tiny.txt with every optional field and a
/// header CRC; one MTIME byte changed (the stored CRC16 no longer matches),
/// and the CRC16's low byte changed.
#[test]
fn gzip_header_crc() {
    let header = Header {
        header_crc: true,
        name: Some(b"tiny.txt".to_vec()),
        comment: Some(b"c".to_vec()),
        extra: Some(vec![1, 2, 0, 0]),
        ..Header::MINIMAL
    };
    let gz = gzip::compress_with_header(&read("tiny.txt"), &header, Params::DEFAULT);
    assert_eq!(gzip::decompress(&gz).unwrap(), read("tiny.txt"));
    let mut g = gz.clone();
    g[4] ^= 1;
    assert!(matches!(
        gzip::decompress(&g),
        Err(gzip::Error::HeaderCrcMismatch { .. })
    ));
    let crc_at = 10 + 2 + 4 + 9 + 2;
    let mut g = gz;
    g[crc_at] ^= 1;
    assert!(matches!(
        gzip::decompress(&g),
        Err(gzip::Error::HeaderCrcMismatch { .. })
    ));
}

/// FLG with FCHECK recomputed so that (CMF·256 + FLG) is a multiple of 31.
fn fcheck(cmf: u8, flg: u8) -> u8 {
    (0..32)
        .map(|c| (flg & 0xE0) | c)
        .find(|&f| (u16::from(cmf) * 256 + u16::from(f)) % 31 == 0)
        .unwrap()
}

/// zlib errors on rfc1951.txt.zlib, one field changed each (FCHECK
/// recomputed where stated so that check passes): FLG's low bit (FCHECK
/// wrong); CM = 7 (recomputed); CINFO = 8 (recomputed); FDICT set
/// (recomputed); the Adler-32's last byte; a byte appended; the last two
/// bytes cut; and CINFO = 0 (recomputed), a 256-byte window that the RFC
/// text's matches reach past.
#[test]
fn zlib_errors() {
    let z = read("rfc1951.txt.zlib");
    let header = |cmf: u8, flg: u8| {
        let mut v = z.clone();
        v[0] = cmf;
        v[1] = fcheck(cmf, flg);
        zlib::decompress(&v).unwrap_err()
    };
    let mut v = z.clone();
    v[1] ^= 1;
    assert_eq!(
        zlib::decompress(&v).unwrap_err(),
        zlib::Error::BadHeaderCheck
    );
    assert_eq!(header(0x77, z[1]), zlib::Error::BadMethod(7));
    assert_eq!(header(0x88, z[1]), zlib::Error::BadWindow(8));
    assert_eq!(header(z[0], z[1] | 0x20), zlib::Error::PresetDictionary);
    let small = header(0x08, z[1]);
    assert!(
        matches!(small, zlib::Error::Deflate(Error::DistanceTooFar { distance, available: 256 }) if distance > 256),
        "{small:?}"
    );
    let mut v = z.clone();
    *v.last_mut().unwrap() ^= 1;
    assert!(matches!(
        zlib::decompress(&v),
        Err(zlib::Error::AdlerMismatch { .. })
    ));
    let mut v = z.clone();
    v.push(0);
    assert_eq!(zlib::decompress(&v).unwrap_err(), zlib::Error::TrailingData);
    assert_eq!(
        zlib::decompress(&z[..z.len() - 2]).unwrap_err(),
        zlib::Error::Truncated
    );
}
