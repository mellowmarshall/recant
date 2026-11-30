//! The routed-net statistics of issue #17 on a real Baseline A run: the
//! gated design's DEF (written here by OpenROAD) and SPEF reproduce the
//! committed summary `crates/recant-spice/tests/data/wire_nets.tsv`, and
//! the platform's `setRC.tcl` predicts each data bucket's extracted wire C
//! and R within 3% from the routed lengths and vias (the check of its
//! units, the join and the layer mix: setRC is a fit to OpenRCX SPEFs, so
//! this is not an independent check of the extraction). Reads the run
//! directory under `RECANT_BASELINE_WORK` (as the flow tests) and writes
//! `gated/pnr/final.def` and `gated/pnr/wires.tcl` there.
//!
//! Setup: a work directory whose `gated/pnr/` holds the routed design's
//! `final.odb` and `final.spef` (a Baseline A run, `recant-baseline run`,
//! or links to one: the committed summary is of the #135 gated run,
//! `/data/Dev/recant/scratch-135/run/gated/pnr`); then
//! `RECANT_BASELINE_WORK=<work> cargo test --release -p recant-baseline --test wires -- --ignored --nocapture`.

use recant_baseline::core::Core;
use recant_baseline::design::Gating;
use recant_baseline::flow::Flow;
use recant_baseline::tools::Tools;
use recant_baseline::wire_routes;
use recant_spice::wire_nets::{self, DATA};
use std::path::PathBuf;

const COMMITTED: &str = include_str!("../../../recant-spice/tests/data/wire_nets.tsv");

#[test]
#[ignore = "needs the Baseline A tools and a Baseline A run with the gated design placed and routed (scripts/baseline/setup.sh)"]
fn routed_nets_reproduce_the_committed_summary() {
    let work = std::env::var_os("RECANT_BASELINE_WORK").map_or_else(
        || PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("baseline"),
        PathBuf::from,
    );
    let flow = Flow::all(Core::PicoRV32, Tools::from_env(), work);
    let run = flow.design_dir(Gating::Gated, "");
    let (rows, skipped) = wire_routes::run(&flow.tools, &run).expect("summary");
    println!("{skipped:?}");
    let committed = wire_nets::parse(COMMITTED).expect("committed summary");
    assert_eq!(rows.len(), committed.len());
    for (a, b) in rows.iter().zip(&committed) {
        assert_eq!((&a.set, &a.fanout), (&b.set, &b.fanout));
        for (x, y) in a.values.iter().zip(&b.values) {
            assert!(
                (x / y - 1.0).abs() < 1e-6,
                "{} {}: {x} vs {y}",
                a.set,
                a.fanout
            );
        }
    }
    for r in rows.iter().filter(|r| r.set == DATA) {
        let c = r.num("c_total_f").unwrap() / r.num("c_setrc_f").unwrap();
        let res = r.num("r_total_ohm").unwrap() / r.num("r_setrc_ohm").unwrap();
        println!("data {}: SPEF/setRC C {c:.4}, R {res:.4}", r.fanout);
        assert!(
            (c - 1.0).abs() < 0.03 && (res - 1.0).abs() < 0.03,
            "{}",
            r.fanout
        );
    }
}
