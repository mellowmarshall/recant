//! The #16 pick rule with the #17 stage wires (issue #20) on the real
//! tools: every datapath cell of the rule carries its stage wire, so each
//! wired run uses more of the tolerance and more energy than the same cell
//! without wires, and the p90 wire more than the median.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test vdd_flavor_wire -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_wire::Quantile;
use recant_spice::lal2_wire_report::{NETS, TAU};
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::Cond;
use recant_spice::vdd_flavor_pick::{DATAPATH_CELLS, used};
use recant_spice::vdd_flavor_runs::{Job, run_jobs};
use recant_spice::vdd_flavor_wire::{Ctx, Sets, Want, WireOpt, fill};
use recant_spice::{wire_nets, wire_preset};

/// At the 10 MHz pick with wires (SRAM 0.70 V, 10 ns ramps), SS −40 °C
/// (the weakest T-gate): each cell's p90 run uses more of the tolerance
/// than its median run, which uses more than the bare cell, at more
/// energy per operation.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn every_datapath_cell_carries_its_wire() {
    let tools = asap7::tools_dir();
    let mut vf = Cache::open(None).unwrap();
    let row = wire_preset::tau_row(TAU).unwrap();
    let rows = wire_nets::parse(NETS).unwrap();
    let ctx = Ctx::new(&tools, &mut vf, &[Flavor::Sram], row, rows).unwrap();
    let cond = Cond {
        corner: "SS",
        temp: -40.0,
    };
    let (vdd, ramp) = (0.70, 10e-9);
    let want: Vec<Want> = DATAPATH_CELLS
        .iter()
        .map(|&c| (c, Flavor::Sram, cond, vdd, ramp))
        .collect();
    let mut cache = Cache::open(None).unwrap();
    let mut sets = Sets::default();
    let log = |line: &str| eprintln!("{line}");
    for q in Quantile::ALL {
        fill(
            &ctx,
            &mut cache,
            &mut sets,
            WireOpt::of(q),
            &want,
            f64::NEG_INFINITY,
            &log,
        )
        .unwrap();
    }
    let bench = ctx.bench(Flavor::Sram, cond).unwrap();
    let jobs: Vec<Job> = DATAPATH_CELLS
        .iter()
        .map(|&cell| Job {
            bench,
            cell,
            flavor: Flavor::Sram,
            cond,
            timing: Timing::new(vdd, ramp),
            wire: None,
        })
        .collect();
    let bare = run_jobs(&mut cache, &jobs, &log).unwrap();
    for (w, b) in want.iter().zip(&bare) {
        let med = sets.run(WireOpt::of(Quantile::Median), *w).unwrap();
        let p90 = sets.run(WireOpt::of(Quantile::P90), *w).unwrap();
        let e = |r: &recant_spice::vdd_flavor_results::Run| r.outcome.as_ref().unwrap().per_op();
        let name = w.0.name();
        eprintln!(
            "{name}: used bare {:.3} median {:.3} p90 {:.3}; aJ {:.3} / {:.3} / {:.3}",
            used(Some(b)),
            used(Some(med)),
            used(Some(p90)),
            e(b) * 1e18,
            e(med) * 1e18,
            e(p90) * 1e18
        );
        assert!(used(Some(b)) < used(Some(med)), "{name}: median wire");
        assert!(used(Some(med)) < used(Some(p90)), "{name}: p90 wire");
        assert!(e(b) < e(med) && e(med) < e(p90), "{name}: energy");
        assert!(used(Some(p90)).is_finite());
    }
}
