//! A rebuilt BSIM-CMG binary (`bsimcmg.osdi`) changes every bank store key
//! kind (issue #502), as a refit card does (#494). The binaries and cards
//! here are stand-ins: no ngspice, no tools.

use recant_spice::asap7::Flavor;
use recant_spice::bank::{C_REF, Cx, Design, Load, PICKS, QModel};
use recant_spice::bank_card_key::{sample_card, sample_tools};
use recant_spice::bank_cosim::{Split, timing};
use recant_spice::bank_cosim_jobs::cond_deck;
use recant_spice::bank_even::with_traps;
use recant_spice::bank_even_taps::taps_key;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_slow_run::{self as sr, CASES, Plant};
use recant_spice::bank_trap_cap::{CONTACT_OHM_FIN, switch_key};
use recant_spice::bank_trap_cap_run::{corner_card, segment_key};
use recant_spice::bank_trap_corners::portable_spec;
use recant_spice::bank_trap_run as tr;
use recant_spice::deck::Tools;
use recant_spice::devices::Device;
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::vdd_flavor::Cond;
use std::path::Path;

/// Every key kind of the bank stores at `cond` with `tools`, each built
/// as its run builds it: the switched-`C_L` segment, the block /
/// co-simulation deck, the ideal-trap segment (the run's and the one-off
/// key), the even taps, the slow-loop segment, the switch `.op`/`.ac`
/// spec, the corner switch spec and the cell bench (#494's `LVT` and the
/// pick's `SRAM`, 2 runs each): 12 keys.
fn keys(tools: &Tools, cond: Cond) -> Vec<String> {
    let d = with_traps(
        &Design::new(
            PICKS[0],
            (
                Load {
                    c: C_REF,
                    tau: 1e-11,
                },
                Load { c: 0.0, tau: 1e-11 },
            ),
            QModel::Equal,
        ),
        1e-13,
    );
    let t = timing(&px::PICKS[0]);
    let p = Plant {
        tools,
        temp: cond.temp,
        design: &d,
        timing: &t,
        ph: 3,
        tau: 1e-11,
    };
    let n = Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let split = tr::reduced(&Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: C_REF,
            tau: 1e-11,
        },
    });
    let src = [[Cx::new(1e-5, 0.0), Cx::default(), Cx::default()]];
    let r = tr::Trapped {
        tools,
        temp: cond.temp,
        design: &d,
        timing: &t,
        ph: 5,
        split: &split,
        source: &src,
        trim: None,
    };
    // each key as its store builds it: from the tools, through the
    // function that the run calls
    let card = corner_card(tools, cond).unwrap();
    let jobs = [(RAMPS[1], None), (RAMPS[1], Some(Error::None))];
    let mut v = vec![
        segment_key("deck\n", card.as_deref(), 286.0, cond.temp),
        cond_deck(tools, cond, "deck").unwrap(),
        tr::card_key_with("deck\n", &tr::stored_card(&r).unwrap(), 0.0, cond.temp),
        tr::card_key("deck\n", tools, 0.0, cond.temp).unwrap(),
        taps_key(tools, cond, "random", "deck\n").unwrap(),
        sr::card_stored(
            &p,
            &CASES[2],
            "deck\n",
            &sr::stored_card(&p).unwrap(),
            Path::new("store"),
        )
        .display()
        .to_string(),
        switch_key(tools, &n, CONTACT_OHM_FIN, 0.70, cond.temp).unwrap(),
        portable_spec(tools, "deck\n").unwrap(),
    ];
    v.extend(bm::bench_keys(tools, (FLAVOR, VDD), &jobs).unwrap());
    v.extend(bm::bench_keys(tools, (Flavor::Sram, 0.60), &jobs).unwrap());
    v
}

#[test]
fn a_rebuilt_binary_changes_every_key_kind_at_typical_and_at_a_corner() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("osdi-key");
    let card = sample_card(1.80);
    let a = sample_tools(&dir, "a", &card, b"bsimcmg build 1");
    // the same length, one byte apart
    let b = sample_tools(&dir, "b", &card, b"bsimcmg build 2");
    let ss = Cond {
        corner: "SS",
        temp: 125.0,
    };
    for cond in [Cond::TYPICAL, ss] {
        let (ka, kb) = (keys(&a, cond), keys(&b, cond));
        assert_eq!(ka.len(), 12);
        for (i, (x, y)) in ka.iter().zip(&kb).enumerate() {
            assert_ne!(x, y, "key kind {i} at {cond:?} ignores the binary");
        }
        // the same binary at another path keeps every key (no host path)
        let c = sample_tools(&dir.join("other"), "c", &card, b"bsimcmg build 1");
        assert_eq!(ka, keys(&c, cond), "{cond:?}");
    }
}
