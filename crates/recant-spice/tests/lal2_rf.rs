//! The 2LAL register-file row of issue #20 on the calibrated ASAP7 cards,
//! at the 1 MHz pick of #290 (SRAM 0.60 V, 100 ns ramps), TT 25 °C, with
//! the median #17 wire: it is written twice, read after each write and
//! holds within the tolerances; with the read made a direct connection
//! (the ring node passed onto the bit line by an NMOS on the read clock)
//! or with the write port left connected after the first write, it fails.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_rf -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain::{Chain, Wave};
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run::{self as cr, Outcome};
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_rf::{self as rf, Ops, READ_CLOCKS};
use recant_spice::lal2_ring::WRITE_IN;
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice;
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

/// The estimated peak memory of a run of the row (14 waves), bytes: 15%
/// over the largest measured, 177.1 MiB (MSIGaming, 2026-11-08, every
/// ngspice process's `VmHWM` polled every 20 ms: 123.8–177.1 MiB over the
/// 4 runs, the mutants included).
const RUN: u64 = 204 << 20;

/// The deck of the row (its chain changed by `change`, its text by
/// `edit`), run and checked against the row.
fn run_with(
    b: &Bench,
    change: &dyn Fn(&mut Chain),
    edit: &dyn Fn(&str) -> String,
) -> Result<Outcome, String> {
    let (t, w) = (timing(), wiring(Quantile::Median).unwrap());
    let c = rf::chain(&t);
    let mut built = c.clone();
    change(&mut built);
    let body = cr::deck(&built, &b.setup.pair, &t, Some(&w));
    let edited: String = body.lines().map(edit).collect();
    ngspice::sized(RUN, || {
        cr::run_deck(b.tools(), &b.setup.pair, 25.0, &t, (&c, Some(&w)), &edited)
    })
}

fn run(b: &Bench, edit: &dyn Fn(&str) -> String) -> Outcome {
    run_with(b, &|_| (), edit).unwrap()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn rf_row_writes_reads_and_holds() {
    let b = bench();
    let o = run(&b, &|l| format!("{l}\n"));
    let x = Ops::of(&o);
    eprintln!("used {:.3}, start {:.4}, {x:?}", o.used(), o.start);
    assert!(o.functional(), "{o:?}");
    // every bit's read node tracks as well in the read cycles as in the
    // hold cycles, within a tenth of the tracking tolerance
    for (k, [read, hold]) in x.node.iter().enumerate() {
        assert!(*read < hold + 0.01, "bit {k}: read {read} hold {hold}");
    }
    budget_kept();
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
    // the write port left connected during hold: the new-value control
    // never opens again after the first write
    let held = |c: &mut Chain| {
        for (name, w) in &mut c.extras {
            if name.starts_with(WRITE_IN)
                && let Wave::Windows { windows, .. } = w
            {
                windows.truncate(1);
                windows[0].1 = f64::INFINITY;
            }
        }
    };
    // with the port on its resting driver, both wires of the ring's input
    // rest at 0 and both pass PMOSes conduct: either a check fails or
    // ngspice cannot finish the run (observed 2026-11-07: "Timestep too
    // small" at 5.3 µs, the first cycle the port should have been closed)
    match run_with(&b, &held, &|l| format!("{l}\n")) {
        Ok(o) => assert!(!o.functional(), "{o:?}"),
        Err(e) => {
            // the run stops in a ring's input port, after the first write
            // ends (tick 6 of cycle 4), not anywhere else
            let at = e
                .split("Timestep too small; time = ")
                .nth(1)
                .and_then(|x| x.split(',').next())
                .and_then(|x| x.parse::<f64>().ok())
                .expect(&e);
            let t = timing();
            let closed = rf::WRITES[0].0 as f64 * t.cycle() + 6.0 * t.tick();
            assert!(at > closed, "stopped at {at:e} s, before {closed:e} s");
            let node = e
                .split("trouble with node \"")
                .nth(1)
                .and_then(|x| x.split('"').next())
                .expect(&e);
            assert!(node.starts_with('r') && node.contains("in_"), "{node}");
        }
    }
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issues #330, #342).
fn budget_kept() {
    let (made, bad) = ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
