//! The tools' `TT 25 °C` cards are the kept cards of the bank stores'
//! keys, and a refit card changes every key kind (issue #494); the tools'
//! BSIM-CMG binary is the kept binary, and a rebuilt one changes every key
//! kind (issue #502); the two cell benches of `margin.tsv` and `split.tsv`
//! are [`KEPT_BENCHES`], and [`feol_spec`] keeps version 1 on kept tools (#586).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{
    self as ck, KEPT, KEPT_BENCHES, KEPT_OSDI, fingerprint_bytes, model_text,
};
use recant_spice::bank_cosim_jobs::cond_deck;
use recant_spice::bank_margin::{self as bm, RAMPS};
use recant_spice::bank_split as bsp;
use recant_spice::bank_trap_cap::{CONTACT_OHM_FIN, switch_key, switch_spec};
use recant_spice::bank_trap_cap_run::{corner_card, segment_key};
use recant_spice::bank_trap_feol::{feol_spec, portable_deck};
use recant_spice::bank_trap_run::card_key;
use recant_spice::clocks::Timing;
use recant_spice::deck::Tools;
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_bench as sb;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self as vf, Cond};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_tools_cards_and_binary_are_kept_and_a_change_of_either_moves_the_segment_block_ideal_trap_switch_and_bench_keys()
 {
    let tools = asap7::tools_dir();
    std::fs::create_dir_all(COSIM).unwrap();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let sram = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let lvt = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram_load = Bench::load(&tools, Flavor::Sram)
        .unwrap()
        .of_family(Family::Lal2);
    assert_eq!(
        (
            Flavor::Sram,
            ck::bench_fingerprint(&sram.setup, sram.tg.shift)
        ),
        KEPT_BENCHES[0]
    );
    assert_eq!(
        (Flavor::Lvt, ck::bench_fingerprint(&lvt.setup, lvt.tg.shift)),
        KEPT_BENCHES[1]
    );
    assert_eq!(ck::bench_suffix(&sram), "");
    assert_eq!(ck::bench_suffix(&lvt), "");
    assert_ne!(ck::bench_suffix(&sram_load), "");
    let t_sram = Timing::new(0.60, RAMPS[1]);
    assert_eq!(
        bm::bench_keys_on_at(&sram, (Flavor::Sram, 0.60), &[(RAMPS[1], None)], sb::tmax).unwrap()
            [0],
        "margin 2LAL buffer SRAM 0.6 1e-7 Trapezoid"
    );
    assert_ne!(
        bm::bench_keys_on_at(
            &sram_load,
            (Flavor::Sram, 0.60),
            &[(RAMPS[1], None)],
            sb::tmax
        )
        .unwrap()[0],
        "margin 2LAL buffer SRAM 0.6 1e-7 Trapezoid"
    );
    assert_eq!(
        bsp::split_key(&sram, Flavor::Sram, &t_sram, sb::tmax(&t_sram)).unwrap(),
        "split margin 2LAL buffer SRAM 0.6 1e-7 Trapezoid"
    );
    let dir = std::env::temp_dir().join(format!("recant-card-key-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let feol_raw = ".include /host/m.lib\npre_osdi /host/b.osdi\nVdd vdd 0 0.7";
    assert_ne!(
        feol_spec(sram.tools(), feol_raw).unwrap(),
        feol_spec(lvt.tools(), feol_raw).unwrap()
    );
    for f in vf::FLAVORS {
        for &corner in &recant_spice::tgate_sweep::CORNERS {
            let b = vf::bench(&tools, &mut cache, f, Cond { corner, temp: 25.0 }).unwrap();
            let card = model_text(b.tools()).unwrap();
            assert_eq!(ck::vf_suffix(&b, f, corner, &card), "", "{f:?} {corner}");
        }
    }
    let sram_card = model_text(sram.tools()).unwrap();
    assert_ne!(
        ck::vf_suffix(&sram_load, Flavor::Sram, "TT", &sram_card),
        ""
    );
    for (i, (b_own, own_f, other_f)) in [
        (&sram, Flavor::Sram, Flavor::Lvt),
        (&lvt, Flavor::Lvt, Flavor::Sram),
    ]
    .into_iter()
    .enumerate()
    {
        let tl = b_own.tools();
        let models = &tl.models;
        let jobs = [(RAMPS[1], None)];
        assert!(!bm::bench_keys_on(b_own, (own_f, 0.60), &jobs).unwrap()[0].contains(" card "));
        let card = std::fs::read_to_string(models).unwrap();
        let f = fingerprint(&card);
        eprintln!("  card {i} ({} bytes): {f:#018x}", card.len());
        assert_eq!(f, KEPT[i].1, "{}", KEPT[i].0);
        assert_eq!(model_text(tl).unwrap(), card);
        assert_eq!(ck::suffix_for(own_f, &card), "");
        assert_ne!(ck::suffix_for(other_f, &card), "");
        let st_step = recant_spice::bank_step::Step::trap(3200);
        let st_cell = (recant_spice::s2lal::Cell::Buffer, true);
        assert!(!bm::card_key_on(own_f, &t_sram, &card).contains(" card "));
        assert!(bm::card_key_on(other_f, &t_sram, &card).contains(" card "));
        if i == 0 {
            assert_eq!(ck::keyed(&card), None);
            assert_eq!(corner_card(tl, Cond::TYPICAL).unwrap(), None);
            assert_eq!(cond_deck(tl, Cond::TYPICAL, "deck").unwrap(), "deck");
            assert_eq!(feol_spec(tl, feol_raw).unwrap(), portable_deck(feol_raw));
            assert_eq!(ck::suffix(&card), "");
            assert!(
                !recant_spice::steady_key::key(
                    "SRAM 25 C bench 1",
                    st_cell,
                    (&t_sram, &t_sram),
                    st_step,
                    &card
                )
                .contains(" card ")
            );
            assert!(
                recant_spice::steady_key::key(
                    "LVT 25 C bench 1",
                    st_cell,
                    (&t_sram, &t_sram),
                    st_step,
                    &card
                )
                .contains(" card ")
            );
        } else {
            assert_eq!(ck::keyed(&card).as_deref(), Some(card.as_str()));
            assert!(corner_card(tl, Cond::TYPICAL).unwrap().is_some());
            assert_ne!(cond_deck(tl, Cond::TYPICAL, "deck").unwrap(), "deck");
            assert_ne!(feol_spec(tl, feol_raw).unwrap(), portable_deck(feol_raw));
            assert_ne!(ck::suffix(&card), "");
            assert!(
                !recant_spice::steady_key::key(
                    "LVT 25 C bench 1",
                    st_cell,
                    (&t_sram, &t_sram),
                    st_step,
                    &card
                )
                .contains(" card ")
            );
            assert!(
                recant_spice::steady_key::key(
                    "SRAM 25 C bench 1",
                    st_cell,
                    (&t_sram, &t_sram),
                    st_step,
                    &card
                )
                .contains(" card ")
            );
        }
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
                feol_spec(tl, feol_raw).unwrap(),
                feol_spec(m, feol_raw).unwrap()
            );
            assert_ne!(
                card_key("deck\n", tl, 0.0, 25.0).unwrap(),
                card_key("deck\n", m, 0.0, 25.0).unwrap()
            );
            let sk = |x: &Tools| {
                switch_key(x, &sram.setup.pair.nmos, CONTACT_OHM_FIN, 0.70, 25.0).unwrap()
            };
            assert_ne!(sk(tl), sk(m));
            let mut b_m = sample_bench_from(b_own, m);
            assert_ne!(
                bm::bench_keys_on(b_own, (own_f, VDD), &jobs).unwrap(),
                bm::bench_keys_on(&b_m, (own_f, VDD), &jobs).unwrap()
            );
            let _ = &mut b_m;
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

fn sample_bench_from(base: &Bench, tools: &Tools) -> Bench {
    let dir = std::env::temp_dir().join(format!("recant-card-key-it-{}", std::process::id()));
    ck::sample_bench(
        &dir,
        "bm",
        base.tg.flavor,
        (&base.tg.corner, base.setup.temp),
        base.tg.shift,
        tools,
    )
}
