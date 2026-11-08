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

/// The table of the table-driven CRC-32 (#361): entry `n` is the register
/// after eight [`step`]s of `n` with zero data bits, so one lookup does a
/// whole byte. Built at compile time from [`POLY`].
pub static TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    let mut t = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { (c >> 1) ^ POLY } else { c >> 1 };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
}

/// Feed one byte by one lookup in [`TABLE`]: the same register as
/// [`update_byte`].
pub fn update_byte_table(crc: u32, byte: u8) -> u32 {
    TABLE[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8)
}

/// Feed an 8-byte block by table lookups (the lifter's table kernel,
/// #361).
pub fn update_block(mut crc: u32, data: &[u8; 8]) -> u32 {
    // an index loop, not an iterator: rustc then inlines no function that
    // takes a pointer (whose `noalias` scope hints the lifter refuses)
    #[allow(clippy::needless_range_loop)]
    for i in 0..8 {
        crc = update_byte_table(crc, data[i]);
    }
    crc
}

/// CRC-32 of a byte string by table lookups.
pub fn checksum_table(data: &[u8]) -> u32 {
    !data
        .iter()
        .fold(0xFFFF_FFFF, |crc, &b| update_byte_table(crc, b))
}
