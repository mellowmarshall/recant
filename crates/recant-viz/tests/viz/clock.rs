//! View 1 against `recant_sim::waveform::flat_top`.

use recant_viz::clock_view::{svg, waves};

use crate::expect::{self, check};
use crate::xml::parse;

#[test]
fn every_clock_sample_is_flat_top_at_its_phase() {
    for n in [16, 64] {
        let text = svg(&waves(n));
        let root = parse(&text).unwrap();
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("data-view"), Some("clock"));
        assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
        let want = expect::clock(n);
        assert_eq!(want.len(), 8 * (n + 1));
        check(&root, &want);
    }
}

#[test]
fn the_phases_are_one_tick_apart_and_span_the_swing() {
    let w = waves(64);
    assert_eq!(w.values.len(), 8);
    for (i, phase) in w.values.iter().enumerate() {
        // Phase i at sample j is phase 0 eight samples (one tick) earlier.
        for j in 8 * i..=64 {
            assert!((phase[j] - w.values[0][j - 8 * i]).abs() < 1e-12);
        }
        let hi = phase.iter().copied().fold(f64::MIN, f64::max);
        let lo = phase.iter().copied().fold(f64::MAX, f64::min);
        assert!(hi > 0.999 && hi <= 1.0 + 1e-12, "phase {i} peak {hi}");
        assert!((-1e-12..1e-3).contains(&lo), "phase {i} floor {lo}");
    }
}

#[test]
fn the_clock_view_has_axes_legend_and_is_deterministic() {
    let a = svg(&waves(64));
    assert_eq!(a, svg(&waves(64)));
    let root = parse(&a).unwrap();
    assert_eq!(
        root.find("title")[0].text,
        "8-phase power clock (flat-top wave)"
    );
    let text = root.all_text();
    for s in [
        "V / Vdd",
        "time (ticks of one clock cycle)",
        "φ0",
        "φ7",
        "1.0",
    ] {
        assert!(text.contains(s), "no {s}");
    }
    assert_eq!(root.find("polyline").len(), 8);
}
