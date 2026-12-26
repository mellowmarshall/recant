use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn phases_and_complements() {
    let t = Timing::new(0.7, 100e-12);
    let tick = t.tick();
    assert!(close(tick, 125e-12) && close(t.cycle(), 1e-9));
    for i in 0..TICKS {
        let at = |k: f64| t.hat_at(i, (i as f64 + k) * tick);
        assert!(close(at(0.0), 0.0), "{i}");
        assert!(close(at(0.4), 0.7 * 0.5), "{i} mid-rise");
        for k in [1.0, 2.0, 3.0, 3.99] {
            assert!(close(at(k), 0.7), "{i} high at {k}");
        }
        assert!(close(at(4.4), 0.35), "{i} mid-fall");
        for k in [5.0, 6.0, 7.0, 7.99] {
            assert!(close(at(k), 0.0), "{i} low at {k}");
        }
    }
    assert_eq!(cup(1), "ph5");
    assert_eq!(cup(6), "ph2");
    for k in 0..400 {
        let x = k as f64 * t.cycle() / 400.0;
        for i in 0..TICKS {
            assert!(close(t.hat_at(i, x) + t.hat_at(i + 4, x), 0.7));
        }
    }
}

#[test]
fn data_pulse_matches_fig7() {
    let t = Timing::new(0.5, 40e-12);
    let tick = t.tick();
    let v = |k: f64| t.data_hat(1, &[true, false], k * tick);
    assert!(close(v(0.0), 0.0) && close(v(0.4), 0.25));
    for k in [0.8, 1.0, 3.0, 5.0, 5.99] {
        assert!(close(v(k), 0.5), "high at {k}");
    }
    assert!(close(v(6.4), 0.25));
    for k in [6.8, 7.5, 8.0, 9.0, 15.0] {
        assert!(close(v(k), 0.0), "low at {k}");
    }
    let w = |k: f64| t.data_hat(1, &[true, true], k * tick);
    assert!(close(w(7.5), 0.0) && close(w(10.0), 0.5));
}

#[test]
fn flat_top_shape() {
    assert!(close(flat_top(PI / 2.0), 1.0));
    assert!(close(flat_top(-PI / 2.0), 0.0));
    let d = 1e-3;
    assert!((flat_top(PI / 2.0 + d) - 1.0).abs() < 1e-9);
    let t = Timing::new(0.6, 50e-12).with_shape(Shape::FlatTopSine);
    assert!(close(t.hat_at(3, t.peak(3)), 0.6));
    assert!(close(t.hat_at(3, t.peak(3) + 4.0 * t.tick()), 0.0));
    for k in 0..64 {
        let x = k as f64 * t.cycle() / 64.0;
        assert!(close(t.hat_at(2, x) + t.hat_at(6, x), 0.6));
    }
}

#[test]
fn pwl_text_and_knots() {
    assert_eq!(pwl(&[], |x| x), "PWL()");
    assert_eq!(pwl(&[0.0], |_| 0.5), "PWL(0.000000e0 5.000000000e-1)");
    let t = Timing::new(0.7, 10e-12);
    let k = t.knots(1);
    assert_eq!(k.len(), 2 * TICKS + 1);
    assert!(close(*k.last().unwrap(), t.cycle()));
    let s = sources(&t.knots(1), &|i, x| t.hat_at(i, x));
    assert_eq!(s.lines().count(), TICKS);
    assert!(s.starts_with("Vph0 ph0 0 PWL(0.000000e0 0.000000000e0 1.000000e-11 7.000000000e-1 "));
    let flat0 = Timing { flat: 0.0, ..t };
    assert_eq!(flat0.knots(2).len(), 2 * TICKS + 1);
    let sine = t.with_shape(Shape::FlatTopSine);
    assert_eq!(sine.knots(1).len(), TICKS * SINE_SAMPLES_PER_TICK + 1);
    let s = settle_knots(&[0.0, 2.5e-12, 1e-9, 2e-9]);
    assert_eq!(s.len(), 2 + 75 + 75 + 1);
    assert!(close(s[2], 2.5e-12) && close(s[3], 4.5e-12) && close(s[76], 150.5e-12));
    assert!(close(s[77], 1e-9) && close(s[152], 2e-9));
    assert!(
        settle_source(&[0.0, 2e-12])
            .starts_with("Vknots kn 0 PWL(0.000000e0 0.000000000e0 2.000000e-12 ")
    );
}

#[test]
fn per_phase_evens_give_each_rail_its_own_vector_in_its_own_reference() {
    let b = Bank::ideal(9);
    let es: [Even; TICKS] = std::array::from_fn(|p| Even {
        amp: [0.001 * (p + 1) as f64, 0.0005, 0.0],
        phase: [0.2 * p as f64, -0.3, 0.0],
    });
    let multi = Timing::new(0.7, 10e-9).with_shape(Shape::Evens(b, es));
    assert_eq!(
        multi.shape.samples_per_tick(),
        Some(HARMONIC_SAMPLES_PER_TICK)
    );
    assert_eq!(multi.shape.label(), "N=9 evens");
    for (p, &ep) in es.iter().enumerate() {
        let single = Timing::new(0.7, 10e-9).with_shape(Shape::Even(b, ep));
        for k in 0..32 {
            let x = k as f64 * multi.cycle() / 32.0;
            assert!(
                close(multi.hat_at(p, x), single.hat_at(p, x)),
                "ph {p} k {k}"
            );
        }
    }
    assert!(!close(
        multi.hat_at(0, multi.peak(0)),
        multi.hat_at(5, multi.peak(5))
    ));
}

#[test]
fn data_with_bounded_scan_matches_full_scan() {
    let t = Timing::new(0.7, 10e-9);
    let active: Vec<bool> = (0..64).map(|k| (k * 7 + 3) % 5 < 2).collect();
    let wave = |i: usize, x: f64| t.hat_at(i, x);
    for a in 1..=TICKS {
        for s in 0..200 {
            let x = (s as f64 - 10.0) * t.cycle() / 3.0;
            let fast = t.data_with(a, &active, x, &wave);
            let brute = active
                .iter()
                .enumerate()
                .filter(|(_, on)| **on)
                .map(|(c, _)| t.pulse(a, x - c as f64 * t.cycle(), &wave))
                .fold(0.0, f64::max);
            assert_eq!(fast, brute, "a={a} s={s} x={x}");
        }
    }
}
