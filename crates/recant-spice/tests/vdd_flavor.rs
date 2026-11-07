//! The Vdd × flavor benches of issue #16 on the calibrated ASAP7 cards:
//! each flavor's bench carries its own cards (and SRAM's SS bench the SS
//! cards), the buffer's slow-clock energy orders by threshold, and the
//! clock arrives later through more T-gates in series and more fan-out.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test vdd_flavor -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_load::Fanout;
use recant_spice::vdd_flavor::{self, Cond};
use recant_spice::vdd_flavor_chain::{self as chain, Chain};

/// Each flavor's bench has its own models and corner, and at 0.5 V with
/// 100 ns ramps (1 MHz, leakage-dominated) the buffer's energy per
/// operation falls with the threshold: SLVT > LVT > RVT > SRAM. Observed
/// 2026-11-06 (TT 25 °C): about 110, 7, 0.9 and 0.4 aJ... see the report.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn bench_carries_its_flavor_and_energy_orders_by_threshold() {
    let t = asap7::tools_dir();
    let mut cache = Cache::open(None).unwrap();
    let ss = Cond {
        corner: "SS",
        temp: -40.0,
    };
    let sram = vdd_flavor::bench(&t, &mut cache, Flavor::Sram, ss).unwrap();
    assert_eq!(sram.tg.case.corner(), "SS");
    assert_eq!(sram.setup.temp, -40.0);
    let mut e = Vec::new();
    for f in vdd_flavor::FLAVORS {
        let b = vdd_flavor::bench(&t, &mut cache, f, Cond::TYPICAL).unwrap();
        let (n, p) = f.models();
        assert_eq!(
            (
                b.setup.pair.nmos.model.as_str(),
                b.setup.pair.pmos.model.as_str()
            ),
            (n.as_str(), p.as_str())
        );
        assert_eq!(b.tg.flavor, f);
        let o = b
            .run(
                Cell::Buffer,
                &Timing::new(0.5, 100e-9),
                Fanout::Buffer,
                false,
                false,
            )
            .unwrap();
        assert!(o.functional() && o.tracks(), "{f:?}: {o:?}");
        eprintln!("{}: {:.3} aJ", f.lib(), o.per_op() * 1e18);
        e.push(o.per_op());
    }
    assert!(e.windows(2).all(|w| w[0] > w[1]), "{e:?}");
}

/// The clock reaches the end of the chain later through more T-gates and
/// into more fan-out, and arrives whole at 100 ns ramps (LVT, TT 25 °C,
/// 0.5 V).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn chain_lag_grows_with_depth_and_fanout() {
    let t = asap7::tools_dir();
    let mut cache = Cache::open(None).unwrap();
    let b = vdd_flavor::bench(&t, &mut cache, Flavor::Lvt, Cond::TYPICAL).unwrap();
    let s = &b.setup;
    let run = |depth: usize, fanout: usize, ramp: f64| {
        let c = Chain { depth, fanout };
        chain::run(
            b.tools(),
            &s.pair,
            s.gate_cap,
            s.temp,
            c,
            &Timing::new(0.5, ramp),
        )
        .unwrap()
    };
    let d: Vec<f64> = chain::DEPTHS.iter().map(|&k| run(k, 1, 1e-9).lag).collect();
    eprintln!("lag by depth: {d:?}");
    assert!(d.windows(2).all(|w| w[1] > w[0]) && d[0] > 0.0, "{d:?}");
    // depth k behaves like k times the resistance: the lag grows faster than k
    assert!(d[2] > 3.0 * d[0], "{d:?}");
    let n: Vec<f64> = chain::FANOUTS
        .iter()
        .map(|&k| run(1, k, 1e-9).lag)
        .collect();
    eprintln!("lag by fan-out: {n:?}");
    assert!(n.windows(2).all(|w| w[1] > w[0]), "{n:?}");
    let slow = run(3, 1, 100e-9);
    assert!(slow.loss < 0.01, "{slow:?}");
}
