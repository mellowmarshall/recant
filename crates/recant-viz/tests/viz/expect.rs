//! The values each view must carry, made here from the real sources, and
//! the check that a parsed SVG carries exactly those, bit for bit.

use std::collections::BTreeMap;

use recant_engine::baseline;
use recant_engine::cases::Case;
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::prices::Prices;
use recant_engine::tank_trace::Trace;
use recant_spice::clocks::{self, Timing};

use crate::xml::El;

/// A datum's key: its series and index.
pub type Key = (String, usize);

/// The values a view must carry.
pub type Expect = BTreeMap<Key, f64>;

/// Every datum under `svg` (elements with `data-source`): key → source
/// text. Panics on a datum without a series or index, or a repeated key.
pub fn data(svg: &El) -> BTreeMap<Key, String> {
    let mut all = Vec::new();
    svg.walk(None, &mut all);
    let mut out = BTreeMap::new();
    for (e, _) in all {
        let Some(src) = e.attr("data-source") else {
            continue;
        };
        let series = e.attr("data-series").expect("a datum without data-series");
        let index: usize = e
            .attr("data-index")
            .expect("a datum without data-index")
            .parse()
            .expect("data-index not a count");
        let prev = out.insert((series.to_string(), index), src.to_string());
        assert!(prev.is_none(), "repeated datum {series} {index}");
    }
    out
}

/// `svg` carries exactly the keys of `want`, each with the same bits.
pub fn check(svg: &El, want: &Expect) {
    let got = data(svg);
    let (gk, wk): (Vec<&Key>, Vec<&Key>) = (got.keys().collect(), want.keys().collect());
    assert_eq!(gk, wk, "the data keys differ");
    for (k, src) in &got {
        let v: f64 = src
            .parse()
            .unwrap_or_else(|_| panic!("{k:?}: {src} not a number"));
        assert_eq!(
            v.to_bits(),
            want[k].to_bits(),
            "{k:?}: {src} is not {}",
            want[k]
        );
    }
}

/// The SPICE decks' flat-top clock (`recant_spice::clocks`) at 1 V.
pub fn spice_clock() -> Timing {
    Timing::new(1.0, 1.0).with_shape(clocks::Shape::FlatTopSine)
}

/// View 1: phase `i` at sample `j` of `n` is the SPICE clock
/// `Timing::hat_at(i, j·cycle/n) / vdd`.
pub fn clock(n: usize) -> Expect {
    let t = spice_clock();
    let mut e = Expect::new();
    for i in 0..8 {
        for j in 0..=n {
            let time = j as f64 * t.cycle() / n as f64;
            e.insert((format!("phase {i}"), j), t.hat_at(i, time) / t.vdd);
        }
    }
    e
}

/// View 2: the first `window` cycles of `t`, and its whole-run figures.
pub fn tank(t: &Trace, window: usize) -> Expect {
    let mut e = Expect::new();
    for (c, r) in t.rows.iter().take(window).enumerate() {
        for (p, v) in r.op_stages.iter().enumerate() {
            e.insert((format!("phase {p}"), c), *v);
        }
        e.insert(("data_f".into(), c), r.data_f);
        e.insert(("ballast_f".into(), c), r.ballast_f);
    }
    e.insert(("hold_stages".into(), 0), t.rows[0].hold_stages as f64);
    e.insert(("peak_f".into(), 0), t.peak_f());
    e.insert(("mean_f".into(), 0), t.mean_f());
    e
}

/// The η of View 3 at `p`: the set's middle point.
pub fn eta(p: &Prices) -> f64 {
    p.etas()[p.etas().len() / 2]
}

/// View 3 at `p`: each kernel against each of its Baseline A rows, in
/// case order.
pub fn energy(cases: &[Case], p: &Prices) -> Expect {
    let mut e = Expect::new();
    let mut i = 0;
    for c in cases {
        let eng = &c.run.engine;
        let (k, sh) = (eng.counters(), Shape::of(eng.array().config()));
        let cl = Ledger::of(k, &sh, p, eta(p), Mode::Clocked).total();
        let ga = Ledger::of(k, &sh, p, eta(p), Mode::Gated).total();
        for b in baseline::rows_for(c.name).unwrap() {
            for (s, v) in [
                ("baseline_a", b.energy),
                ("clocked_low", cl.0),
                ("clocked_high", cl.1),
                ("gated_low", ga.0),
                ("gated_high", ga.1),
            ] {
                e.insert((s.into(), i), v);
            }
            i += 1;
        }
    }
    e
}
