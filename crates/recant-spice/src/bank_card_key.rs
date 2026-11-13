//! The model card and the BSIM-CMG binary in the bank stores' keys
//! (issues #494, #502).
//!
//! Off `TT 25 °C` every bank key holds the corner's card (#491). At
//! `TT 25 °C` the keys held no card before #494, so a refit `TT` card
//! replayed stale runs. Now every `TT 25 °C` key looks at the card's
//! contents (the calibrated library that the runs read, `Tools::models`):
//!
//! - **key version 1** (the key as it was): the card's fingerprint is one
//!   of [`KEPT`], the cards that the stored runs ran on. Those runs keep
//!   their keys and replay.
//! - **key version 2**: any other card. The key holds the card (as a corner
//!   key does), so a refit card never replays a run of the old card.
//!
//! **The binary** (#502): ngspice loads the compiled model `bsimcmg.osdi`
//! (`Tools::osdi`), and no key held it, so a rebuilt binary replayed
//! stale runs. The keys now read the card through [`model_text`]: the card
//! alone when the binary's fingerprint (FNV-1a over its bytes) is one of
//! [`KEPT_OSDI`], else the card and a line with the binary's fingerprint
//! and length. With the kept binary every key is as before. With any other
//! binary the text is not a kept card, so every `TT 25 °C` key goes to
//! version 2 and holds the binary's line, and every corner key holds it
//! with the card.

use crate::deck::Tools;
use crate::lal2_chain_jobs::fingerprint;
use crate::vdd_flavor::Cond;
use std::path::Path;

/// The calibrated `TT 25 °C` cards of the runs stored before #494 (the
/// FNV-1a fingerprint of the library text, [`fingerprint`]): their runs
/// keep key version 1. A store replay test checks that the tools' cards
/// are these.
pub const KEPT: [(&str, u64); 2] = [
    (
        "SRAM TT 25 °C (bank traps, blocks, co-simulation)",
        0x8c03_1d85_37cc_83ca,
    ),
    ("LVT TT 25 °C (the cell bench)", 0xfee3_a879_64b7_f460),
];

/// The BSIM-CMG binary of the stored runs (#502): `bsimcmg.osdi`,
/// `1,172,752` bytes, the FNV-1a fingerprint of its bytes
/// ([`fingerprint_bytes`]). A store replay test checks that the tools'
/// binary is this one.
pub const KEPT_OSDI: [(&str, u64); 1] = [("bsimcmg.osdi (1,172,752 bytes)", 0x0b36_f79a_21b5_fe8d)];

/// FNV-1a over `bytes` ([`fingerprint`] of a text is this of its bytes).
pub fn fingerprint_bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The model text of `card` with a binary of fingerprint `f` and length
/// `len`: the card alone when the binary is one of `kept_osdi`, else the
/// card and a line with the binary's fingerprint and length.
pub fn with_osdi((f, len): (u64, usize), card: String, kept_osdi: &[(&str, u64)]) -> String {
    if kept_osdi.iter().any(|&(_, k)| k == f) {
        card
    } else {
        format!("{card}\n* osdi {f:016x} {len} bytes\n")
    }
}

/// The model text the keys read with `tools`: [`with_osdi`] of the card
/// at `tools.models` and the binary at `tools.osdi`, with [`KEPT_OSDI`].
pub fn model_text(tools: &Tools) -> Result<String, String> {
    let m = &tools.models;
    let card = std::fs::read_to_string(m).map_err(|e| format!("{}: {e}", m.display()))?;
    let o = &tools.osdi;
    let bin = std::fs::read(o).map_err(|e| format!("{}: {e}", o.display()))?;
    Ok(with_osdi(
        (fingerprint_bytes(&bin), bin.len()),
        card,
        &KEPT_OSDI,
    ))
}

/// Whether `card` is one of `kept` (by fingerprint): the key stays at
/// version 1.
pub fn kept(card: &str, kept: &[(&str, u64)]) -> bool {
    let f = fingerprint(card);
    kept.iter().any(|&(_, k)| k == f)
}

/// The card text a key holds for `card`: none for a [`KEPT`] card (key
/// version 1), else the card itself (key version 2).
pub fn keyed(card: &str) -> Option<String> {
    (!kept(card, &KEPT)).then(|| card.to_string())
}

/// The card a key holds at `cond` for the model text `text`: at
/// [`Cond::TYPICAL`] none for a card of `kept_cards` (key version 1), else
/// the text; off `TT 25 °C` the corner's text, always.
pub fn at_with(text: String, cond: Cond, kept_cards: &[(&str, u64)]) -> Option<String> {
    (cond != Cond::TYPICAL || !kept(&text, kept_cards)).then_some(text)
}

/// [`at_with`] the model text of `tools` ([`model_text`]) and the
/// [`KEPT`] cards.
pub fn at(tools: &Tools, cond: Cond) -> Result<Option<String>, String> {
    Ok(at_with(model_text(tools)?, cond, &KEPT))
}

/// A short key suffix for `card`: empty for a [`KEPT`] card, else the
/// card's fingerprint (for keys that are a line of text, not a deck).
pub fn suffix(card: &str) -> String {
    keyed(card).map_or_else(String::new, |c| format!(" card {:016x}", fingerprint(&c)))
}

/// A stand-in card for the key tests: two cards that differ only in their
/// `toxg` number, as a refit would.
pub fn sample_card(toxg_nm: f64) -> String {
    format!("* converted card\n.model nmos_sram nmos level=72 toxg={toxg_nm:.2}e-9\n")
}

/// Stand-in tools for the key tests: the card `card` and the binary
/// `osdi` written as `<tag>.lib` and `<tag>.osdi` in `dir`.
pub fn sample_tools(dir: &Path, tag: &str, card: &str, osdi: &[u8]) -> Tools {
    std::fs::create_dir_all(dir).expect("a scratch dir");
    let (models, bin) = (
        dir.join(format!("{tag}.lib")),
        dir.join(format!("{tag}.osdi")),
    );
    std::fs::write(&models, card).expect("the card");
    std::fs::write(&bin, osdi).expect("the binary");
    Tools {
        ngspice: "ngspice".into(),
        lib_dir: "".into(),
        osdi: bin,
        models,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_card_keeps_version_1_and_a_refit_card_does_not() {
        let list = [("a", fingerprint("card a"))];
        assert!(kept("card a", &list));
        assert!(!kept("card b", &list));
        assert!(!kept("card a ", &list));
    }

    #[test]
    fn a_card_off_the_kept_list_is_keyed() {
        // no real card text has the fingerprint of these short strings
        assert_eq!(keyed("refit card"), Some("refit card".into()));
        // two cards of one length: the fingerprint tells them apart
        assert_ne!(suffix("refit card A"), suffix("refit card B"));
        assert_eq!(
            suffix("refit card A"),
            format!(" card {:016x}", fingerprint("refit card A"))
        );
        assert!(suffix("refit card").starts_with(" card "));
    }

    #[test]
    fn the_typical_key_holds_the_card_only_when_it_is_not_kept() {
        let list = [("tt", fingerprint(&sample_card(1.80)))];
        assert_eq!(at_with(sample_card(1.80), Cond::TYPICAL, &list), None);
        assert_eq!(
            at_with(sample_card(1.81), Cond::TYPICAL, &list).as_deref(),
            Some(sample_card(1.81).as_str())
        );
        // off TT 25 °C the card is in the key even when it is kept
        let hot = Cond {
            corner: "TT",
            temp: 125.0,
        };
        assert!(at_with(sample_card(1.80), hot, &list).is_some());
    }

    #[test]
    fn a_kept_binary_keeps_the_card_alone_and_another_binary_adds_its_line() {
        assert_eq!(fingerprint_bytes(b"card a"), fingerprint("card a"));
        let card = sample_card(1.80);
        let bin = |b: &[u8]| (fingerprint_bytes(b), b.len());
        let list = [("bin", fingerprint_bytes(b"osdi v1"))];
        assert_eq!(with_osdi(bin(b"osdi v1"), card.clone(), &list), card);
        let other = with_osdi(bin(b"osdi v2"), card.clone(), &list);
        assert_eq!(
            other,
            format!(
                "{card}\n* osdi {:016x} 7 bytes\n",
                fingerprint_bytes(b"osdi v2")
            )
        );
        // two binaries of one length: two lines
        assert_ne!(other, with_osdi(bin(b"osdi v3"), card.clone(), &list));
        // a kept card with another binary is no longer a kept card
        let cards = [("tt", fingerprint(&card))];
        assert_eq!(at_with(other.clone(), Cond::TYPICAL, &cards), Some(other));
    }

    #[test]
    fn the_model_text_reads_the_card_and_the_binary_and_fails_without_them() {
        let dir = std::env::temp_dir().join(format!("recant-osdi-key-{}", std::process::id()));
        let kept_bin = sample_tools(&dir, "a", &sample_card(1.80), b"no real binary");
        let text = model_text(&kept_bin).unwrap();
        // this stand-in binary is not the kept one: its line is in the text
        assert!(text.starts_with(&sample_card(1.80)) && text.contains("* osdi "));
        // a rebuilt binary at the same path is read again (no memo)
        std::fs::write(&kept_bin.osdi, b"another binary, longer").unwrap();
        assert_ne!(model_text(&kept_bin).unwrap(), text);
        let mut gone = kept_bin.clone();
        gone.osdi = dir.join("none.osdi");
        assert!(model_text(&gone).is_err());
        gone = kept_bin.clone();
        gone.models = dir.join("none.lib");
        assert!(model_text(&gone).is_err());
        assert!(at(&gone, Cond::TYPICAL).is_err());
    }
}
