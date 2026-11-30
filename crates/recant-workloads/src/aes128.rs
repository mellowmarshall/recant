//! AES-128 (FIPS-197): encryption, decryption and a per-round step. The S-box is computed from its definition
//! (multiplicative inverse in GF(2^8), then the affine map) instead of being
//! typed in as a table.

/// Multiplication in GF(2^8) modulo x^8 + x^4 + x^3 + x + 1.
pub const fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    while b != 0 {
        if b & 1 == 1 {
            p ^= a;
        }
        let carry = a & 0x80 != 0;
        a <<= 1;
        if carry {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

/// Multiplicative inverse in GF(2^8) (a^254), with 0 mapped to 0.
const fn ginv(a: u8) -> u8 {
    let mut result = 1u8;
    let mut base = a;
    let mut e = 254u8;
    while e != 0 {
        if e & 1 == 1 {
            result = gmul(result, base);
        }
        base = gmul(base, base);
        e >>= 1;
    }
    if a == 0 { 0 } else { result }
}

/// The AES S-box (FIPS-197 §5.1.1). Never inlined (#1026): each caller
/// calls one copy, which the lifter lifts once as a procedure.
#[inline(never)]
pub const fn sbox(a: u8) -> u8 {
    let b = ginv(a);
    b ^ b.rotate_left(1) ^ b.rotate_left(2) ^ b.rotate_left(3) ^ b.rotate_left(4) ^ 0x63
}

/// The S-box as a table, built at compile time from [`sbox`] (the
/// lifter's byte-table kernel, #368).
pub const SBOX: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut n = 0;
    while n < 256 {
        t[n] = sbox(n as u8);
        n += 1;
    }
    t
};

/// SubBytes by lookups in [`SBOX`]: the same state as the computed S-box
/// gives.
pub fn sub_bytes_table(s: &mut [u8; 16]) {
    // an index loop, not an iterator (as `crc32::update_block`)
    #[allow(clippy::needless_range_loop)]
    for i in 0..16 {
        s[i] = SBOX[s[i] as usize];
    }
}

/// The 11 round keys of AES-128 (FIPS-197 §5.2).
pub fn expand_key(key: &[u8; 16]) -> [[u8; 16]; 11] {
    let mut w = [[0u8; 4]; 44];
    for (i, word) in w.iter_mut().take(4).enumerate() {
        word.copy_from_slice(&key[4 * i..4 * i + 4]);
    }
    let mut rcon = 1u8;
    for i in 4..44 {
        let mut t = w[i - 1];
        if i % 4 == 0 {
            t = [sbox(t[1]) ^ rcon, sbox(t[2]), sbox(t[3]), sbox(t[0])];
            rcon = gmul(rcon, 2);
        }
        for j in 0..4 {
            w[i][j] = w[i - 4][j] ^ t[j];
        }
    }
    let mut keys = [[0u8; 16]; 11];
    for (r, k) in keys.iter_mut().enumerate() {
        for j in 0..4 {
            k[4 * j..4 * j + 4].copy_from_slice(&w[4 * r + j]);
        }
    }
    keys
}

fn add_round_key(s: &mut [u8; 16], k: &[u8; 16]) {
    for i in 0..16 {
        s[i] ^= k[i];
    }
}

fn sub_bytes(s: &mut [u8; 16]) {
    for x in s.iter_mut() {
        *x = sbox(*x);
    }
}

/// The state is column-major: byte `r + 4c` is row `r`, column `c`.
fn shift_rows(s: &mut [u8; 16]) {
    let old = *s;
    for r in 0..4 {
        for c in 0..4 {
            s[r + 4 * c] = old[r + 4 * ((c + r) % 4)];
        }
    }
}

fn mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let col = [s[4 * c], s[4 * c + 1], s[4 * c + 2], s[4 * c + 3]];
        for r in 0..4 {
            s[4 * c + r] =
                gmul(col[r], 2) ^ gmul(col[(r + 1) % 4], 3) ^ col[(r + 2) % 4] ^ col[(r + 3) % 4];
        }
    }
}

/// One cipher round (FIPS-197 §5.1): SubBytes, ShiftRows, MixColumns (not in
/// the last round), AddRoundKey. For models that compare per round.
pub fn round(state: &mut [u8; 16], round_key: &[u8; 16], last: bool) {
    sub_bytes(state);
    shift_rows(state);
    if !last {
        mix_columns(state);
    }
    add_round_key(state, round_key);
}

/// Encrypt one 16-byte block.
pub fn encrypt_block(key: &[u8; 16], plaintext: &[u8; 16]) -> [u8; 16] {
    let keys = expand_key(key);
    let mut s = *plaintext;
    add_round_key(&mut s, &keys[0]);
    for (r, k) in keys.iter().enumerate().skip(1) {
        round(&mut s, k, r == 10);
    }
    s
}

/// The inverse S-box (FIPS-197 §5.3.2): the inverse of [`sbox`]'s affine
/// map, then the multiplicative inverse in GF(2^8).
pub const fn inv_sbox(a: u8) -> u8 {
    ginv(a.rotate_left(1) ^ a.rotate_left(3) ^ a.rotate_left(6) ^ 0x05)
}

fn inv_sub_bytes(s: &mut [u8; 16]) {
    for x in s.iter_mut() {
        *x = inv_sbox(*x);
    }
}

fn inv_shift_rows(s: &mut [u8; 16]) {
    let old = *s;
    for r in 0..4 {
        for c in 0..4 {
            s[r + 4 * ((c + r) % 4)] = old[r + 4 * c];
        }
    }
}

fn inv_mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let col = [s[4 * c], s[4 * c + 1], s[4 * c + 2], s[4 * c + 3]];
        for r in 0..4 {
            s[4 * c + r] = gmul(col[r], 14)
                ^ gmul(col[(r + 1) % 4], 11)
                ^ gmul(col[(r + 2) % 4], 13)
                ^ gmul(col[(r + 3) % 4], 9);
        }
    }
}

/// Decrypt one 16-byte block (the inverse cipher, FIPS-197 §5.3).
pub fn decrypt_block(key: &[u8; 16], ciphertext: &[u8; 16]) -> [u8; 16] {
    let keys = expand_key(key);
    let mut s = *ciphertext;
    add_round_key(&mut s, &keys[10]);
    for r in (1..10).rev() {
        inv_shift_rows(&mut s);
        inv_sub_bytes(&mut s);
        add_round_key(&mut s, &keys[r]);
        inv_mix_columns(&mut s);
    }
    inv_shift_rows(&mut s);
    inv_sub_bytes(&mut s);
    add_round_key(&mut s, &keys[0]);
    s
}
