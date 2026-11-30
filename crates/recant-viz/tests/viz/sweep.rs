//! View 4 against the engine's ledger at every stage-2 pick and Baseline
//! A at its own clock, each value made here from the sources.

use recant_engine::baseline;
use recant_engine::cases::{self, Case};
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::prices::{Prices, Tables};
use recant_viz::energy_view::{Comparison, comparison};
use recant_viz::sweep_view::{Sweep, svg, sweep};

use crate::expect::{self, Expect, check};
use crate::xml::{El, parse};

/// View 4 for `kernel` against Baseline A `workload`: Baseline A's energy,
/// and the ledger's Clocked and Gated ends at each pick of `prices`.
pub fn expect(cases: &[Case], prices: &[Prices], kernel: &str, workload: &str) -> Expect {
    let c = cases.iter().find(|c| c.name == kernel).unwrap();
    let b = baseline::rows_for(kernel)
        .unwrap()
        .into_iter()
        .find(|b| b.workload == workload)
        .unwrap();
    let mut e = Expect::new();
    e.insert(("baseline_a".into(), 0), b.energy);
    let eng = &c.run.engine;
    let (k, sh) = (eng.counters(), Shape::of(eng.array().config()));
    for (j, p) in prices.iter().enumerate() {
        let cl = Ledger::of(k, &sh, p, expect::eta(p), Mode::Clocked).total();
        let ga = Ledger::of(k, &sh, p, expect::eta(p), Mode::Gated).total();
        for (s, v) in [
            ("clocked_low", cl.0),
            ("clocked_high", cl.1),
            ("gated_low", ga.0),
            ("gated_high", ga.1),
        ] {
            e.insert((s.into(), j), v);
        }
    }
    e
}

/// Every datum's `data-hz` is its pick's clock, or Baseline A's.
fn check_hz(root: &El, prices: &[Prices], baseline_hz: f64) {
    let mut all = Vec::new();
    root.walk(None, &mut all);
    let mut n = 0;
    for (el, _) in all {
        let Some(hz) = el.attr("data-hz") else {
            continue;
        };
        let hz: f64 = hz.parse().unwrap();
        let want = match el.attr("data-series").unwrap() {
            "baseline_a" => baseline_hz,
            _ => prices[el.attr("data-index").unwrap().parse::<usize>().unwrap()].hz,
        };
        assert_eq!(hz.to_bits(), want.to_bits());
        n += 1;
    }
    assert_eq!(n, 1 + 4 * prices.len());
}

fn real() -> (Vec<Case>, Vec<Prices>, Vec<Comparison>, Sweep) {
    let cs = cases::all().unwrap();
    let prices = Prices::all(&Tables::committed().unwrap()).unwrap();
    let energy: Vec<Comparison> = prices.iter().map(|p| comparison(&cs, p).unwrap()).collect();
    let s = sweep(&energy, &prices).unwrap();
    (cs, prices, energy, s)
}

#[test]
fn every_sweep_datum_is_the_ledger_or_baseline_a_at_its_clock() {
    let (cs, prices, _, s) = real();
    assert!(prices.len() >= 2);
    assert_eq!(s.points.len(), prices.len());
    // CRC-32 twice (crc32, crc32_table), ChaCha20, the FIR, the FFT.
    assert_eq!(s.tracks.len(), 5);
    for (i, t) in s.tracks.iter().enumerate() {
        let root = parse(&svg(&s, i).unwrap()).unwrap();
        assert_eq!(root.attr("data-view"), Some("sweep"));
        assert_eq!(root.attr("data-kernel"), Some(t.kernel));
        assert_eq!(root.attr("data-workload"), Some(t.workload));
        let want = expect(&cs, &prices, t.kernel, t.workload);
        assert_eq!(want.len(), 1 + 4 * prices.len());
        check(&root, &want);
        let b = baseline::rows_for(t.kernel).unwrap();
        let b = b.iter().find(|b| b.workload == t.workload).unwrap();
        // Baseline A is the gated PicoRV32 at its measured 500 MHz.
        assert_eq!(b.hz, 500e6);
        check_hz(&root, &prices, b.hz);
    }
}

#[test]
fn the_mixed_sweep_is_labelled_uncalibrated_with_every_set_label() {
    // stage2-10MHz is CALIBRATED, stage2-1MHz is not: the figure, of both,
    // says UNCALIBRATED and carries each set's own label.
    let (_, prices, _, s) = real();
    assert_eq!(s.word(), "UNCALIBRATED");
    for i in 0..s.tracks.len() {
        let text = svg(&s, i).unwrap();
        let root = parse(&text).unwrap();
        assert_eq!(root.attr("data-calibration"), Some("UNCALIBRATED"));
        assert!(root.find("title")[0].text.contains("UNCALIBRATED"));
        let banner = root
            .find("g")
            .into_iter()
            .find(|g| g.attr("class") == Some("banner"))
            .expect("no banner");
        assert_eq!(banner.attr("data-calibration"), Some("UNCALIBRATED"));
        let words = banner.all_text();
        assert!(words.contains("⚠ UNCALIBRATED"), "{words}");
        for p in &prices {
            assert!(words.contains(&p.label()), "{words}");
            assert!(words.contains(&format!("{} MHz", p.hz / 1e6)), "{words}");
        }
        let all = root.all_text();
        assert!(all.contains("clock (MHz, log scale)"));
        assert!(
            all.contains("No Baseline A row, not compared: ChaCha20 quarter round, INT8 GEMM tile")
        );
        assert_eq!(text, svg(&real().3, i).unwrap());
    }
}

#[test]
fn a_broken_sweep_is_refused_not_drawn() {
    let (_, prices, energy, s) = real();
    assert!(s.check().is_ok());
    assert!(svg(&s, s.tracks.len()).is_err());
    let mut nan = s.clone();
    nan.tracks[1].gated[0].1 = f64::NAN;
    assert!(svg(&nan, 0).is_err());
    let mut zero = s.clone();
    zero.tracks[0].baseline_j = 0.0;
    assert!(svg(&zero, 0).is_err());
    let mut inf = s.clone();
    inf.points[1].hz = f64::INFINITY;
    assert!(svg(&inf, 0).is_err());
    let mut short = s.clone();
    short.tracks[2].clocked.pop();
    assert!(svg(&short, 2).is_err());
    let mut empty = s.clone();
    empty.points.clear();
    assert!(svg(&empty, 0).is_err());
    assert!(sweep(&[], &[]).is_err());
    assert!(sweep(&energy[..1], &prices).is_err());
    let mut swapped = prices.clone();
    swapped.reverse();
    assert!(sweep(&energy, &swapped).is_err());
    let mut neg = energy.clone();
    neg[0].rows[3].clocked.0 = -1e-9;
    assert!(sweep(&neg, &prices).is_err());
    // Later comparison's Baseline A mismatch (NaN or shifted) must be refused.
    let mut bad_base_nan = energy.clone();
    bad_base_nan[1].rows[0].baseline_j = f64::NAN;
    assert!(sweep(&bad_base_nan, &prices).is_err());
    let mut bad_base_2x = energy.clone();
    bad_base_2x[1].rows[0].baseline_j *= 2.0;
    assert!(sweep(&bad_base_2x, &prices).is_err());
    // Reversed Clocked and Gated ranges (low > high) must be refused.
    let mut rev_clocked = s.clone();
    let (lo, hi) = rev_clocked.tracks[0].clocked[0];
    assert!(lo < hi);
    rev_clocked.tracks[0].clocked[0] = (hi, lo);
    assert!(svg(&rev_clocked, 0).is_err());
    let mut rev_gated = s.clone();
    let (lo, hi) = rev_gated.tracks[0].gated[0];
    assert!(lo < hi);
    rev_gated.tracks[0].gated[0] = (hi, lo);
    assert!(svg(&rev_gated, 0).is_err());
    // Energy overflowing to +inf when scaled to nJ must be refused.
    let mut huge = s.clone();
    huge.tracks[0].clocked[0].1 = f64::MAX;
    assert!(svg(&huge, 0).is_err());
}

#[test]
fn specials_in_a_sweep_are_escaped() {
    let (_, _, _, mut s) = real();
    let raw = "<CRC & \"x\" 'y'>";
    s.tracks[0].kernel = raw;
    s.points[0].label = raw.to_string();
    let text = svg(&s, 0).unwrap();
    assert!(!text.contains(raw));
    let root = parse(&text).unwrap();
    assert_eq!(root.attr("data-kernel"), Some(raw));
    assert!(root.all_text().contains(raw));
}
