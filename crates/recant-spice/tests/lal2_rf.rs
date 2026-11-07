//! The 2LAL register-file row of issue #20 on the calibrated ASAP7 cards,
//! at the 1 MHz pick of #290 (SRAM 0.60 V, 100 ns ramps), TT 25 °C, with
//! the median #17 wire: it is written twice, read after each write and
//! holds within the tolerances; with the read made a direct connection
//! (the ring node passed onto the bit line by an NMOS on the read clock)
//! or with the write port left connected during hold, it fails.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_rf -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain_run::{self as cr, Outcome};
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_rf::{self as rf, Ops, READ_CLOCKS};
use recant_spice::lal2_ring::WRITE_IN;
use recant_spice::lal2_wire::Quantile;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self, Cond};

fn bench() -> Bench {
    let mut cache = Cache::open(None).unwrap();
    vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap()
}

fn timing() -> Timing {
    let p = PICKS[1];
    Timing::new(p.vdd, p.ramp)
}

/// The deck of the row, edited by `edit`, run and checked against the row.
fn run(b: &Bench, edit: &dyn Fn(&str) -> String) -> Outcome {
    let (t, w) = (timing(), cr::wiring(Quantile::Median).unwrap());
    let c = rf::chain(&t);
    let body = cr::deck(&c, &b.setup.pair, &t, Some(&w));
    let edited: String = body.lines().map(edit).collect();
    cr::run_deck(b.tools(), &b.setup.pair, 25.0, &t, (&c, Some(&w)), &edited).unwrap()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn rf_row_writes_reads_and_holds() {
    let b = bench();
    let o = run(&b, &|l| format!("{l}\n"));
    let x = Ops::of(&o);
    eprintln!("used {:.3}, start {:.4}, {x:?}", o.used(), o.start);
    assert!(o.functional(), "{o:?}");
    // the read node is checked during each read
    let node = o.unit(&rf::stage(0, rf::READ_STAGE)).unwrap();
    assert!(node.used() < 1.0, "{node:?}");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn rf_row_mutants_fail() {
    let b = bench();
    // bit 0's read made a direct connection: its forward T-gates pass the
    // ring node S_0 onto the bit line, on the read clock (the PMOS off)
    let tap = format!("{}_{}", READ_CLOCKS[0], rf::bit_line(0));
    let s0 = rf::stage(0, rf::READ_STAGE);
    let direct = |l: &str| {
        let w: Vec<&str> = l.split(' ').collect();
        if w.len() > 5 && w[1] == tap && w[2].starts_with(&s0) {
            let own = format!("{s0}{}h", &w[3][w[3].len() - 2..w[3].len() - 1]);
            let gate = if w[4] == "0" { tap.as_str() } else { "vdd" };
            format!("{} {own} {gate} {} {}\n", w[0], w[3], w[4..].join(" "))
        } else {
            format!("{l}\n")
        }
    };
    let o = run(&b, &direct);
    let bl = o.unit(&rf::bit_line(0)).unwrap();
    eprintln!("direct read: bit line {bl:?}, used {:.3}", o.used());
    assert!(!o.functional() && bl.used() > 1.0, "{o:?}");
    // the write port left connected during hold
    let held = |l: &str| {
        if l.starts_with(&format!("V{WRITE_IN} ")) {
            format!("V{WRITE_IN} {WRITE_IN} 0 {}\n", timing().vdd)
        } else if l.starts_with(&format!("V{WRITE_IN}b ")) {
            format!("V{WRITE_IN}b {WRITE_IN}b 0 0\n")
        } else {
            format!("{l}\n")
        }
    };
    let o = run(&b, &held);
    eprintln!("write port connected: used {:.3}", o.used());
    assert!(!o.functional(), "{o:?}");
}
