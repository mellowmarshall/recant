use super::*;

const RING: Loop = Loop {
    radius: 1.5e-3,
    z: 0.,
    wire: 37.5e-6,
};
const UNIT: Z = Z { re: 1., im: 0. };
const SINGLE: Field<'static> = Field {
    rings: &[RING],
    currents: &[UNIT],
};

fn relative(value: f64, expected: f64, tolerance: f64) {
    assert!(
        (value / expected - 1.).abs() < tolerance,
        "{value:e} vs {expected:e}"
    );
}

fn load_model(h: f64, t: f64, f: f64, temp: f64, model: PlaneModel) -> Loading {
    ReferencePlane::SolidCopper {
        height_m: h,
        thickness_m: t,
    }
    .loading_with_model(SINGLE.rings, SINGLE.currents, f, temp, model)
    .unwrap()
}

fn load(h: f64, t: f64, f: f64, temp: f64) -> Loading {
    load_model(h, t, f, temp, PlaneModel::Leontovich)
}

fn load_dd(h: f64, t: f64, f: f64, temp: f64) -> Loading {
    load_model(h, t, f, temp, PlaneModel::DoddDeeds)
}

#[test]
fn maxwell_at_half_parameter_and_skin_limits() {
    let r = RING.radius;
    let k = 1.854_074_677_301_371_9;
    let e = 1.350_643_881_047_675_5;
    let maxwell = MU0 * r * (1.5 * k - 2. * e) / 0.5_f64.sqrt();
    relative(SINGLE.image(r), maxwell, 2e-14);
    let delta = skin_depth(100e6, 25.).unwrap();
    let thick = load(r - 0.5 * delta, 25. * delta, 100e6, 25.);
    relative(thick.image_h, maxwell, 2e-14);
    let cold = load(r, 25. * delta, 100e6, 25.);
    let hot = load(r, 25. * delta, 100e6, 85.);
    assert!(hot.loss_ohm > cold.loss_ohm && hot.image_h < cold.image_h);
    relative(
        load(r, 25. * delta, 400e6, 25.).loss_ohm,
        2. * cold.loss_ohm,
        1e-12,
    );
    let thin = 0.01 * delta;
    let sheet = load(2. * r, thin, 100e6, 25.);
    relative(
        sheet.loss_ohm,
        SINGLE.integral(2. * r).unwrap() / (sigma(25.) * thin),
        1e-8,
    );
    relative(surface(thin, 100e6, 25.).unwrap().1, thin / 3., 1e-8);
    let mut last = 0.;
    for h in [1.6e-3, 500e-6, 250e-6, 100e-6] {
        let loss = load(h, 35e-6, 500e6, 25.).loss_ohm;
        assert!(loss > last);
        last = loss;
    }
    let far = |h| load(h, 35e-6, 500e6, 25.).loss_ohm;
    relative(far(0.125) / far(0.25), 16., 0.001);
}

#[test]
fn screening_limit_uses_complex_impedance_at_winding_temperature() {
    let f = 10e6;
    let limit = skin_depth(f, 25.).unwrap() / (0.15 * 2_f64.sqrt());
    let test_leo = |height_m, thickness_m, f, temp| {
        ReferencePlane::SolidCopper {
            height_m,
            thickness_m,
        }
        .loading_with_model(
            SINGLE.rings,
            SINGLE.currents,
            f,
            temp,
            PlaneModel::Leontovich,
        )
        .map(|_| ())
    };
    let test_dd = |height_m, thickness_m, f, temp| {
        ReferencePlane::SolidCopper {
            height_m,
            thickness_m,
        }
        .loading_with_model(
            SINGLE.rings,
            SINGLE.currents,
            f,
            temp,
            PlaneModel::DoddDeeds,
        )
    };
    let rejected = Err("reference plane outside strong-screening Leontovich regime");
    assert_eq!(test_leo(limit * 1.000001, 500e-6, f, 25.), Ok(()));
    assert_eq!(test_leo(limit * 0.999999, 500e-6, f, 25.), rejected);
    assert_eq!(test_leo(limit * 1.000001, 500e-6, f, 85.), rejected);
    assert_eq!(
        test_leo(
            RING.radius,
            0.01 * skin_depth(100e6, 25.).unwrap(),
            100e6,
            25.
        ),
        rejected
    );
    for (thickness, freq) in [(10e-9, f), (1e-6, f), (35e-6, 500e3), (35e-6, 1e6)] {
        assert_eq!(test_leo(250e-6, thickness, freq, 25.), rejected);
        let dd = test_dd(250e-6, thickness, freq, 25.).unwrap();
        assert!(positive(dd.image_h) && positive(dd.loss_ohm));
    }
    let hot = test_dd(limit * 1.000001, 500e-6, f, 85.).unwrap();
    let cold = test_dd(limit * 1.000001, 500e-6, f, 25.).unwrap();
    assert!(hot.loss_ohm > cold.loss_ohm && hot.image_h < cold.image_h);
}

#[test]
fn weak_image_retains_dipole_limits() {
    let ring = Loop {
        radius: 10e-6,
        z: 0.,
        wire: 0.5e-6,
    };
    let field = Field {
        rings: &[ring],
        currents: &[UNIT],
    };
    for h in [0.25_f64, 1.] {
        let dipole = MU0 * PI * ring.radius.powi(4) / (16. * h.powi(3));
        relative(field.image(h), dipole, 1e-8);
        relative(field.integral(h).unwrap(), 3. * dipole / (MU0 * h), 1e-8);
    }
}

#[test]
fn surface_power_matches_image_derivative_including_cross_terms() {
    let rings = [
        RING,
        Loop {
            radius: 1.26e-3,
            z: 0.12e-3,
            ..RING
        },
        Loop {
            radius: 0.98e-3,
            ..RING
        },
    ];
    let currents = [UNIT, Z { re: 0.7, im: 0.4 }, Z { re: 0.3, im: -0.4 }];
    let field = Field {
        rings: &rings,
        currents: &currents,
    };
    for h in [40e-6, 100e-6, 250e-6, 500e-6, 1.6e-3, 0.01] {
        let step = 0.0001 * h;
        let derivative = (field.image(h - step) - field.image(h + step)) / (2. * step);
        relative(field.integral(h).unwrap(), derivative / MU0, 1e-6);
    }
}

fn bessel_j1(x: f64) -> f64 {
    (0..256)
        .map(|i| {
            let c = (TAU * i as f64 / 256.).cos();
            c * (x * c).sin()
        })
        .sum::<f64>()
        / 256.
}

fn slab_reflection(u: f64, s: f64, t: f64) -> (f64, f64) {
    let a = ((u.powi(2).hypot(s) + u.powi(2)) * 0.5).sqrt();
    let b = s / (2. * a);
    let x = 2. * a * t;
    let y = 2. * b * t;
    let den = x.cosh() - y.cos();
    let real = 2. * u * (u + (a * x.sinh() + b * y.sin()) / den);
    let imag = s + 2. * u * (b * x.sinh() - a * y.sin()) / den;
    let scale = s / (real * real + imag * imag);
    (scale * imag, scale * real)
}

#[test]
fn finite_slab_complex_reflection_checks_both_impedance_components() {
    let r = RING.radius;
    let h = 250e-6;
    let f = 500e6;
    let omega = TAU * f;
    let s = omega * MU0 * sigma(25.) * r.powi(2);
    let delta = skin_depth(f, 25.).unwrap();
    let samples = 4096;
    let step = 120. / samples as f64;
    let spectrum = (0..samples)
        .map(|i| {
            let u = (i as f64 + 0.5) * step;
            let weight = PI * MU0 * r * bessel_j1(u).powi(2) * (-2. * u * h / r).exp() * step;
            (u, weight)
        })
        .collect::<Vec<_>>();
    relative(spectrum.iter().map(|(_, w)| w).sum(), SINGLE.image(h), 1e-7);
    for t in [0.1 * delta, delta, 35e-6] {
        let mut m = 0.;
        let mut loss = 0.;
        for &(u, weight) in &spectrum {
            let (real, imag) = slab_reflection(u, s, t / r);
            m += weight * real;
            loss += omega * weight * imag;
        }
        let plane = load(h, t, f, 25.);
        relative(plane.image_h, m, 0.003);
        relative(plane.loss_ohm, loss, 0.02);
        let exact = load_dd(h, t, f, 25.);
        relative(exact.image_h, m, 1e-6);
        relative(exact.loss_ohm, loss, 1e-6);
    }
}

#[test]
fn bessel_j1_accuracy_across_regimes() {
    let reference = [
        (0.0, 0.0),
        (0.5, 0.242_268_457_674_873_9),
        (1.0, 0.440_050_585_744_933_55),
        (3.831_705_970_207_512_5, 0.0),
        (4.0, -0.066_043_328_023_549_14),
        (10.0, 0.043_472_746_168_861_44),
        (25.0, -0.125_350_249_580_289_9),
        (25.5, -0.062_048_536_491_484_105),
        (100.0, -0.077_145_352_014_112_16),
        (1000.0, 0.004_728_311_907_089_524),
    ];
    for (x, expected) in reference {
        let got = dodd_deeds::bessel_j1(x);
        assert!(
            (got - expected).abs() < 1e-13,
            "J1({x})={got:.16e} vs {expected:.16e}"
        );
        assert_eq!(dodd_deeds::bessel_j1(-x), -got);
    }
    for x in [0.25, 2.5, 6.0, 15.0, 24.9] {
        let got = dodd_deeds::bessel_j1(x);
        let quad = bessel_j1(x);
        assert!((got - quad).abs() < 1e-13, "J1({x})={got} vs {quad}");
    }
    assert!(dodd_deeds::bessel_j1(f64::NAN).is_nan());
    assert!(dodd_deeds::bessel_j1(f64::INFINITY).is_nan());
}

#[test]
fn dodd_deeds_thin_film_rollover_and_weak_screening_continuity() {
    let h = 250e-6;
    let f = 10e6;
    let t_10nm = load_dd(h, 10e-9, f, 25.);
    let t_20nm = load_dd(h, 20e-9, f, 25.);
    let t_1um = load_dd(h, 1e-6, f, 25.);
    let t_35um = load_dd(h, 35e-6, f, 25.);
    relative(t_20nm.loss_ohm / t_10nm.loss_ohm, 2.0, 0.02);
    let low_10nm = load_dd(h, 10e-9, 500e3, 25.);
    let low_20nm = load_dd(h, 20e-9, 500e3, 25.);
    relative(low_20nm.loss_ohm / low_10nm.loss_ohm, 2.0, 2e-4);
    assert!(t_10nm.loss_ohm < t_1um.loss_ohm && t_35um.loss_ohm < t_1um.loss_ohm);
    assert!(t_10nm.image_h < t_1um.image_h && t_1um.image_h < t_35um.image_h);

    let r500k = load_dd(h, 35e-6, 500e3, 25.);
    let r1m = load_dd(h, 35e-6, 1e6, 25.);
    let r10m = load_dd(h, 35e-6, 10e6, 25.);
    assert!(r500k.image_h < r1m.image_h && r1m.image_h < r10m.image_h);
    assert!(r500k.loss_ohm < r1m.loss_ohm && r1m.loss_ohm < r10m.loss_ohm);

    let bad_empty = dodd_deeds::loading(&[], &[], h, 35e-6, f, 25.);
    assert!(bad_empty.is_err());
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(dodd_deeds::loading(SINGLE.rings, SINGLE.currents, bad, 35e-6, f, 25.).is_err());
        assert!(dodd_deeds::loading(SINGLE.rings, SINGLE.currents, h, bad, f, 25.).is_err());
        assert!(dodd_deeds::loading(SINGLE.rings, SINGLE.currents, h, 35e-6, bad, 25.).is_err());
    }
    assert!(dodd_deeds::loading(SINGLE.rings, SINGLE.currents, h, 35e-6, f, 250.0).is_err());
    assert!(dodd_deeds::loading(SINGLE.rings, SINGLE.currents, h, 35e-6, f, -150.0).is_err());
}

#[test]
fn dodd_deeds_complex_quadrature_currents_and_convergence_guard() {
    let ring_a = RING;
    let ring_b = Loop {
        radius: 1.1e-3,
        z: 0.0,
        wire: 37.5e-6,
    };
    let h = 250e-6;
    let t = 35e-6;
    let f = 10e6;
    let a_only = dodd_deeds::loading(&[ring_a], &[UNIT], h, t, f, 25.0).unwrap();
    let b_only = dodd_deeds::loading(&[ring_b], &[UNIT], h, t, f, 25.0).unwrap();
    let imag_unit = Z { re: 0.0, im: 1.0 };
    let quad_pair =
        dodd_deeds::loading(&[ring_a, ring_b], &[UNIT, imag_unit], h, t, f, 25.0).unwrap();
    let in_phase = dodd_deeds::loading(&[ring_a, ring_b], &[UNIT, UNIT], h, t, f, 25.0).unwrap();
    relative(quad_pair.image_h, a_only.image_h + b_only.image_h, 1e-8);
    relative(quad_pair.loss_ohm, a_only.loss_ohm + b_only.loss_ohm, 1e-8);
    assert!(in_phase.image_h > quad_pair.image_h * 1.4);
    assert!(in_phase.loss_ohm > quad_pair.loss_ohm * 1.4);

    let wide = Loop {
        radius: 12e-3,
        z: 0.0,
        wire: 35e-6,
    };
    let low_budget = dodd_deeds::loading_with_budget(&[wide], &[UNIT], 100e-6, t, f, 25.0, 12);
    assert_eq!(
        low_budget.err(),
        Some("plane Dodd-Deeds quadrature did not converge")
    );
    let extreme = Loop {
        radius: 0.05,
        z: 0.0,
        wire: 1e-7,
    };
    let unconverged = dodd_deeds::loading(&[extreme], &[UNIT], 5e-7, t, f, 25.0);
    assert_eq!(
        unconverged.err(),
        Some("plane Dodd-Deeds quadrature did not converge")
    );
}
