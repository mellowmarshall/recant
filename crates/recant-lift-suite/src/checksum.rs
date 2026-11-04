//! Checksums, one word or one byte at a time; the caller keeps the
//! register between calls.

/// The reflected CRC-32C (Castagnoli) polynomial (RFC 3720, "iSCSI",
/// §12.1 and Appendix B.4; G. Castagnoli, S. Bräuer and M. Herrmann,
/// *IEEE Transactions on Communications* 41(6), 1993).
pub const CRC32C_POLY: u32 = 0x82f6_3b78;

/// The CRC-32C register after one 32-bit word, its bytes little-endian,
/// bit by bit, least significant first (the bitwise reflected CRC of
/// H. S. Warren, Jr., *Hacker's Delight*, 2nd ed., 2013, §14-3, "Practice", with the
/// Castagnoli polynomial). The caller starts with `!0` and
/// complements the end.
#[inline(never)]
pub fn crc32c_word(crc: u32, word: u32) -> u32 {
    let mut crc = crc ^ word;
    for _ in 0..32 {
        let mask = 0u32.wrapping_sub(crc & 1);
        crc = (crc >> 1) ^ (CRC32C_POLY & mask);
    }
    crc
}

/// The CRC-32C register after one byte, bit by bit, least significant
/// first: the same bitwise reflected CRC as [`crc32c_word`], eight steps.
#[inline(never)]
pub fn crc32c_byte(crc: u32, byte: u8) -> u32 {
    let mut crc = crc ^ u32::from(byte);
    for _ in 0..8 {
        let mask = 0u32.wrapping_sub(crc & 1);
        crc = (crc >> 1) ^ (CRC32C_POLY & mask);
    }
    crc
}

/// The Adler-32 modulus, the largest prime below `2^16` (RFC 1950,
/// "ZLIB Compressed Data Format", §2.2).
pub const ADLER_BASE: u32 = 65_521;

/// Adler-32 after one byte: zlib's one-byte path (`adler32.c`,
/// `adler32_z` with `len == 1`: two conditional subtractions, no
/// division). The register is `b << 16 | a`, both below 65521; the
/// caller starts with 1.
#[inline(never)]
pub fn adler32_byte(adler: u32, byte: u8) -> u32 {
    let mut sum2 = (adler >> 16) & 0xffff;
    let mut a = adler & 0xffff;
    a += u32::from(byte);
    if a >= ADLER_BASE {
        a -= ADLER_BASE;
    }
    sum2 += a;
    if sum2 >= ADLER_BASE {
        sum2 -= ADLER_BASE;
    }
    a | (sum2 << 16)
}

/// Fletcher-16 after one byte, the straightforward form with `% 255`
/// (J. G. Fletcher, "An Arithmetic Checksum for Serial Transmissions",
/// *IEEE Transactions on Communications* 30(1), 1982). The register is
/// `sum2 << 8 | sum1`; the caller starts with 0.
#[inline(never)]
pub fn fletcher16_byte(sums: u16, byte: u8) -> u16 {
    let sum1 = sums & 0xff;
    let sum2 = sums >> 8;
    let sum1 = (sum1 + u16::from(byte)) % 255;
    let sum2 = (sum2 + sum1) % 255;
    (sum2 << 8) | sum1
}
