//! The whole-entry profile of `aes128::encrypt_block` on Baseline A's exact
//! `aes128` input (#1025 S3): FIPS-197 Appendix C.1's key and plaintext,
//! one call. `encrypt_block` lifts whole (`expand_key` and the ten `round`s
//! inlined, every S-box a call of one `sbox` procedure); the call's 16
//! result bytes must be the same on R-MIR and PISA-T and be Appendix C.1's
//! ciphertext (a test pins it to native `encrypt_block`).

use crate::profile::Level;
use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;

/// `aes128::encrypt_block(key: &[u8; 16], plaintext: &[u8; 16]) -> [u8;
/// 16]` lifted whole and called once on Baseline A's block.
pub(crate) struct Aes128Block {
    /// The key Baseline A's firmware encrypts with.
    pub(crate) key: [u8; 16],
    /// The block Baseline A's firmware encrypts.
    pub(crate) plaintext: [u8; 16],
    /// FIPS-197 Appendix C.1's ciphertext of `plaintext` (the firmware's
    /// output).
    pub(crate) ciphertext: [u8; 16],
}

/// FIPS-197 Appendix C.1's key, the bytes 0 to 15
/// (`crates/recant-baseline/firmware/src/suite/crypto.rs`, `AES128_KEY`;
/// a test pins the two copies equal).
pub(crate) const BASELINE_A_AES128_KEY: [u8; 16] = {
    let mut k = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        k[i] = i as u8;
        i += 1;
    }
    k
};

/// FIPS-197 Appendix C.1's plaintext, the bytes `0x11 * i` (`crypto.rs`,
/// `AES128_PLAINTEXT`; a test pins the two copies equal).
pub(crate) const BASELINE_A_AES128_PLAINTEXT: [u8; 16] = {
    let mut p = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        p[i] = 0x11 * i as u8;
        i += 1;
    }
    p
};

/// FIPS-197 Appendix C.1's ciphertext (a test pins it to native
/// `encrypt_block`).
pub(crate) const FIPS_197_C1_CIPHERTEXT: [u8; 16] = [
    0x69, 0xc4, 0xe0, 0xd8, 0x6a, 0x7b, 0x04, 0x30, 0xd8, 0xcd, 0xb7, 0x80, 0x70, 0xb4, 0xc5, 0x5a,
];

/// Profile `encrypt_block` on `ab`'s block: one call, whose 16 result
/// bytes on R-MIR and PISA-T are `ab`'s ciphertext.
pub(crate) fn profile_aes128(ab: &Aes128Block, call: &mut Call<'_>) -> Result<Totals, String> {
    let (name, lifted) = (call.name, call.lifted);
    let w = lifted
        .memory
        .as_ref()
        .ok_or_else(|| format!("whole entry `{name}`: no wrapped data memory"))?;
    let params: Vec<(&str, u32, u32)> = w
        .memory
        .arrays
        .iter()
        .filter(|a| a.init.is_none())
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    if params != [("key", 16, 32), ("plaintext", 16, 8)] || lifted.outputs.len() != 16 {
        return Err(format!(
            "whole entry `{name}`: parameter arrays {params:?} and {} result words, not `key` in words, `plaintext` in bytes and 16",
            lifted.outputs.len()
        ));
    }
    let at: Vec<usize> = lifted
        .outputs
        .iter()
        .map(|&o| {
            w.var(lifted, o)
                .ok_or(format!("whole entry `{name}`: a result byte dropped"))
        })
        .collect::<Result<_, _>>()?;
    // the key's four words, then one plaintext byte per cell
    let mut store: Vec<u32> = ab
        .key
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
        .collect();
    store.extend(ab.plaintext.iter().map(|&b| u32::from(b)));
    let what = "on FIPS-197 Appendix C.1";
    let an = call.run(store, what)?;
    let block = |l: &Level| -> Option<Vec<u8>> {
        let ws = outcome_words(&l.outcome)?;
        let got: Option<Vec<u32>> = at.iter().map(|&i| ws.get(i).copied()).collect();
        got?.iter().map(|&b| u8::try_from(b).ok()).collect()
    };
    let (rmir, pisa) = (block(&an.profile.rmir), block(&an.profile.pisa));
    match (&rmir, &pisa) {
        (Some(r), Some(p)) if r == p && r[..] == ab.ciphertext => {}
        _ => {
            return Err(format!(
                "whole entry `{name}` {what}: R-MIR {rmir:x?} and PISA-T {pisa:x?} are not FIPS-197's ciphertext"
            ));
        }
    }
    let mut totals = Totals::new(EntryShape::FixedArrays, vec![ab.plaintext.len()], None);
    totals.add(an);
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_spec::{BEACHHEAD, EntryProfileSpec};

    #[test]
    fn aes128_entry_input_matches_firmware_and_fips_197_c1() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/crypto.rs");
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let (k, p) = (
            hex(&BASELINE_A_AES128_KEY),
            hex(&BASELINE_A_AES128_PLAINTEXT),
        );
        for line in [
            format!("pub const AES128_KEY: [u8; 16] = hex(\"{k}\");"),
            format!("pub const AES128_PLAINTEXT: [u8; 16] = hex(\"{p}\");"),
            "let ct = aes::encrypt_block(black_box(&AES128_KEY), black_box(&AES128_PLAINTEXT));"
                .to_string(),
        ] {
            assert!(
                firmware.contains(&line),
                "Baseline A aes128 drifted: {line}"
            );
        }
        let ct = recant_workloads::aes128::encrypt_block(
            &BASELINE_A_AES128_KEY,
            &BASELINE_A_AES128_PLAINTEXT,
        );
        assert_eq!(ct, FIPS_197_C1_CIPHERTEXT);
        assert_eq!(hex(&ct), "69c4e0d86a7b0430d8cdb78070b4c55a", "FIPS-197 C.1");
        let w = BEACHHEAD
            .iter()
            .find(|w| w.name == "aes128")
            .expect("aes128");
        let p = &w.entry_profile.as_ref().expect("entry profile").profile;
        let EntryProfileSpec::Aes128Block(ab) = p else {
            panic!("aes128 is a block entry");
        };
        assert_eq!(
            (ab.key, ab.plaintext, ab.ciphertext),
            (
                BASELINE_A_AES128_KEY,
                BASELINE_A_AES128_PLAINTEXT,
                FIPS_197_C1_CIPHERTEXT
            )
        );
    }
}
