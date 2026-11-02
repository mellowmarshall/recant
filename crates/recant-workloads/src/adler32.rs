//! Adler-32 (RFC 1950 §2.2, §9): two sums modulo 65521, the largest prime
//! below 2^16. `a` starts at 1 and adds each byte; `b` starts at 0 and adds
//! each new `a`. The checksum is `b·2^16 + a`.

/// The Adler-32 modulus, the largest prime smaller than 65536.
pub const MOD: u32 = 65_521;

/// Feed `data` into a running checksum (start from 1, the checksum of the
/// empty string).
pub fn update(adler: u32, data: &[u8]) -> u32 {
    let (mut a, mut b) = (adler & 0xFFFF, adler >> 16);
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

/// Adler-32 of a byte string.
pub fn checksum(data: &[u8]) -> u32 {
    update(1, data)
}
