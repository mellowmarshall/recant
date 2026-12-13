//! The energy ledger on the report's real kernels and the committed
//! tables: the prices are `recant_energy::calibrate`'s own composition
//! read with `Table::one`, the counters are the static schedule's, the
//! lines sum to the totals and equal the counters times the prices, and
//! η* is where the figure meets Baseline A.

use recant_energy::calibrate::{PICKS, TYPICAL, pick, stage2};
use recant_energy::{Breakeven, WORD_BITS};
use recant_engine::cases;
use recant_engine::counters::Activity;
use recant_engine::ledger::{self, Ledger, Mode, Shape, issued_se};
use recant_engine::prices::{Prices, Tables};
use recant_engine::stages::{LINK_SE, PORT_SE, pe_cycle_se};
use recant_engine::{report, report_energy};
use recant_sim::presets::ASAP7;
use recant_spice::tank_schema::ADDER_SE;

fn prices() -> Vec<Prices> {
    Prices::all(&Tables::committed().expect("tables")).expect("prices")
}

#[test]
fn prices_are_the_stage2_composition() {
    let t = Tables::committed().expect("tables");
    for (p, (hz, name, _)) in prices().iter().zip(PICKS) {
        let i = t.inputs();
        let c = pick(&i, hz, TYPICAL).expect("pick");
        let set =
            recant_energy::parse(&stage2(&i, hz, TYPICAL, name).expect("set")).expect("parse");
        assert_eq!(p.params, set, "{name}");
        assert_eq!(p.etas(), &set.eta.0[..]);
        assert_eq!(p.r, c.r);
        let n = ADDER_SE as f64;
        assert_eq!(p.se.own, (c.e_dp.0 / n, c.e_dp.1 / n));
        assert_eq!(p.se.dlv, (c.dlv_dp.0 / n, c.dlv_dp.1 / n));
        assert_eq!(p.hold.own, (c.hold_bit, c.hold_bit));
        let h = format!("{hz}");
        let key = |unit, wire| {
            [
                ("unit", unit),
                ("clock_hz", h.as_str()),
                ("wire", wire),
                ("corner", "TT"),
                ("temp_c", "25"),
            ]
        };
        let rf = t.datapath.one(&key("rf", "median")).expect("rf row");
        assert_eq!(p.hold.dlv.0, rf.num("clocks_delivered_j").unwrap());
        // the high end is the p90 row itself, never the median in its place
        let p90 = t.datapath.one(&key("prefix", "p90")).expect("p90 row");
        let med = t
            .datapath
            .one(&key("prefix", "median"))
            .expect("median row");
        let per = |r: &recant_energy::measured::Row| {
            (r.num("own_j").unwrap() + r.num("copies_j").unwrap()) / r.num("stages").unwrap()
        };
        assert!((p.se.own.0 / per(&med) - 1.0).abs() < 1e-12);
        assert!((p.se.own.1 / per(&p90) - 1.0).abs() < 1e-12);
        assert_eq!(p.label(), crate::want_label(&p.name));
        let dec = t.front.one(&key("dec5_31", "p90")).expect("dec5_31 p90");
        let dec_own = dec.num("own_j").unwrap() + dec.num("copies_j").unwrap();
        assert_eq!(p.dec.own.1, dec_own);
    }
}

#[test]
fn counters_are_the_static_schedule() {
    for c in cases::all().expect("cases") {
        let k = c.run.engine.counters();
        let cfg = c.run.engine.array().config();
        let ran = Activity {
            latch_word_cycles: 0,
            ..k.forward.clone()
        };
        assert_eq!(ran, Activity::of_schedule(cfg), "{}", c.name);
        assert_eq!(k.cycles, cfg.cycles(), "{}", c.name);
        let image = recant_engine::image::to_image(cfg).len() as u64;
        assert_eq!(k.config_words, image, "{}", c.name);
    }
}

#[test]
fn lines_sum_to_the_total_and_price_the_counters() {
    for c in cases::all().expect("cases") {
        let k = c.run.engine.counters();
        let s = Shape::of(c.run.engine.array().config());
        for p in prices() {
            for &eta in p.etas() {
                for mode in Mode::ALL {
                    let l = Ledger::of(k, &s, &p, eta, mode);
                    let (mut lo, mut hi) = (0.0, 0.0);
                    for x in &l.lines {
                        lo += x.own.0 + x.loss.0;
                        hi += x.own.1 + x.loss.1;
                    }
                    assert_eq!(l.total(), (lo, hi), "{} {} {eta}", c.name, p.name);
                    assert!(lo > 0.0 && lo <= hi, "{} {}", c.name, p.name);
                    let (f, d) = l.split();
                    let back = (f.0 + (1.0 - eta) * d.0, f.1 + (1.0 - eta) * d.1);
                    assert!((back.0 / lo - 1.0).abs() < 1e-12 && (back.1 / hi - 1.0).abs() < 1e-12);
                }
                // Clocked: every unit, register and latch every cycle
                let at = p.at_eta(p.se, eta);
                let hold = p.at_eta(p.hold, eta);
                let n = k.cycles as f64;
                let bits = ((s.regs() + s.link_latches) * WORD_BITS) as f64;
                let want = n * ((s.pes * pe_cycle_se()) as f64 * at.0 + bits * hold.0);
                let got = Ledger::of(k, &s, &p, eta, Mode::Clocked).total().0;
                assert!((got / want - 1.0).abs() < 1e-12, "{}: {got} {want}", c.name);
                // Gated issues fewer stages than Clocked clocks
                assert!(issued_se(&k.forward) < k.cycles * s.pes * pe_cycle_se());
            }
        }
    }
}

#[test]
fn eta_star_is_where_the_clocked_figure_meets_baseline_a() {
    let mut met = 0;
    for c in cases::all().expect("cases") {
        let k = c.run.engine.counters();
        let s = Shape::of(c.run.engine.array().config());
        for b in recant_engine::baseline::rows_for(c.name).expect("rows") {
            for p in prices() {
                let star = ledger::eta_star(k, &s, &p, Mode::Clocked, b.energy);
                for (i, x) in star.iter().enumerate() {
                    if let Breakeven::At(eta) = *x {
                        let t = Ledger::of(k, &s, &p, eta, Mode::Clocked).total();
                        let e = if i == 0 { t.0 } else { t.1 };
                        assert!(
                            (e / b.energy - 1.0).abs() < 1e-9,
                            "{} {}",
                            c.name,
                            b.workload
                        );
                        met += 1;
                    }
                }
            }
        }
    }
    assert!(met > 0, "some kernel breaks even inside (0, 1)");
}

#[test]
fn only_kernels_with_baseline_a_work_are_compared() {
    let names: Vec<(&str, Vec<&str>)> = cases::all()
        .expect("cases")
        .iter()
        .map(|c| {
            let rows = recant_engine::baseline::rows_for(c.name).expect("rows");
            (c.name, rows.iter().map(|b| b.workload).collect())
        })
        .collect();
    let of = |n: &str| names.iter().find(|x| x.0 == n).expect("kernel").1.clone();
    assert_eq!(of("CRC-32"), ["crc32", "crc32_table"]);
    assert_eq!(of("ChaCha20"), ["chacha20"]);
    assert_eq!(of("Q15 FIR"), ["fir"]);
    assert_eq!(of("Q15 FFT"), ["fft"]);
    assert_eq!(of("INT8 GEMM tile"), ["qgemm"], "the same tile, never qcnn");
    assert!(of("ChaCha20 quarter round").is_empty());
    let table = recant_engine::baseline::rows_for("CRC-32").expect("rows");
    assert!((table[1].energy * 1e9 - 9.841).abs() < 1e-9);
}

#[test]
fn eta_star_is_where_the_gated_figure_meets_baseline_a() {
    let mut met = Vec::new();
    for c in cases::all().expect("cases") {
        let k = c.run.engine.counters();
        let s = Shape::of(c.run.engine.array().config());
        for b in recant_engine::baseline::rows_for(c.name).expect("rows") {
            for p in prices() {
                let star = ledger::eta_star(k, &s, &p, Mode::Gated, b.energy);
                for (i, x) in star.iter().enumerate() {
                    if let Breakeven::At(eta) = *x {
                        let t = Ledger::of(k, &s, &p, eta, Mode::Gated).total();
                        let e = if i == 0 { t.0 } else { t.1 };
                        assert!(
                            (e / b.energy - 1.0).abs() < 1e-9,
                            "{} {} {} end {i}: {e} against {}",
                            c.name,
                            b.workload,
                            p.name,
                            b.energy
                        );
                        met.push((b.workload, p.name.clone()));
                    }
                }
            }
        }
    }
    for want in ["crc32", "crc32_table", "fft"] {
        assert!(
            met.iter().any(|(w, n)| *w == want && n.contains("10MHz")),
            "{want} breaks even inside (0, 1) at 10 MHz: {met:?}"
        );
    }
}

#[test]
fn a_stop_that_never_pays_back_is_never_taken() {
    assert_eq!(ledger::breakeven(1.0, 0.0), f64::INFINITY);
    assert_eq!(ledger::breakeven(1.0, -1.0), f64::INFINITY);
    assert_eq!(ledger::breakeven(1.0, 0.5), 2.0);
    let c = cases::all().expect("cases").remove(0);
    let k = c.run.engine.counters();
    let s = Shape::of(c.run.engine.array().config());
    assert!(s.null_regs > 0, "{} has NullZero registers", c.name);
    for mut p in prices() {
        let eta = p.etas()[0];
        let price = p.at_eta(p.hold, eta);
        p.restart.stopped = price.0.max(price.1) * 2.0;
        let l = Ledger::of(k, &s, &p, eta, Mode::Gated);
        let be = l.breakeven.expect("gated");
        assert_eq!(be, (f64::INFINITY, f64::INFINITY), "{}", p.name);
        let held = l.lines.iter().find(|x| x.name == "NullZero registers held");
        let held = held.expect("line");
        assert!(held.own.0 > 0.0 && held.own.1 > 0.0, "{}", p.name);
        for x in l
            .lines
            .iter()
            .filter(|x| x.name.starts_with("NullZero stop"))
        {
            assert_eq!(x.own, (0.0, 0.0), "{}", p.name);
        }
        let stopped = l
            .lines
            .iter()
            .find(|x| x.name.starts_with("NullZero registers stopped"));
        assert_eq!(stopped.expect("line").own, (0.0, 0.0), "{}", p.name);
        assert_eq!(report_energy::breakeven_text(be), "never..never");
    }
    assert_eq!(report_energy::breakeven_text((31.62, 29.5)), "31.6..29.5");
}

#[test]
fn retention_section_counts_cycles_at_stage2_picks() {
    let md = report::render().expect("render");
    assert!(!md.contains("measured ramp"));
    assert!(!md.contains("9.4 cycles"));
    let node = ASAP7.park_node_f.expect("park node");
    let leak = ASAP7.inverter_off_a.expect("inverter off");
    let t = 0.1 * ASAP7.vdd_nominal_v * node / leak;
    assert!(md.contains(&format!(
        "| Time to a 10% droop from leakage | {:.1} ns |",
        t * 1e9
    )));
    for p in prices() {
        let cycles = t * p.hz;
        assert!(cycles < 1.0, "{}: {cycles}", p.name);
        let row = format!(
            "| … in `{}` cycles ({:.0} ns cycle) | {:.3} cycles |",
            p.name,
            1e9 / p.hz,
            cycles
        );
        assert!(md.contains(&row), "missing row: {row}");
    }
}

#[test]
fn assumptions_text_matches_stage_constants() {
    let assumptions = ledger::assumptions();
    let (_, pe_units) = assumptions
        .iter()
        .find(|(name, _)| *name == "pe-units")
        .expect("pe-units assumption");
    let move_se = LINK_SE.max(PORT_SE);
    assert!(
        pe_units.contains(&format!("(adder one measured pass, {ADDER_SE} SE;")),
        "pe-units assumption drifted from ADDER_SE ({ADDER_SE}): {pe_units}"
    );
    assert!(
        pe_units.contains(&format!("a move unit of {move_se} SE)")),
        "pe-units assumption drifted from move unit SE ({move_se}): {pe_units}"
    );
}
