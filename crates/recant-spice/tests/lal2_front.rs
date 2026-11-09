//! Issue #419's decks on the calibrated ASAP7 cards at the 1 MHz pick of
//! #290 (SRAM 0.60 V, 100 ns ramps), TT 25 °C, the median #17 wire: each
//! deck (a logic deck's first run of inputs) is functional, and each
//! deck's mutant fails its checks:
//! - 1a without the rest hold (the bit lines float);
//! - 1b with an unselected row's arm always selected (a bit-line fight);
//! - the index decoder and the equality, unchanged, checked against their
//!   chains with one wave of one signal flipped (a line, an XOR): the
//!   tracking check must see it.
//!
//! A mutant must finish and fail its checks: an error (ngspice's, the
//! pool's, the bench's) fails the test.
//!
//! Deck 3b (the 32-input OR and the resolve's select bit) has no test
//! here: with its fan-out tree it does not converge (a follow-up).
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_front -- --ignored --nocapture --test-threads=1`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain::{Chain, Kind};
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run as cr;
use recant_spice::lal2_front_jobs::{Job, Run, simulate};
use recant_spice::lal2_front_report::Deck;
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self, Cond};

/// Run `deck`'s first chain at the 1 MHz pick, its deck built from the
/// chain changed by `change` and its text edited by `edit`, checked
/// against the chain changed by `expect`.
fn run(
    deck: Deck,
    change: &dyn Fn(&mut Chain),
    edit: &dyn Fn(&str) -> bool,
    expect: &dyn Fn(&mut Chain),
) -> Result<Run, String> {
    let p = PICKS[1];
    let t = Timing::new(p.vdd, p.ramp);
    let mut chain = deck.chains(&t).remove(0);
    let mut mutant = chain.clone();
    change(&mut mutant);
    expect(&mut chain);
    let mut cache = Cache::open(None)?;
    let b = vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Sram, Cond::TYPICAL)?;
    let j = Job {
        key: String::new(),
        chain: &chain,
        cond: Cond::TYPICAL,
        flavor: Flavor::Sram,
        t,
        wiring: wiring(Quantile::Median)?,
        bytes: deck.bytes(),
    };
    let body = cr::deck(&mutant, &b.setup.pair, &t, Some(&j.wiring));
    let kept: String = body
        .lines()
        .filter(|l| edit(l))
        .map(|l| format!("{l}\n"))
        .collect();
    simulate(&b, &b.setup.pair, &j, &kept)
}

fn functional(deck: Deck) {
    let r = run(deck, &|_| (), &|_| true, &|_| ()).unwrap();
    eprintln!(
        "{}: used {:.3}, start {:.4}, {} points",
        deck.name(),
        r.o.used(),
        r.o.start,
        r.o.points
    );
    assert!(r.o.functional(), "{}: {:?}", deck.name(), r.o.used());
    ngspice::assert_budget_kept();
}

/// A mutant is caught by the checks: its run finishes (any error,
/// ngspice's or the pool's, fails the test) and is not functional.
fn caught(
    deck: Deck,
    change: &dyn Fn(&mut Chain),
    edit: &dyn Fn(&str) -> bool,
    expect: &dyn Fn(&mut Chain),
) {
    let r = run(deck, change, edit, expect).unwrap();
    eprintln!("{} mutant: used {:.3}", deck.name(), r.o.used());
    assert!(!r.o.functional(), "{} mutant passed", deck.name());
    ngspice::assert_budget_kept();
}

/// The checked chain with `s`'s value flipped in wave `w` (index, wave −1
/// first): the deck, unchanged, converges, and its outcome must not match.
fn flip(c: &mut Chain, s: &str, w: usize) {
    let x = c.signals.iter_mut().find(|x| x.name == s).unwrap();
    x.values[w] = x.values[w].map(|v| !v);
}

/// Replace input `from` of stage `s` by `to` (forward and reverse).
fn rewire(c: &mut Chain, s: &str, f: &dyn Fn(&mut Vec<String>, &mut Vec<String>)) {
    let x = c.signals.iter_mut().find(|x| x.name == s).unwrap();
    if let Kind::Stage { fwd, rev, .. } = &mut x.kind {
        f(fwd, rev);
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn ports_deck_is_functional() {
    functional(Deck::Ports(5));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn ports_deck_needs_its_rest_hold() {
    // the rest hold is the NMOS from each bit-line gate output to 0 on the
    // port's rest signal
    caught(
        Deck::Ports(5),
        &|_| (),
        &|l| !(l.contains(" qs") && l.contains("_1h 0 0 ")),
        &|_| (),
    );
}

/// The 31-row line (one context's): the flat 155-row line fails tracking
/// at the 10 MHz pick and at 1 MHz SS −40 °C.
const COLUMN: Deck = Deck::Column(recant_spice::lal2_rf_column::SHORT);

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn column_deck_is_functional() {
    functional(COLUMN);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn column_deck_catches_a_fight() {
    // an unselected row's arm on column 0 always selected
    caught(
        COLUMN,
        &|c| {
            rewire(c, "bl0_", &|f, r| {
                (f[8], r[8]) = ("~off_".into(), "~offc_".into())
            })
        },
        &|_| true,
        &|_| (),
    );
}

const DECODER: Deck = Deck::Decoder(recant_spice::lal2_decoder::INDEX);

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn decoder_deck_is_functional() {
    functional(DECODER);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn decoder_deck_catches_a_flipped_line() {
    // line 1 checked with its value of wave 2 flipped
    caught(DECODER, &|_| (), &|_| true, &|c| flip(c, "ln1_", 3));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn equality_deck_is_functional() {
    functional(Deck::Equality);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn equality_deck_catches_a_flipped_xor() {
    // x2 checked with its value of wave 3 flipped
    caught(Deck::Equality, &|_| (), &|_| true, &|c| flip(c, "x2_", 4));
}
