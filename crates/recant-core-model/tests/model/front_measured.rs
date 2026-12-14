//! The measured front end (#419 on #36): its guards refuse what the decks
//! did not measure, each line is its count times its raw committed row by
//! hand, the SE it replaces and keeps add up to #410's, and the real
//! PISA-T workloads' M reads `#410 restated → #419 measured` beside the
//! unchanged #410 pins.

use crate::support;

use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::front::{Isa, equality, port_decoder};
use recant_core_model::front_measured::{
    FrontPrices, Key, MEDIAN_ONLY, MeasuredLedger, MeasuredLines, Shape, Split,
    full_barrel_measured_front, unit_row,
};
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::report::Workload;
use recant_core_model::report_front::{
    MEASURED_FRONT_ASSUMPTIONS, measured_assumptions, measured_m, measured_markdown,
};
use recant_energy::calibrate::TYPICAL;
use recant_energy::measured::Table;
use support::{examples, groups, timing};

/// The two picks: clock, set, the rf row's flavor and supply.
const PICKS: [(f64, &str, &str, &str); 2] = [
    (10e6, "stage2-10MHz", "SRAM", "0.70"),
    (1e6, "stage2-1MHz", "SRAM", "0.60"),
];

fn close(a: f64, b: f64) -> bool {
    a == b || ((a - b) / b).abs() <= 1e-12
}

fn close2(a: (f64, f64), b: (f64, f64)) -> bool {
    close(a.0, b.0) && close(a.1, b.1)
}

/// The committed row's own, copies, delivered and stages, read from the
/// text itself (not through the loader).
fn raw(unit: &str, hz: f64, flavor: &str, vdd: &str, wire: &str) -> [f64; 4] {
    let hz = format!("{hz}");
    let want = [unit, hz.as_str(), flavor, vdd, wire, "TT", "25"];
    let line = recant_energy::FRONT_TSV
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|c| c.len() > 10 && c[..7] == want)
        .unwrap_or_else(|| panic!("{want:?}"));
    std::array::from_fn(|k| line[7 + k].parse().expect("a number"))
}

/// The raw row's price at η with r: own + copies + (1 − η)·r·delivered.
fn hand(x: [f64; 4], eta: f64, r: f64) -> f64 {
    x[0] + x[1] + (1.0 - eta) * r * x[2]
}

fn tables() -> Tables {
    Tables::committed().expect("the committed tables")
}

fn both(t: &Tables, hz: f64, name: &str) -> (Prices, FrontPrices) {
    let p = Prices::at(t, hz, TYPICAL, name).expect("prices");
    let fp = FrontPrices::at(t, &p).expect("front prices");
    (p, fp)
}

fn key<'a>(unit: &'a str, hz: f64, vdd: &'a str, corner: &'a str, temp: &'a str) -> Key<'a> {
    let flavor = if hz == 1e8 { "LVT" } else { "SRAM" };
    Key {
        unit,
        hz,
        flavor,
        vdd,
        wire: "median",
        corner,
        temp,
    }
}

#[test]
fn the_loader_refuses_the_committed_bad_rows() {
    let t = tables();
    let bad = [
        (
            key("ts_row_sel", 10e6, "0.70", "TT", "25"),
            "not functional",
        ),
        (key("bl_read", 1e6, "0.60", "SS", "125"), "negative"),
        (
            key("ts_row_sel_a31", 1e8, "0.65", "TT", "25"),
            "not functional",
        ),
    ];
    for (k, why) in bad {
        let e = unit_row(&t.front, &k).expect_err("a bad row");
        assert!(e.contains(why), "{k:?}: {e}");
    }
    // the same keys' good neighbours load, all 7 columns keyed
    let ok = unit_row(&t.front, &key("ts_row_sel_a31", 10e6, "0.70", "TT", "25"));
    assert_eq!(ok.expect("a good row").se_count, 1);
    assert!(unit_row(&t.front, &key("bl_read_a31", 10e6, "0.60", "TT", "25")).is_err());
}

#[test]
fn no_median_only_unit_has_a_p90_row_and_one_is_refused() {
    let t = tables();
    for unit in MEDIAN_ONLY {
        let p90 = t
            .front
            .select(&[("unit", unit), ("wire", "p90")])
            .expect("columns");
        assert!(
            p90.is_empty(),
            "{unit} has a p90 row: price its high end with it"
        );
        assert!(
            !t.front
                .select(&[("unit", unit)])
                .expect("columns")
                .is_empty()
        );
    }
    for unit in ["dec5_31", "eq5"] {
        assert!(
            !t.front
                .select(&[("unit", unit), ("wire", "p90")])
                .unwrap()
                .is_empty()
        );
    }
    let p = Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("prices");
    let extra = "bl_read_a31\t10000000\tSRAM\t0.70\tp90\tTT\t25\t1e-16\t0e0\t1e-15\t1\t0\tread-bit\t1\tyes\tno\n";
    let mut u = tables();
    u.front = Table::parse(&format!("{}{extra}", recant_energy::FRONT_TSV), "unit").unwrap();
    let e = FrontPrices::at(&u, &p).expect_err("a p90 row of a median-only unit");
    assert!(e.contains("p90"), "{e}");
    // dec5_31 and eq5 need both ends: no fallback to the median
    let mut v = tables();
    let keep: Vec<&str> = recant_energy::FRONT_TSV
        .lines()
        .filter(|l| !(l.starts_with("eq5\t10000000") && l.contains("\tp90\tTT\t25\t")))
        .collect();
    v.front = Table::parse(&keep.join("\n"), "unit").unwrap();
    assert!(FrontPrices::at(&v, &p).is_err());
    // the ring's stages are #301's domain's
    let mut q = p.clone();
    q.restart.stages = 6;
    assert!(FrontPrices::at(&t, &q).unwrap_err().contains("stages"));
}

#[test]
fn every_unmeasured_core_shape_is_refused() {
    let t = tables();
    let (p, fp) = both(&t, 10e6, "stage2-10MHz");
    let one = Bits::of(&timing(), 32, &[], 0);
    let two = one.with_second_lane(&timing(), 32);
    for b in [one, two] {
        assert!(Shape::of(&b, &fp).is_ok());
    }
    let few = Bits::of(&timing(), 16, &[], 0);
    let mut threads = one;
    threads.contexts = 4;
    let mut ports = one;
    ports.front.read_ports = 7;
    let mut mixed = one;
    mixed.front.read_ports = 10;
    let mut half = two;
    half.front.read_ports = 5;
    for (b, what) in [
        (few, "nregs 16"),
        (threads, "4 contexts"),
        (ports, "7 read ports"),
        (mixed, "10 read ports single issue"),
        (half, "5 read ports dual issue"),
    ] {
        let e = MeasuredLedger::of(&cycle(), &b, (&p, &fp), 0.9, Gating::Clocked, Hold::All);
        assert!(e.is_err(), "{what}");
    }
    let mut dec = fp.clone();
    dec.dec.1.se_count = 50;
    assert!(Shape::of(&one, &dec).unwrap_err().contains("dec5_31"));
    // more rows selected than the thread select has
    let over = Events {
        cycles: 1,
        id_reads: 7 * 155 + 1,
        ..Events::default()
    };
    let e = MeasuredLines::of(&over, &one, (&p, &fp), 0.9, Gating::Clocked, (5, 5));
    assert!(e.unwrap_err().contains("rows selected"));
    let barrel = full_barrel_measured_front(&one, (&p, &fp), 0.9, 1.0, 2000.0, 0.0);
    assert!(barrel.is_err());
    // prices of another pick
    let (_, fp1) = both(&t, 1e6, "stage2-1MHz");
    assert!(MeasuredLines::of(&cycle(), &one, (&p, &fp1), 0.9, Gating::Clocked, (5, 5)).is_err());
}

fn cycle() -> Events {
    Events {
        cycles: 1,
        ..Events::default()
    }
}

#[test]
fn the_replaced_and_kept_se_are_410s_total() {
    let isa = Isa::get();
    let (eq, dec) = (equality(isa.reg_bits), port_decoder(isa, 32));
    let t = tables();
    let (_, fp) = both(&t, 10e6, "stage2-10MHz");
    let one = Bits::of(&timing(), 32, &[], 0);
    for b in [one, one.with_second_lane(&timing(), 32)] {
        let f = b.front;
        let sh = Shape::of(&b, &fp).expect("the decks' shape");
        let sp = Split::of(&b, &sh).expect("a split");
        let kept = sp.id_kept + sp.lane2_kept;
        assert_eq!(kept + sp.replaced(&b, &sh), f.id + f.ports + f.lane2);
        assert_eq!(sp.id_kept, f.id - isa.alias_pairs * eq);
        assert_eq!(sp.replaced(&b, &sh) - f.rows - f.lane2_rows, {
            let lanes = b.lanes();
            (sp.eq_lane1 + sp.eq_lane2) * eq + lanes * isa.ports() * dec
        });
        // by hand: 805 − 3·9; lane 2's 519 + 7·206 + 3·65 + 143 = 2299 − 3·9 − 12·9 − 7·51 − 7·155
        let lane2 = if b.lane2 > 0 {
            2299 - 27 - 108 - 357 - 1085
        } else {
            0
        };
        assert_eq!((sp.id_kept, sp.lane2_kept), (778, lane2));
        assert_eq!(f.lane2, if b.lane2 > 0 { 2299 } else { 0 });
    }
}

/// A real run's events and bits: the spec's examples, first barrel group.
fn run(dual: bool) -> (Events, Bits) {
    let named = examples();
    let (_, ms) = groups(&named, timing().threads).swap_remove(0);
    let nregs = ms[0].regs.len();
    let one = Bits::of(&timing(), nregs, &[40], 10);
    let bits = if dual {
        one.with_second_lane(&timing(), nregs)
    } else {
        one
    };
    let core = support::core(timing(), ms, dual);
    (
        there_and_back_on(core, 200_000).expect("equal").events,
        bits,
    )
}

#[test]
fn each_measured_line_is_its_count_times_its_raw_row() {
    let t = tables();
    let mut negative = 0;
    for dual in [false, true] {
        let (e, bits) = run(dual);
        assert_eq!(e.bundles > 0, dual);
        let (c, d) = (e.cycles as f64, f64::from(u8::from(dual)));
        let (p_ring, lanes) = if dual { ("p10", 2.0) } else { ("p5", 1.0) };
        for (hz, name, fl, vdd) in PICKS {
            let (p, fp) = both(&t, hz, name);
            let row = |u: &str, w: &str| raw(u, hz, fl, vdd, w);
            let ring = row(&format!("rf_hold_{p_ring}_ring"), "median");
            let sense = row(&format!("rf_hold_{p_ring}_sense"), "median");
            for &eta in p.etas() {
                let r = p.r;
                let med = |u: &str, n: f64| {
                    (
                        hand(row(u, "median"), eta, r.0) * n,
                        hand(row(u, "median"), eta, r.1) * n,
                    )
                };
                let wired = |u: &str, n: f64| {
                    (
                        hand(row(u, "median"), eta, r.0) * n,
                        hand(row(u, "p90"), eta, r.1) * n,
                    )
                };
                let (s, h) = (p.stage_at(eta), p.hold_at(eta));
                let l = MeasuredLedger::of(&e, &bits, (&p, &fp), eta, Gating::Clocked, Hold::All)
                    .expect("the measured ledger");
                let x = l.front;
                let at = format!("{name} η {eta} dual {dual}");
                let sel = (e.id_reads + e.wb_uncomputes + e.rf_writes) as f64;
                let reads = (e.id_reads + e.wb_uncomputes) as f64;
                let columns = 5.0 * c * lanes * 34.0 * 5.0;
                assert!(
                    close2(x.decoders, wired("dec5_31", 7.0 * c * lanes)),
                    "{at}"
                );
                assert!(close2(x.eq, wired("eq5", 3.0 * c + 15.0 * c * d)), "{at}");
                let ts = (
                    med("ts_row_sel_a31", sel),
                    med("ts_row_unsel_a31", 1085.0 * c * lanes - sel),
                );
                assert!(
                    close2(x.thread_select, (ts.0.0 + ts.1.0, ts.0.1 + ts.1.1)),
                    "{at}"
                );
                assert!(
                    close2(x.columns, med("bl_column_idle_a31", columns)),
                    "{at}"
                );
                assert!(close2(x.reads, med("bl_read_a31", 34.0 * reads)), "{at}");
                let k = columns / sense[3];
                assert!(
                    close2(
                        x.sense,
                        (hand(sense, eta, r.0) * k, hand(sense, eta, r.1) * k)
                    ),
                    "{at}"
                );
                let rb = 5.0 * c * 31.0 * 34.0;
                let delta = (
                    rb * (hand(ring, eta, r.0) - h.0),
                    rb * (hand(ring, eta, r.1) - h.1),
                );
                assert!(
                    close2(x.ring_delta, delta),
                    "{at}: {:?} {delta:?}",
                    x.ring_delta
                );
                negative += usize::from(delta.0 < 0.0) + usize::from(delta.1 < 0.0);
                assert!(close2(x.id, (s.0 * 778.0 * c, s.1 * 778.0 * c)), "{at}");
                let kept = d * 722.0 * c;
                let lane2_bits = bits.front.lane2_bits as f64 * c;
                assert!(
                    close2(
                        x.lane2,
                        (s.0 * kept + h.0 * lane2_bits, s.1 * kept + h.1 * lane2_bits)
                    ),
                    "{at}"
                );
                let base = Ledger::of(&e, &bits, &p, eta, Gating::Clocked, Hold::All);
                assert_eq!(l.base, base, "#410's ledger unchanged");
                assert!(
                    close2(x.pc_add, base.front.pc_add) && close2(x.control, base.front.control)
                );
                assert!(close2(x.lane2_proxy, base.front.lane2_proxy));
                let sum = [
                    x.id,
                    x.eq,
                    x.pc_add,
                    x.decoders,
                    x.thread_select,
                    x.columns,
                    x.reads,
                ]
                .into_iter()
                .chain([x.sense, x.ring_delta, x.control, x.lane2])
                .fold((-x.lane2_proxy.0, -x.lane2_proxy.1), |a, v| {
                    (a.0 + v.0, a.1 + v.1)
                });
                let core = base.core();
                assert!(close2(l.core(), (core.0 + sum.0, core.1 + sum.1)), "{at}");
                assert!(l.core().0.is_finite() && l.core().0 > 0.0, "{at}");
                // ideal gating: per instruction each lane decodes; live: the
                // live contexts' rings; stopped: #410's intervals
                let i = MeasuredLedger::of(&e, &bits, (&p, &fp), eta, Gating::Ideal, Hold::Live)
                    .unwrap();
                let n = (e.decodes - e.bundles + e.bundles) as f64;
                assert!(close2(i.front.decoders, wired("dec5_31", 7.0 * n)), "{at}");
                let live = e.live_contexts as f64 * 31.0 * 34.0;
                assert!(close(
                    i.front.ring_delta.0,
                    live * (hand(ring, eta, r.0) - h.0)
                ));
                let st =
                    MeasuredLedger::of(&e, &bits, (&p, &fp), eta, Gating::Clocked, Hold::Stopped)
                        .unwrap();
                let (lo, _) = st.base.stopped.expect("#410's stopped intervals");
                let held = (5 * e.cycles - lo.stops.cycles) as f64 * 31.0 * 34.0;
                assert!(close(
                    st.front.ring_delta.0,
                    held * (hand(ring, eta, r.0) - h.0)
                ));
            }
        }
    }
    println!("ring deltas below 0 (high η): {negative}");
    assert!(
        negative > 0,
        "the ring is below the held bit's price at some η"
    );
}

/// `w`'s M at every pick and η, #410 restated → #419 measured, printed;
/// both carry the set's label; #410's M as the report computes it. The
/// real PISA-T workloads (crc32's step and table, ChaCha20, single and
/// dual issue) run it in `dual.rs`'s Tier 2 test, right after their #410
/// pins are checked unchanged.
pub fn ab(w: &Workload, b: &recant_core_model::energy::Baseline, t: &Tables) -> String {
    println!(
        "A/B {}, {} contexts, lane 2 {}:",
        w.name,
        w.bits.contexts,
        w.bits.lane2 > 0
    );
    let prices: Vec<(Prices, FrontPrices)> = PICKS
        .iter()
        .map(|(hz, name, _, _)| both(t, *hz, name))
        .collect();
    let text = measured_markdown(w, b, &prices).expect("the measured report");
    assert!(
        text.contains("CALIBRATED (stage2-10MHz, sim inputs; gate closed)")
            && text.contains("UNCALIBRATED (stage2-1MHz, sim inputs; gate open)"),
        "{text}"
    );
    assert!(
        text.contains("1–3 % conservative (high)") && text.contains("[I]"),
        "{text}"
    );
    for (p, fp) in &prices {
        for &eta in p.etas() {
            let (x, y) = (
                w.restated(b, p, eta),
                measured_m(w, b, (p, fp), eta).unwrap(),
            );
            for i in 0..3 {
                assert!(y[i].0 > 0.0 && y[i].0 <= y[i].1, "{x:?} {y:?}");
            }
        }
    }
    println!("{text}");
    text
}

#[test]
fn the_assumptions_tag_every_unmeasured_item() {
    let s = measured_assumptions();
    for name in [
        "ring-hold",
        "stopped-ring",
        "sense-idle",
        "write-wordline",
        "columns",
        "logic-kept",
    ] {
        let (_, text) = MEASURED_FRONT_ASSUMPTIONS
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap();
        assert!(text.starts_with("[I]"), "{name}");
        assert!(s.contains(&format!("- `{name}`: [I]")), "{name}");
    }
    assert!(s.contains("1-3 % conservative (high)") && s.contains("median-only"));
}

#[test]
fn the_spec_examples_against_baseline_a_measured() {
    let t = tables();
    let b = recant_core_model::energy::Baseline::of(&t, "crc32").expect("Baseline A's crc32 row");
    for dual in [false, true] {
        let (e, bits) = run(dual);
        let w = Workload {
            name: "the spec's examples (first barrel group)",
            how: "one run",
            runs: 1.0,
            units: (1.0, "run"),
            events: &e,
            bits,
        };
        ab(&w, &b, &t);
    }
}
