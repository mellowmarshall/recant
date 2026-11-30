//! The whole-entry profile of `poly1305::mac` on Baseline A's exact
//! `poly1305` input (#962 S5): RFC 8439 §2.5.2's key and 34-byte message,
//! one call, the message slice lifted at capacity 34 (three iterations of
//! the block loop, the last a 2-byte block). The call's 4 result words
//! must be the same on R-MIR and PISA-T and be RFC 8439's tag (a test pins
//! it to native `mac`).

use crate::profile::Level;
use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;

/// `poly1305::mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16]` lifted whole,
/// its message slice at [`Poly1305Mac::capacity`], and called once on
/// Baseline A's message.
pub(crate) struct Poly1305Mac {
    /// The one-time key Baseline A's firmware authenticates with.
    pub(crate) key: [u8; 32],
    /// The message Baseline A's firmware authenticates.
    pub(crate) message: &'static [u8],
    /// The message slice's stated capacity: the message's length.
    pub(crate) capacity: u32,
    /// RFC 8439 §2.5.2's tag of `message` (the firmware's output).
    pub(crate) tag: [u8; 16],
}

impl Poly1305Mac {
    /// The slice capacities `mac` is lifted with.
    pub(crate) fn slices(&self) -> [(&'static str, u32); 1] {
        [("msg.0", self.capacity)]
    }
}

/// RFC 8439 §2.5.2's key
/// (`crates/recant-baseline/firmware/src/suite/crypto.rs`,
/// `POLY1305_KEY`; a test pins the two copies equal).
pub(crate) const BASELINE_A_POLY1305_KEY: [u8; 32] = [
    0x85, 0xd6, 0xbe, 0x78, 0x57, 0x55, 0x6d, 0x33, 0x7f, 0x44, 0x52, 0xfe, 0x42, 0xd5, 0x06, 0xa8,
    0x01, 0x03, 0x80, 0x8a, 0xfb, 0x0d, 0xb2, 0xfd, 0x4a, 0xbf, 0xf6, 0xaf, 0x41, 0x49, 0xf5, 0x1b,
];

/// The message Baseline A's `poly1305` workload authenticates (`crypto.rs`,
/// `POLY1305_MSG`; a test pins the two copies equal).
pub(crate) const BASELINE_A_POLY1305_MSG: &[u8] = b"Cryptographic Forum Research Group";

/// RFC 8439 §2.5.2's tag of [`BASELINE_A_POLY1305_MSG`] (a test pins it
/// to native `mac`).
pub(crate) const RFC_8439_TAG: [u8; 16] = [
    0xa8, 0x06, 0x1d, 0xc1, 0x30, 0x51, 0x36, 0xc6, 0xc2, 0x2b, 0x8b, 0xaf, 0x0c, 0x01, 0x27, 0xa9,
];

/// Profile `mac` on `pm`'s message: one call, whose tag on R-MIR and
/// PISA-T is `pm`'s.
pub(crate) fn profile_poly1305(pm: &Poly1305Mac, call: &mut Call<'_>) -> Result<Totals, String> {
    let (name, lifted, cap) = (call.name, call.lifted, pm.capacity);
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
    if params != [("key", 32), ("msg.0", cap)] || lifted.outputs.len() != 4 {
        return Err(format!(
            "whole entry `{name}`: parameter arrays {params:?} and {} result words, not `key`, `msg.0` at {cap} and 4",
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
    let what = format!("at cap {cap} on a {}-byte message", pm.message.len());
    if pm.message.len() > cap as usize {
        return Err(format!("whole entry `{name}` {what}: past its capacity"));
    }
    // the length, the key's eight words, then one message byte per cell
    // (the cells past the length zero, never read)
    let mut store = vec![pm.message.len() as u32];
    store.extend(
        pm.key
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes"))),
    );
    store.extend(pm.message.iter().map(|&b| u32::from(b)));
    store.resize(1 + 8 + cap as usize, 0);
    let an = call.run(store, &what)?;
    let tag = |l: &Level| -> Option<Vec<u8>> {
        let ws = outcome_words(&l.outcome)?;
        let got: Option<Vec<u32>> = at.iter().map(|&i| ws.get(i).copied()).collect();
        Some(got?.iter().flat_map(|w| w.to_le_bytes()).collect())
    };
    let (rmir, pisa) = (tag(&an.profile.rmir), tag(&an.profile.pisa));
    match (&rmir, &pisa) {
        (Some(r), Some(p)) if r == p && r[..] == pm.tag => {}
        _ => {
            return Err(format!(
                "whole entry `{name}` {what}: R-MIR {rmir:x?} and PISA-T {pisa:x?} are not RFC 8439's tag"
            ));
        }
    }
    let mut totals = Totals::new(
        EntryShape::Slice { capacity: cap },
        vec![pm.message.len()],
        None,
    );
    totals.add(an);
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_spec::{BEACHHEAD, EntryProfileSpec};

    #[test]
    fn poly1305_entry_input_matches_firmware_and_rfc_8439() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/crypto.rs");
        let key_hex: String = BASELINE_A_POLY1305_KEY
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let msg = format!(
            "pub const POLY1305_MSG: &[u8] = b\"{}\";",
            std::str::from_utf8(BASELINE_A_POLY1305_MSG).expect("ascii")
        );
        for line in [
            "pub const POLY1305_KEY: [u8; 32] =".to_string(),
            format!("    hex(\"{key_hex}\");"),
            msg,
            "&poly::mac(black_box(&POLY1305_KEY), black_box(POLY1305_MSG)),".to_string(),
        ] {
            assert!(
                firmware.contains(&line),
                "Baseline A poly1305 drifted: {line}"
            );
        }
        let tag =
            recant_workloads::poly1305::mac(&BASELINE_A_POLY1305_KEY, BASELINE_A_POLY1305_MSG);
        assert_eq!(tag, RFC_8439_TAG);
        let w = BEACHHEAD
            .iter()
            .find(|w| w.name == "poly1305")
            .expect("poly1305");
        let p = &w.entry_profile.as_ref().expect("entry profile").profile;
        let EntryProfileSpec::Poly1305Mac(pm) = p else {
            panic!("poly1305 is a mac entry");
        };
        assert_eq!(
            (pm.key, pm.message, pm.tag),
            (
                BASELINE_A_POLY1305_KEY,
                BASELINE_A_POLY1305_MSG,
                RFC_8439_TAG
            )
        );
        assert_eq!(pm.capacity, 34);
        assert_eq!(pm.capacity as usize, pm.message.len());
        assert_eq!(pm.slices(), [("msg.0", 34)]);
        // three iterations of the block loop, the last a 2-byte block
        assert_eq!(
            pm.message.chunks(16).map(<[u8]>::len).collect::<Vec<_>>(),
            [16, 16, 2]
        );
    }
}
