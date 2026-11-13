//! The model card in the bank stores' keys (issue #494).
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

/// The card a key holds at `cond` with the library at `models`: at
/// [`Cond::TYPICAL`] none for a card of `kept` (key version 1), else the
/// card; off `TT 25 °C` the corner's card, always.
pub fn at_with(
    models: &Path,
    cond: Cond,
    kept_cards: &[(&str, u64)],
) -> Result<Option<String>, String> {
    let card = std::fs::read_to_string(models).map_err(|e| format!("{}: {e}", models.display()))?;
    Ok((cond != Cond::TYPICAL || !kept(&card, kept_cards)).then_some(card))
}

/// [`at_with`] the [`KEPT`] cards.
pub fn at(models: &Path, cond: Cond) -> Result<Option<String>, String> {
    at_with(models, cond, &KEPT)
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
        let dir = std::env::temp_dir().join(format!("recant-card-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tt, refit) = (dir.join("tt.lib"), dir.join("refit.lib"));
        std::fs::write(&tt, sample_card(1.80)).unwrap();
        std::fs::write(&refit, sample_card(1.81)).unwrap();
        let list = [("tt", fingerprint(&sample_card(1.80)))];
        assert_eq!(at_with(&tt, Cond::TYPICAL, &list).unwrap(), None);
        assert_eq!(
            at_with(&refit, Cond::TYPICAL, &list).unwrap().as_deref(),
            Some(sample_card(1.81).as_str())
        );
        // off TT 25 °C the card is in the key even when it is kept
        let hot = Cond {
            corner: "TT",
            temp: 125.0,
        };
        assert!(at_with(&tt, hot, &list).unwrap().is_some());
        assert!(at_with(&dir.join("none.lib"), Cond::TYPICAL, &list).is_err());
    }
}
