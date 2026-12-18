//! The Vdd × flavor benches of issue #16 on the calibrated ASAP7 cards:
//! each flavor's bench carries its own cards (and SRAM's SS bench the SS
//! cards), each corner its own fitted shift, the swept temperature reaches
//! every deck, the buffer's slow-clock energy orders by threshold, the
//! clock arrives later through more T-gates in series and more fan-out,
//! and the measurement window starts exactly at the bench's second pass.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test vdd_flavor -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::energy::{self, Table};
use recant_spice::lal2::Family;
use recant_spice::ngspice;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_checks::TRACK_SAMPLES;
use recant_spice::s2lal_load::Fanout;
use recant_spice::vdd_flavor::{self, Cond};
use recant_spice::vdd_flavor_chain::{self as chain, Chain};
use recant_spice::vdd_flavor_runs::{window_from, window_of};

fn cond(corner: &'static str, temp: f64) -> Cond {
    Cond { corner, temp }
}

/// The estimated peak memory of a chain run (depth and fan-out up to 4),
/// bytes: 15% over the largest measured, 15.4 MiB (MSIGaming, 2026-11-08,
/// every ngspice process's `VmHWM` polled every 20 ms: 14.9–15.4 MiB over
/// 10 runs).
const CHAIN_RUN: u64 = 18 << 20;

/// The estimated peak memory of the latch run, bytes: 15% over the
/// measured 32.3 MiB (as [`CHAIN_RUN`], 1 run).
const LATCH_RUN: u64 = 38 << 20;

/// Each flavor's bench has its own models and corner, and at 0.5 V with
/// 100 ns ramps (1 MHz, leakage-dominated) the buffer's energy per
/// operation falls with the threshold: SLVT > LVT > RVT > SRAM. Observed
/// 2026-11-06 (TT 25 °C): 1929, 189, 17.0 and 2.38 aJ.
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
    ngspice::assert_budget_kept();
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
        let t = Timing::new(0.5, ramp);
        ngspice::sized(CHAIN_RUN, || {
            chain::run(b.tools(), &s.pair, s.gate_cap, s.temp, c, &t)
        })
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
    ngspice::assert_budget_kept();
}

/// Each corner of a flavor with a Liberty file there runs with the shift
/// fitted at that corner (LVT SS and SRAM SS differ from TT); SRAM FF,
/// whose Liberty file is omitted (#2098), runs its FF cards with the TT
/// shift.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn each_corner_has_its_own_fitted_shift() {
    let t = asap7::tools_dir();
    let mut cache = Cache::open(None).unwrap();
    let b =
        |cache: &mut Cache, f, corner| vdd_flavor::bench(&t, cache, f, cond(corner, 25.0)).unwrap();
    assert_eq!(vdd_flavor::fit_corner(&t, Flavor::Lvt, "SS"), "SS");
    assert_eq!(vdd_flavor::fit_corner(&t, Flavor::Sram, "SS"), "SS");
    assert_eq!(vdd_flavor::fit_corner(&t, Flavor::Sram, "FF"), "TT");
    let (lvt_tt, lvt_ss) = (
        b(&mut cache, Flavor::Lvt, "TT"),
        b(&mut cache, Flavor::Lvt, "SS"),
    );
    eprintln!(
        "LVT shifts: TT {:?}, SS {:?}",
        lvt_tt.tg.shift, lvt_ss.tg.shift
    );
    assert_ne!(lvt_tt.tg.shift, lvt_ss.tg.shift);
    assert_eq!(lvt_ss.tg.case.corner(), "SS");
    let (sram_tt, sram_ss, sram_ff) = (
        b(&mut cache, Flavor::Sram, "TT"),
        b(&mut cache, Flavor::Sram, "SS"),
        b(&mut cache, Flavor::Sram, "FF"),
    );
    eprintln!(
        "SRAM shifts: TT {:?}, SS {:?}, FF {:?}",
        sram_tt.tg.shift, sram_ss.tg.shift, sram_ff.tg.shift
    );
    assert_ne!(sram_tt.tg.shift, sram_ss.tg.shift);
    assert_eq!(sram_ss.tg.case.corner(), "SS");
    assert_eq!(sram_tt.tg.shift, sram_ff.tg.shift);
    assert_eq!(sram_ff.tg.case.corner(), "FF");
    ngspice::assert_budget_kept();
}

/// The swept temperature reaches the T-gate sweep, the threshold run and
/// the chain deck: on the same cards (LVT TT), −40 °C and 125 °C give
/// different figures.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn the_swept_temperature_reaches_every_deck() {
    let t = asap7::tools_dir();
    let mut cache = Cache::open(None).unwrap();
    let (cold, hot) = (cond("TT", -40.0), cond("TT", 125.0));
    let bc = vdd_flavor::bench(&t, &mut cache, Flavor::Lvt, cold).unwrap();
    let bh = vdd_flavor::bench(&t, &mut cache, Flavor::Lvt, hot).unwrap();
    assert_eq!((bc.setup.temp, bh.setup.temp), (-40.0, 125.0));
    let differ = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(x, y)| (x / y - 1.0).abs() > 1e-3);
    let (tc, th) = (
        vdd_flavor::tgate_figures(&bc, cold, 0.5).unwrap(),
        vdd_flavor::tgate_figures(&bh, hot, 0.5).unwrap(),
    );
    assert!(differ(&tc, &th), "{tc:?} {th:?}");
    let (vc, vh) = (
        vdd_flavor::thresholds(&bc, cold).unwrap(),
        vdd_flavor::thresholds(&bh, hot).unwrap(),
    );
    assert!(differ(&vc, &vh) && vc[0] > vh[0], "{vc:?} {vh:?}");
    let ch = Chain {
        depth: 2,
        fanout: 1,
    };
    let tm = Timing::new(0.5, 1e-9);
    let (ac, ah) = (
        vdd_flavor::chain_arrival(&bc, cold, ch, &tm).unwrap(),
        vdd_flavor::chain_arrival(&bh, hot, ch, &tm).unwrap(),
    );
    assert!(differ(&[ac.lag], &[ah.lag]), "{ac:?} {ah:?}");
    ngspice::assert_budget_kept();
}

/// `tab` with a point at time `x` where every column is interpolated and
/// `node` is `v`.
fn with_point(tab: &Table, x: f64, node: &str, v: f64) -> Table {
    let time = &tab["time"];
    let i = time.iter().position(|&y| y >= x).unwrap();
    let mut out = tab.clone();
    for (k, col) in out.iter_mut() {
        let value = if k == node {
            v
        } else {
            energy::interp(time, &tab[k], x)
        };
        if time[i] == x {
            col[i] = value;
        } else {
            col.insert(i, value);
        }
    }
    out
}

/// On a real waveform (SRAM SS −40 °C, 0.70 V, latch pair at 1 MHz: the
/// largest DC start offset), the window value leaves out the start, and
/// the cut is exactly at the second pass: a spike at `ops·cycle` counts,
/// one a sample earlier does not. Observed 2026-11-06: whole run 7.2%,
/// window under 1%.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn the_window_starts_exactly_at_the_second_pass() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(None).unwrap();
    let b = vdd_flavor::bench(&tools, &mut cache, Flavor::Sram, cond("SS", -40.0)).unwrap();
    let t = Timing::new(0.7, 100e-9);
    let s = b.setup.with_fanout(Fanout::Buffer);
    let d = s2lal_bench::deck(&s, Cell::Latch, &t, false, false);
    let (o, tab) = ngspice::sized(LATCH_RUN, || {
        s2lal_bench::run_deck_with(b.tools(), &s, Cell::Latch, &t, &d, &[])
    })
    .unwrap();
    let win = |tab: &Table| window_of(tab, Family::Lal2, Cell::Latch, &t, &d.pattern).unwrap();
    let w = win(&tab);
    let whole = o.track.as_ref().unwrap().0;
    eprintln!("whole run {whole}, window {w}");
    assert!(whole > 0.05 && w < 0.5 * whole, "{whole} {w}");
    let cut = window_from(d.pattern.len(), &t);
    assert!((cut - d.pattern.len() as f64 * t.cycle()).abs() < 1e-18);
    let node = format!(
        "v({})",
        Family::Lal2.wires(Cell::Latch.outputs()[0], 0)[0].0
    );
    let dt = t.tick() / TRACK_SAMPLES as f64;
    assert!(win(&with_point(&tab, cut, &node, 10.0 * t.vdd)) > 9.0);
    assert_eq!(win(&with_point(&tab, cut - dt, &node, 10.0 * t.vdd)), w);
    ngspice::assert_budget_kept();
}
