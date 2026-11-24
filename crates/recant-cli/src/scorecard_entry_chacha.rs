//! The whole-entry profile of `chacha20::block` on Baseline A's exact
//! `chacha20` input (#766): RFC 8439 §2.4.2's key and nonce, one call per
//! 64-byte keystream block of the 114-byte "sunscreen" message (counters 1
//! and 2). Each call's 16 result words must be the same on R-MIR and
//! PISA-T and be RFC 8439's keystream block (a test pins it to native
//! `block`); the keystream XOR the message must be the RFC's ciphertext.

use crate::profile::Level;
use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;

/// `chacha20::block(key: &[u8; 32], counter: u32, nonce: &[u8; 12])`
/// lifted whole and called once per keystream block of Baseline A's
/// message.
pub(crate) struct Chacha20Blocks {
    /// The key Baseline A's firmware encrypts with.
    pub(crate) key: [u8; 32],
    /// The nonce.
    pub(crate) nonce: [u8; 12],
    /// The block counter of the message's first 64 bytes.
    pub(crate) counter: u32,
    /// The message Baseline A's firmware encrypts.
    pub(crate) message: &'static [u8],
    /// RFC 8439 §2.4.2's ciphertext of `message` (the firmware's output).
    pub(crate) ciphertext: &'static [u8],
    /// The keystream of each call, in order (64 bytes each).
    pub(crate) keystream: &'static [u8],
}

/// RFC 8439 §2.4.2's key: the bytes 0 to 31.
pub(crate) const BASELINE_A_CHACHA20_KEY: [u8; 32] = {
    let mut k = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        k[i] = i as u8;
        i += 1;
    }
    k
};

/// RFC 8439 §2.4.2's nonce.
pub(crate) const BASELINE_A_CHACHA20_NONCE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0];

/// The message Baseline A's `chacha20` workload encrypts
/// (`crates/recant-baseline/firmware/src/suite/crypto.rs`, `SUNSCREEN`; a
/// test pins the two copies equal).
pub(crate) const BASELINE_A_SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

/// RFC 8439 §2.4.2's ciphertext of [`BASELINE_A_SUNSCREEN`].
pub(crate) const RFC_8439_CIPHERTEXT: [u8; 114] = [
    0x6e, 0x2e, 0x35, 0x9a, 0x25, 0x68, 0xf9, 0x80, 0x41, 0xba, 0x07, 0x28, 0xdd, 0x0d, 0x69, 0x81,
    0xe9, 0x7e, 0x7a, 0xec, 0x1d, 0x43, 0x60, 0xc2, 0x0a, 0x27, 0xaf, 0xcc, 0xfd, 0x9f, 0xae, 0x0b,
    0xf9, 0x1b, 0x65, 0xc5, 0x52, 0x47, 0x33, 0xab, 0x8f, 0x59, 0x3d, 0xab, 0xcd, 0x62, 0xb3, 0x57,
    0x16, 0x39, 0xd6, 0x24, 0xe6, 0x51, 0x52, 0xab, 0x8f, 0x53, 0x0c, 0x35, 0x9f, 0x08, 0x61, 0xd8,
    0x07, 0xca, 0x0d, 0xbf, 0x50, 0x0d, 0x6a, 0x61, 0x56, 0xa3, 0x8e, 0x08, 0x8a, 0x22, 0xb6, 0x5e,
    0x52, 0xbc, 0x51, 0x4d, 0x16, 0xcc, 0xf8, 0x06, 0x81, 0x8c, 0xe9, 0x1a, 0xb7, 0x79, 0x37, 0x36,
    0x5a, 0xf9, 0x0b, 0xbf, 0x74, 0xa3, 0x5b, 0xe6, 0xb4, 0x0b, 0x8e, 0xed, 0xf2, 0x78, 0x5e, 0x42,
    0x87, 0x4d,
];

/// RFC 8439 §2.4.2's keystream, blocks 1 and 2 (a test pins it to native
/// `block`).
pub(crate) const RFC_8439_KEYSTREAM: [u8; 128] = [
    0x22, 0x4f, 0x51, 0xf3, 0x40, 0x1b, 0xd9, 0xe1, 0x2f, 0xde, 0x27, 0x6f, 0xb8, 0x63, 0x1d, 0xed,
    0x8c, 0x13, 0x1f, 0x82, 0x3d, 0x2c, 0x06, 0xe2, 0x7e, 0x4f, 0xca, 0xec, 0x9e, 0xf3, 0xcf, 0x78,
    0x8a, 0x3b, 0x0a, 0xa3, 0x72, 0x60, 0x0a, 0x92, 0xb5, 0x79, 0x74, 0xcd, 0xed, 0x2b, 0x93, 0x34,
    0x79, 0x4c, 0xba, 0x40, 0xc6, 0x3e, 0x34, 0xcd, 0xea, 0x21, 0x2c, 0x4c, 0xf0, 0x7d, 0x41, 0xb7,
    0x69, 0xa6, 0x74, 0x9f, 0x3f, 0x63, 0x0f, 0x41, 0x22, 0xca, 0xfe, 0x28, 0xec, 0x4d, 0xc4, 0x7e,
    0x26, 0xd4, 0x34, 0x6d, 0x70, 0xb9, 0x8c, 0x73, 0xf3, 0xe9, 0xc5, 0x3a, 0xc4, 0x0c, 0x59, 0x45,
    0x39, 0x8b, 0x6e, 0xda, 0x1a, 0x83, 0x2c, 0x89, 0xc1, 0x67, 0xea, 0xcd, 0x90, 0x1d, 0x7e, 0x2b,
    0xf3, 0x63, 0x74, 0x03, 0x73, 0x20, 0x1a, 0xa1, 0x88, 0xfb, 0xbc, 0xe8, 0x39, 0x91, 0xc4, 0xed,
];

/// Little-endian words of `bytes`.
fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
}

/// Profile `block` on every keystream block of `cb`'s message: R-MIR and
/// PISA-T return the same 16 words, `cb`'s keystream block, and the keystream
/// XOR the message is the RFC's ciphertext.
pub(crate) fn profile_chacha20(cb: &Chacha20Blocks, call: &mut Call<'_>) -> Result<Totals, String> {
    let (name, lifted) = (call.name, call.lifted);
    let w = lifted
        .memory
        .as_ref()
        .ok_or_else(|| format!("whole entry `{name}`: no wrapped data memory"))?;
    let params: Vec<(&str, u32)> = w
        .memory
        .arrays
        .iter()
        .filter(|a| a.init.is_none())
        .map(|a| (a.param.as_str(), a.bytes))
        .collect();
    if params != [("key", 32), ("nonce", 12)] || lifted.outputs.len() != 16 {
        return Err(format!(
            "whole entry `{name}`: parameter arrays {params:?} and {} result words, not `key`, `nonce` and 16",
            lifted.outputs.len()
        ));
    }
    let at: Vec<usize> = lifted
        .outputs
        .iter()
        .map(|&o| {
            w.var(lifted, o)
                .ok_or(format!("whole entry `{name}`: a result word dropped"))
        })
        .collect::<Result<_, _>>()?;
    let mut totals = Totals::new(EntryShape::FixedArrays, vec![cb.message.len()], None);
    let mut stream = Vec::with_capacity(cb.message.len());
    for (k, chunk) in cb.message.chunks(64).enumerate() {
        let counter = cb.counter.wrapping_add(k as u32);
        let what = format!("at counter {counter}");
        let mut store = vec![counter];
        store.extend(words(&cb.key).chain(words(&cb.nonce)));
        let an = call.run(store, &what)?;
        let block = |l: &Level| -> Option<Vec<u8>> {
            let ws = outcome_words(&l.outcome)?;
            let got: Option<Vec<u32>> = at.iter().map(|&i| ws.get(i).copied()).collect();
            Some(got?.iter().flat_map(|w| w.to_le_bytes()).collect())
        };
        let (rmir, pisa) = (block(&an.profile.rmir), block(&an.profile.pisa));
        let want = cb.keystream.get(64 * k..64 * k + 64);
        match (&rmir, &pisa) {
            (Some(r), Some(p)) if r == p && Some(&r[..]) == want => {
                stream.extend(&r[..chunk.len()])
            }
            _ => {
                return Err(format!(
                    "whole entry `{name}` {what}: R-MIR {rmir:x?} and PISA-T {pisa:x?} are not RFC 8439's keystream block"
                ));
            }
        }
        totals.add(an);
    }
    let ct: Vec<u8> = cb.message.iter().zip(&stream).map(|(m, k)| m ^ k).collect();
    if ct != cb.ciphertext {
        return Err(format!(
            "whole entry `{name}`: the keystream XOR the message is not RFC 8439's ciphertext"
        ));
    }
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_spec::{BEACHHEAD, EntryProfileSpec};

    #[test]
    fn chacha20_entry_input_matches_firmware_and_rfc_8439() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/crypto.rs");
        let sunscreen = format!(
            "pub const SUNSCREEN: &[u8] = b\"{}\";",
            std::str::from_utf8(BASELINE_A_SUNSCREEN).expect("ascii")
        );
        assert!(
            firmware.contains(&sunscreen),
            "Baseline A SUNSCREEN drifted"
        );
        assert!(
            firmware.contains(
                "pub const CHACHA20_NONCE: [u8; 12] = hex(\"000000000000004a00000000\");"
            )
        );
        assert!(firmware.contains("&cc::encrypt(key, 1, &CHACHA20_NONCE, black_box(SUNSCREEN)),"));
        let (key, nonce) = (BASELINE_A_CHACHA20_KEY, BASELINE_A_CHACHA20_NONCE);
        let ct = recant_workloads::chacha20::encrypt(&key, 1, &nonce, BASELINE_A_SUNSCREEN);
        assert_eq!(ct, RFC_8439_CIPHERTEXT);
        let w = BEACHHEAD
            .iter()
            .find(|w| w.name == "chacha20")
            .expect("chacha20");
        let p = &w.entry_profile.as_ref().expect("entry profile").profile;
        let EntryProfileSpec::Chacha20Blocks(cb) = p else {
            panic!("chacha20 is a block entry");
        };
        assert_eq!((cb.key, cb.nonce, cb.counter), (key, nonce, 1));
        assert_eq!(
            (cb.message, cb.ciphertext),
            (BASELINE_A_SUNSCREEN, &RFC_8439_CIPHERTEXT[..])
        );
        assert_eq!(cb.message.chunks(64).count(), 2);
        assert_eq!(cb.keystream, RFC_8439_KEYSTREAM);
        for (k, want) in RFC_8439_KEYSTREAM.chunks(64).enumerate() {
            let got = recant_workloads::chacha20::block(&key, 1 + k as u32, &nonce);
            assert_eq!(got[..], want[..], "block {}", 1 + k);
        }
    }
}
