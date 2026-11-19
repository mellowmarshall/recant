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

use crate::asap7::Flavor;
use crate::deck::Tools;
use crate::lal2::Family;
use crate::lal2_chain_jobs::fingerprint;
use crate::s2lal_bench::Setup;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use crate::vdd_flavor::Cond;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// The two 2LAL cell benches of the pre-#586 `margin.tsv` and `split.tsv`
/// stores ([`bench_fingerprint`] of `(setup.with_fanout(Buffer), shift)`):
/// `vf::bench` `SRAM TT 25 °C` and `Bench::load` `LVT TT 25 °C`. Any other
/// bench (including `Bench::load(SRAM)` or `vf::bench(LVT)`, even on a kept
/// card) adds `" bench <fp>"` to its key.
pub const KEPT_BENCHES: [(Flavor, u64); 2] = [
    (Flavor::Sram, 0x544f_1a9f_b577_62ec),
    (Flavor::Lvt, 0x1592_7d74_e3f1_baa0),
];

/// The `(flavor, corner, card_fp, vf_bench_fp)` table of the 12 `vdd_flavor::bench`
/// `(Flavor, Corner)` benches on the pre-#586 tools (`KEPT_OSDI` binary; issues
/// #586, #606): every `vf::bench` point across all temperatures keeps key
/// version 1, while any moved card, binary, load, or shift appends a suffix.
pub const KEPT_VF: [(Flavor, &str, u64, u64); 12] = [
    (
        Flavor::Slvt,
        "TT",
        0xc7bc_1068_3f0b_6960,
        0xbe48_5d6c_af83_16e7,
    ),
    (
        Flavor::Slvt,
        "FF",
        0x9098_9d70_cdbc_3ee2,
        0xd3b8_4250_735b_972e,
    ),
    (
        Flavor::Slvt,
        "SS",
        0x78e6_e503_fbf8_551c,
        0xdecf_1fcf_f98e_eb7a,
    ),
    (
        Flavor::Lvt,
        "TT",
        0xc270_b534_fd20_2919,
        0x353a_eb2f_c0a2_ce77,
    ),
    (
        Flavor::Lvt,
        "FF",
        0x2a42_0271_48dd_7bd0,
        0xc2b8_b3fe_4697_539b,
    ),
    (
        Flavor::Lvt,
        "SS",
        0xad0f_48eb_bc6c_49ba,
        0xee97_32f0_fedf_e249,
    ),
    (
        Flavor::Rvt,
        "TT",
        0x336d_ddbd_be43_b218,
        0x56a6_7dac_605c_9a38,
    ),
    (
        Flavor::Rvt,
        "FF",
        0x7d8a_9f9b_7cd4_29a7,
        0xac73_7c3f_c72a_b6ee,
    ),
    (
        Flavor::Rvt,
        "SS",
        0xf8c9_2249_9bf6_c216,
        0xb29a_467b_bdd9_373b,
    ),
    (
        Flavor::Sram,
        "TT",
        0x8c03_1d85_37cc_83ca,
        0x544f_1a9f_b577_62ec,
    ),
    (
        Flavor::Sram,
        "FF",
        0x4521_98bf_d2d7_a6f5,
        0x544f_1a9f_b577_62ec,
    ),
    (
        Flavor::Sram,
        "SS",
        0x9be9_80cb_632b_b979,
        0x544f_1a9f_b577_62ec,
    ),
];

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

/// The kept `TT 25 °C` card slice for `flavor` (`KEPT[0]` for `SRAM`, `KEPT[1]`
/// for `LVT`, empty for `SLVT`/`RVT`; issue #606).
pub fn kept_for(flavor: Flavor) -> &'static [(&'static str, u64)] {
    match flavor {
        Flavor::Sram => &KEPT[0..1],
        Flavor::Lvt => &KEPT[1..2],
        Flavor::Slvt | Flavor::Rvt => &[],
    }
}

/// The card text a bank/trap/co-sim key holds for `card`: none for `KEPT[0]`
/// (`SRAM TT 25 °C`, key version 1), else the card itself (key version 2,
/// including the `LVT` cell-bench card `KEPT[1]`; issue #606).
pub fn keyed(card: &str) -> Option<String> {
    (!kept(card, &KEPT[..1])).then(|| card.to_string())
}

/// The card a key holds at `cond` for the model text `text`: at
/// [`Cond::TYPICAL`] none for a card of `kept_cards` (key version 1), else
/// the text; off `TT 25 °C` the corner's text, always.
pub fn at_with(text: String, cond: Cond, kept_cards: &[(&str, u64)]) -> Option<String> {
    (cond != Cond::TYPICAL || !kept(&text, kept_cards)).then_some(text)
}

/// [`at_with`] the model text of `tools` ([`model_text`]) and `KEPT[..1]`
/// (`SRAM TT 25 °C`, the kept card of the bank/trap/co-sim stores; #606).
pub fn at(tools: &Tools, cond: Cond) -> Result<Option<String>, String> {
    Ok(at_with(model_text(tools)?, cond, &KEPT[..1]))
}

/// A short key suffix for `card` on an `SRAM`-card store (`KEPT[0]`): empty on
/// `KEPT[0]`, else `" card {:016x}"`.
pub fn suffix(card: &str) -> String {
    suffix_for(Flavor::Sram, card)
}

/// Flavor-matched card suffix: empty when `card` matches [`kept_for`]`(flavor)`
/// (preserving version 1 on `SRAM`+`KEPT[0]` and `LVT`+`KEPT[1]` while
/// separating swapped `SRAM`/`LVT` kept cards; issue #606).
pub fn suffix_for(flavor: Flavor, card: &str) -> String {
    if kept(card, kept_for(flavor)) {
        String::new()
    } else {
        format!(" card {:016x}", fingerprint(card))
    }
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

/// Fingerprint of a cell bench's buffer-fanout [`Setup`] and `dvtshift` pair
/// (matching [`crate::steady_key::bench_key_of`]).
pub fn bench_fingerprint(s: &Setup, shift: (f64, f64)) -> u64 {
    let buf = s.with_fanout(Fanout::Buffer);
    fingerprint(&format!("{buf:?} {shift:?}"))
}

/// Store-key suffix for `(flavor, s, shift)`: empty on [`KEPT_BENCHES`]
/// (key version 1), else `" bench {:016x}"`.
pub fn bench_suffix_of(flavor: Flavor, s: &Setup, shift: (f64, f64)) -> String {
    let fp = bench_fingerprint(s, shift);
    if KEPT_BENCHES.contains(&(flavor, fp)) {
        String::new()
    } else {
        format!(" bench {fp:016x}")
    }
}

/// [`bench_suffix_of`] of `b`.
pub fn bench_suffix(b: &Bench) -> String {
    bench_suffix_of(b.tg.flavor, &b.setup, b.tg.shift)
}

/// Canonical 25 °C buffer-fanout [`Setup`] + `shift` fingerprint for `vf`
/// benches (temperature is already in the `vf` key text and verified by
/// [`crate::vdd_flavor_runs::check_job`]).
pub fn vf_bench_fingerprint(s: &Setup, shift: (f64, f64)) -> u64 {
    let mut buf = s.with_fanout(Fanout::Buffer);
    buf.temp = 25.0;
    fingerprint(&format!("{buf:?} {shift:?}"))
}

/// Store-key suffix for a `vf` job on `(flavor, corner)` with `s`, `shift`, and
/// `card`: empty when `(flavor, corner, fingerprint(card), vf_bench_fingerprint)`
/// matches [`KEPT_VF`] (key version 1), else `" bench <fp>"` and/or `" card <fp>"`.
pub fn vf_suffix_of(
    flavor: Flavor,
    corner: &str,
    s: &Setup,
    shift: (f64, f64),
    card: &str,
) -> String {
    let (cfp, bfp) = (fingerprint(card), vf_bench_fingerprint(s, shift));
    let row = KEPT_VF
        .iter()
        .find(|&&(f, c, _, _)| f == flavor && c == corner);
    let bsfx = match row {
        Some(&(_, _, _, kb)) if kb == bfp => String::new(),
        _ => format!(" bench {bfp:016x}"),
    };
    let csfx = match row {
        Some(&(_, _, kc, _)) if kc == cfp => String::new(),
        _ => format!(" card {cfp:016x}"),
    };
    bsfx + &csfx
}

/// [`vf_suffix_of`] for `b` at `(flavor, corner)` and `card`.
pub fn vf_suffix(b: &Bench, flavor: Flavor, corner: &str, card: &str) -> String {
    vf_suffix_of(flavor, corner, &b.setup, b.tg.shift, card)
}

/// Check that `b` is a 2LAL bench whose flavor and transistor models match
/// `flavor` (preventing an unchecked caller flavor from poisoning store keys).
pub fn check_lal2_bench(b: &Bench, flavor: Flavor) -> Result<(), String> {
    if b.setup.family != Family::Lal2 {
        return Err("the margin bench is a 2LAL bench".into());
    }
    let (nm, pm) = flavor.models();
    if b.tg.flavor != flavor || b.setup.pair.nmos.model != nm || b.setup.pair.pmos.model != pm {
        return Err(format!(
            "bench flavor {:?} ({}/{}) does not match key flavor {:?}",
            b.tg.flavor, b.setup.pair.nmos.model, b.setup.pair.pmos.model, flavor
        ));
    }
    Ok(())
}

static BENCH_SEQ: AtomicUsize = AtomicUsize::new(0);

/// A stand-in 2LAL [`Bench`] for key and call-site tests (no SPICE tools):
/// copies `tools.models` to a private file so dropping [`Bench`] does not
/// delete a shared card, and sets `ngspice` to `/nonexistent-ngspice`.
pub fn sample_bench(
    dir: &Path,
    tag: &str,
    flavor: Flavor,
    (corner, temp): (&str, f64),
    shift: (f64, f64),
    tools: &Tools,
) -> Bench {
    std::fs::create_dir_all(dir).expect("a scratch dir");
    let seq = BENCH_SEQ.fetch_add(1, Ordering::Relaxed);
    let copy = dir.join(format!("{tag}-bench-{}-{seq}.lib", std::process::id()));
    std::fs::copy(&tools.models, &copy).expect("the bench card");
    let (nm, pm) = flavor.models();
    let pair = crate::devices::Pair {
        nmos: crate::devices::Device {
            model: nm,
            l: 2.1e-8,
            nfin: 1,
        },
        pmos: crate::devices::Device {
            model: pm,
            l: 2.1e-8,
            nfin: 1,
        },
    };
    let tg = crate::tgate_sweep::Bench {
        flavor,
        corner: corner.into(),
        case: crate::asap7::Case::sample(flavor, corner),
        shift,
        tools: crate::asap7::CalibratedTools {
            tools: Tools {
                ngspice: "/nonexistent-ngspice".into(),
                models: copy,
                ..tools.clone()
            },
        },
        cell: pair.with_nfin(3),
        tg: crate::devices::Tg::bare(&pair),
    };
    Bench {
        tg,
        setup: Setup {
            pair,
            temp,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: Family::Lal2,
        },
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

    #[test]
    fn check_lal2_bench_and_bench_suffix_separate_devices_and_reject_mismatches() {
        let dir = std::env::temp_dir().join(format!("recant-bck-bench-{}", std::process::id()));
        let tl = sample_tools(&dir, "t", &sample_card(1.80), b"osdi");
        let sram_vf = sample_bench(
            &dir,
            "sv",
            Flavor::Sram,
            ("TT", 25.0),
            (0.0003, -0.0081),
            &tl,
        );
        let sram_load = sample_bench(
            &dir,
            "sl",
            Flavor::Sram,
            ("TT", 25.0),
            (-0.0161, -0.0062),
            &tl,
        );
        assert!(check_lal2_bench(&sram_vf, Flavor::Sram).is_ok());
        assert!(check_lal2_bench(&sram_vf, Flavor::Lvt).is_err());
        assert_ne!(bench_suffix(&sram_vf), bench_suffix(&sram_load));
        assert!(bench_suffix(&sram_vf).starts_with(" bench "));
        let mk_setup = |f: Flavor, gate_cap: f64, fo: Fanout| {
            let (nm, pm) = f.models();
            Setup {
                pair: crate::devices::Pair {
                    nmos: crate::devices::Device {
                        model: nm,
                        l: 2e-8,
                        nfin: 1,
                    },
                    pmos: crate::devices::Device {
                        model: pm,
                        l: 2e-8,
                        nfin: 1,
                    },
                },
                temp: 25.0,
                gate_cap,
                fanout: fo,
                family: Family::Lal2,
            }
        };
        let s_sram = mk_setup(Flavor::Sram, 9.665516666666668e-17, Fanout::Own);
        let sh_sram = (0.0002797209910631645, -0.008128221593569771);
        let s_lvt = mk_setup(Flavor::Lvt, 1.0719633333333335e-16, Fanout::Own);
        let sh_lvt = (-0.0161, -0.0062);
        let mut kb_sram = sample_bench(&dir, "kbs", Flavor::Sram, ("TT", 25.0), sh_sram, &tl);
        kb_sram.setup = s_sram.clone();
        let mut kb_lvt = sample_bench(&dir, "kbl", Flavor::Lvt, ("TT", 25.0), sh_lvt, &tl);
        kb_lvt.setup = s_lvt.clone();
        assert_eq!(bench_suffix(&kb_sram), "");
        assert_eq!(bench_suffix(&kb_lvt), "");
        assert_ne!(bench_suffix_of(Flavor::Lvt, &s_sram, sh_sram), "");
        assert_ne!(bench_suffix_of(Flavor::Sram, &s_lvt, sh_lvt), "");
        let c_sfx = format!(" card {:016x}", fingerprint("standin"));
        assert_eq!(vf_suffix(&kb_sram, Flavor::Sram, "TT", "standin"), c_sfx);
        assert!(vf_suffix(&kb_sram, Flavor::Lvt, "TT", "standin").starts_with(" bench "));
        assert!(vf_suffix(&kb_sram, Flavor::Sram, "FS", "standin").starts_with(" bench "));
        let mut bad_tg = sample_bench(&dir, "bt", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl);
        bad_tg.tg.flavor = Flavor::Lvt;
        assert!(check_lal2_bench(&bad_tg, Flavor::Sram).is_err());
        let mut bad = sample_bench(&dir, "bn", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl);
        bad.setup.pair.nmos.model = "nmos_lvt".into();
        assert!(check_lal2_bench(&bad, Flavor::Sram).is_err());
        let mut bad_p = sample_bench(&dir, "bp", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl);
        bad_p.setup.pair.pmos.model = "pmos_lvt".into();
        assert!(check_lal2_bench(&bad_p, Flavor::Sram).is_err());
        let s2 = sample_bench(&dir, "s2", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &tl)
            .of_family(Family::S2lal);
        assert!(check_lal2_bench(&s2, Flavor::Sram).is_err());
    }
}
