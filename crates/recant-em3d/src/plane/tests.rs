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

fn load(h: f64, t: f64, f: f64, temp: f64) -> Loading {
    ReferencePlane::SolidCopper {
        height_m: h,
        thickness_m: t,
    }
    .loading(SINGLE.rings, SINGLE.currents, f, temp)
    .unwrap()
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
    let test = |height_m, thickness_m, f, temp| {
        ReferencePlane::SolidCopper {
            height_m,
            thickness_m,
        }
        .loading(SINGLE.rings, SINGLE.currents, f, temp)
        .map(|_| ())
    };
    let rejected = Err("reference plane outside strong-screening Leontovich regime");
    assert_eq!(test(limit * 1.000001, 500e-6, f, 25.), Ok(()));
    assert_eq!(test(limit * 0.999999, 500e-6, f, 25.), rejected);
    assert_eq!(test(limit * 1.000001, 500e-6, f, 85.), rejected);
    assert_eq!(
        test(
            RING.radius,
            0.01 * skin_depth(100e6, 25.).unwrap(),
            100e6,
            25.
        ),
        rejected
    );
    for (thickness, freq) in [(10e-9, f), (1e-6, f), (35e-6, 500e3)] {
        assert_eq!(test(250e-6, thickness, freq, 25.), rejected);
    }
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
    }
}
