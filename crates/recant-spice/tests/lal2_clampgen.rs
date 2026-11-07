//! The helper-clamp generator of issue #274 on the calibrated ASAP7 cards
//! (SRAM, TT 25 °C, 0.55 V, 100 ns ramps): its helpers track `č`, and
//! driving the helper clamps of the gates it serves costs energy (more
//! than the generator with no load).
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_clampgen -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_clampgen::{self as clampgen, SHARE};
use recant_spice::s2lal_bench::TRACK_TOL;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self, Cond};

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn helpers_track_and_their_load_costs_energy() {
    let mut cache = Cache::open(None).unwrap();
    let b =
        vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let t = Timing::new(0.55, 100e-9);
    let (pair, cap) = (&b.setup.pair, b.setup.gate_cap);
    let loaded = clampgen::run(b.tools(), pair, 25.0, cap, &t, 1, SHARE).unwrap();
    let bare = clampgen::run(b.tools(), pair, 25.0, cap, &t, 1, 0).unwrap();
    eprintln!("{loaded:?}\n{bare:?}");
    assert!(loaded.track < TRACK_TOL, "{loaded:?}");
    assert!(loaded.per_cycle() > bare.per_cycle(), "{loaded:?} {bare:?}");
}
