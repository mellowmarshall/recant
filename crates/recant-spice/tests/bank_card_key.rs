//! The tools' `TT 25 °C` cards are the kept cards of the bank stores'
//! keys, and a refit card changes every key kind (issue #494); the tools'
//! BSIM-CMG binary is the kept binary, and a rebuilt one changes every key
//! kind (issue #502).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{self as ck, KEPT, KEPT_OSDI, fingerprint_bytes, model_text};
use recant_spice::bank_cosim_jobs::cond_deck;
use recant_spice::bank_margin::{self as bm, RAMPS};
use recant_spice::bank_trap_cap::{CONTACT_OHM_FIN, switch_key, switch_spec};
use recant_spice::bank_trap_cap_run::{corner_card, segment_key};
use recant_spice::bank_trap_run::card_key;
use recant_spice::clocks::Timing;
use recant_spice::deck::Tools;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self as vf, Cond};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_tools_cards_and_binary_are_kept_and_a_change_of_either_moves_the_segment_block_ideal_trap_switch_and_bench_keys()
 {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let sram = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let lvt = Bench::load(&tools, FLAVOR).unwrap();
    let dir = std::env::temp_dir().join(format!("recant-card-key-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (i, tl) in [sram.tools(), lvt.tools()].into_iter().enumerate() {
        let models = &tl.models;
        let jobs = [(RAMPS[1], None)];
        // the kept card's bench key holds no card suffix (key version 1):
        // the pick's SRAM bench (#502) keys on the block's card
        assert!(!bm::bench_keys(tl, (Flavor::Sram, 0.60), &jobs).unwrap()[0].contains(" card "));
        let card = std::fs::read_to_string(models).unwrap();
        let f = fingerprint(&card);
        eprintln!("  card {i} ({} bytes): {f:#018x}", card.len());
        assert_eq!(f, KEPT[i].1, "{}", KEPT[i].0);
        assert_eq!(corner_card(tl, Cond::TYPICAL).unwrap(), None);
        assert_eq!(cond_deck(tl, Cond::TYPICAL, "deck").unwrap(), "deck");
        assert_eq!(model_text(tl).unwrap(), card);
        assert_eq!(ck::suffix(&card), "");
        // a refit card: the first toxg number of the real card with its
        // last digit moved by 1 (1.80e-009 → 1.81e-009 on the SRAM card)
        let refit = dir.join(format!("refit{i}.lib"));
        let at = card.find("toxg=").expect("a toxg parameter") + "toxg=".len();
        let old = &card[at..at + 4];
        assert!(old.parse::<f64>().is_ok(), "{old}");
        let d = old.as_bytes()[3] - b'0';
        let new = format!("{}{}", &old[..3], (d + 1) % 10);
        let text = format!("{}{new}{}", &card[..at], &card[at + 4..]);
        eprintln!("  refit {i}: toxg={old}… → toxg={new}…");
        std::fs::write(&refit, &text).unwrap();
        let refit = Tools {
            models: refit,
            ..tl.clone()
        };
        let k = |m: &Tools| {
            let c = corner_card(m, Cond::TYPICAL).unwrap();
            segment_key("deck\n", c.as_deref(), 286.0, 25.0)
        };
        // a rebuilt binary: the tools' binary with its last byte changed
        let bin = std::fs::read(&tl.osdi).unwrap();
        if i == 0 {
            let f = fingerprint_bytes(&bin);
            eprintln!("  osdi ({} bytes): {f:#018x}", bin.len());
            assert_eq!(f, KEPT_OSDI[0].1, "{}", KEPT_OSDI[0].0);
        }
        let mut other = bin.clone();
        *other.last_mut().unwrap() ^= 1;
        let rebuilt = dir.join(format!("rebuilt{i}.osdi"));
        std::fs::write(&rebuilt, &other).unwrap();
        let rebuilt = Tools {
            osdi: rebuilt,
            ..tl.clone()
        };
        let moved = model_text(&rebuilt).unwrap();
        for m in [&refit, &rebuilt] {
            assert_ne!(k(tl), k(m));
            assert_ne!(
                cond_deck(tl, Cond::TYPICAL, "deck").unwrap(),
                cond_deck(m, Cond::TYPICAL, "deck").unwrap()
            );
            assert_ne!(
                card_key("deck\n", tl, 0.0, 25.0).unwrap(),
                card_key("deck\n", m, 0.0, 25.0).unwrap()
            );
            let sk = |x: &Tools| {
                switch_key(x, &sram.setup.pair.nmos, CONTACT_OHM_FIN, 0.70, 25.0).unwrap()
            };
            assert_ne!(sk(tl), sk(m));
            assert_ne!(
                bm::bench_keys(tl, (FLAVOR, VDD), &jobs).unwrap(),
                bm::bench_keys(m, (FLAVOR, VDD), &jobs).unwrap()
            );
        }
        assert_ne!(ck::suffix(&moved), "");
        assert_ne!(ck::suffix(&text), "");
        let t = Timing::new(VDD, RAMPS[1]);
        assert_eq!(bm::card_key(&t, &card), bm::card_key(&t, &card.clone()));
        assert_ne!(bm::card_key(&t, &card), bm::card_key(&t, &text));
        let n = &sram.setup.pair.nmos;
        assert_ne!(
            switch_spec(n, CONTACT_OHM_FIN, 0.70, 25.0, &card),
            switch_spec(n, CONTACT_OHM_FIN, 0.70, 25.0, &text)
        );
    }
}
