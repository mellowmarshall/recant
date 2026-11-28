//! View 1 against the SPICE decks' clock, `recant_spice::clocks::Timing`
//! with `Shape::FlatTopSine`, and the analytic wave of
//! `recant_sim::waveform`.

use std::f64::consts::PI;

use recant_sim::waveform::flat_top;
use recant_viz::clock_view::{svg, theta, timing, waves};

use crate::expect::{self, check};
use crate::xml::parse;

#[test]
fn every_clock_sample_is_the_spice_clock_bit_for_bit() {
    assert_eq!(timing(), expect::spice_clock());
    for n in [16, 64, 100] {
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
fn the_samples_are_the_analytic_flat_top_at_the_spice_angle() {
    // recant_sim's wave at the angle Timing::hat_at takes, and that
    // angle against the SPICE clock's own origin: phase i peaks at
    // Timing::peak(i) and is 0 half a cycle later.
    let t = timing();
    let w = waves(64);
    for (i, phase) in w.values.iter().enumerate() {
        for (j, v) in phase.iter().enumerate() {
            let time = j as f64 * t.cycle() / 64.0;
            assert_eq!(v.to_bits(), flat_top(theta(&t, i, time)).to_bits());
        }
        assert!((theta(&t, i, t.peak(i)) - PI / 2.0).abs() < 1e-12);
        assert!((t.hat_at(i, t.peak(i)) - 1.0).abs() < 1e-12);
        assert!(t.hat_at(i, t.peak(i) + t.cycle() / 2.0).abs() < 1e-12);
    }
}

#[test]
fn phase_zero_peaks_at_the_plateau_centre_and_the_phases_are_a_tick_apart() {
    let t = timing();
    // (ramp + 4·tick) / 2 with flat = ramp / 4: 2.4 ticks.
    assert!((t.peak(0) / t.tick() - 2.4).abs() < 1e-12);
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
    let text = parse(&svg(&w)).unwrap().all_text();
    assert!(text.contains("φ0 peaks at tick 2.4"), "{text}");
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
