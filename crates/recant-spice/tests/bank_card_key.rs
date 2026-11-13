//! The tools' `TT 25 °C` cards are the kept cards of the bank stores'
//! keys, and a refit card changes every key kind (issue #494).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{self as ck, KEPT};
use recant_spice::bank_cosim_jobs::cond_deck;
use recant_spice::bank_margin::{self as bm, RAMPS};
use recant_spice::bank_trap_cap::{CONTACT_OHM_FIN, switch_spec};
use recant_spice::bank_trap_cap_run::{corner_card, segment_key};
use recant_spice::bank_trap_run::card_key;
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self as vf, Cond};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_tools_cards_are_the_kept_cards_and_a_refit_card_moves_every_key() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let sram = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let lvt = Bench::load(&tools, FLAVOR).unwrap();
    let dir = std::env::temp_dir().join(format!("recant-card-key-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (i, models) in [&sram.tools().models, &lvt.tools().models]
        .into_iter()
        .enumerate()
    {
        let card = std::fs::read_to_string(models).unwrap();
        let f = fingerprint(&card);
        eprintln!("  card {i} ({} bytes): {f:#018x}", card.len());
        assert_eq!(f, KEPT[i].1, "{}", KEPT[i].0);
        assert_eq!(corner_card(models, Cond::TYPICAL).unwrap(), None);
        assert_eq!(cond_deck(models, Cond::TYPICAL, "deck").unwrap(), "deck");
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
        let k = |m: &std::path::Path| {
            let c = corner_card(m, Cond::TYPICAL).unwrap();
            segment_key("deck\n", c.as_deref(), 286.0, 25.0)
        };
        assert_ne!(k(models), k(&refit));
        assert_ne!(
            cond_deck(models, Cond::TYPICAL, "deck").unwrap(),
            cond_deck(&refit, Cond::TYPICAL, "deck").unwrap()
        );
        assert_ne!(
            card_key("deck\n", models, 0.0, 25.0).unwrap(),
            card_key("deck\n", &refit, 0.0, 25.0).unwrap()
        );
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
