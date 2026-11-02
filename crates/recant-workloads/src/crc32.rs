//! CRC-32 (IEEE 802.3, the zlib/PNG CRC): reflected polynomial 0xEDB88320,
//! initial value and final xor 0xFFFFFFFF.

/// The reflected CRC-32 polynomial.
pub const POLY: u32 = 0xEDB8_8320;

/// One bit step of the reflected CRC register. This is the step whose
/// reversibility is proven in the Bend spike recorded on issue #56.
pub fn step(crc: u32, bit: bool) -> u32 {
    let shifted = crc >> 1;
    if (crc & 1 == 1) != bit {
        shifted ^ POLY
    } else {
        shifted
    }
}

/// Feed one byte, least significant bit first.
pub fn update_byte(mut crc: u32, byte: u8) -> u32 {
    for i in 0..8 {
        crc = step(crc, (byte >> i) & 1 == 1);
    }
    crc
}

/// CRC-32 of a byte string.
pub fn checksum(data: &[u8]) -> u32 {
    !data.iter().fold(0xFFFF_FFFF, |crc, &b| update_byte(crc, b))
}
