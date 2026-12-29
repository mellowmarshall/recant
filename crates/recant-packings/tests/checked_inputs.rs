#![doc = "Exercise public composition, proof and optical error paths."]
use recant_packings::{
    Dyadic, PackingError, Receiver, Tap, analytical_l1_noise_factor, compose, field, power, prove,
    quantize, samples, schoolbook, simulate, synthesize,
};

#[test]
fn schoolbook_denominator_cannot_wrap_to_one() {
    let probe = |d: u128| -> Result<_, String> {
        let mut tile = schoolbook(2);
        let rows = tile
            .u
            .rows()
            .into_iter()
            .map(|row| {
                let mut dense = vec![0; 4];
                for (i, x) in row {
                    dense[i] = x;
                }
                dense
            })
            .collect::<Vec<_>>();
        tile.u = synthesize(&rows, d)?;
        prove(&compose(&tile, &tile)?)
    };
    assert_eq!(probe(1), Ok((4096, Dyadic::ZERO)));
    for d in [0, 3, u128::MAX, 1 << 64] {
        assert!(probe(d).is_err(), "{d}");
        for plane in 0..3 {
            let mut tile = schoolbook(2);
            [&mut tile.u, &mut tile.v, &mut tile.w][plane].denominator = d;
            let result = compose(&tile, &tile);
            if d.is_power_of_two() {
                assert_eq!(result, Err(PackingError::DenominatorOverflow));
            } else {
                assert!(prove(&tile).is_err());
                assert!(compose(&schoolbook(2), &tile).is_err());
                assert!(compose(&tile, &schoolbook(2)).is_err());
            }
            assert!(result.is_err());
            assert!(power(&tile, 2).is_err());
        }
    }
}

#[test]
fn composition_rejects_bad_wires_and_unrepresentable_taps() {
    let mut tile = schoolbook(2);
    tile.u.outputs[0] = Tap::unit(4);
    assert!(compose(&tile, &tile).is_err());
    tile.u.outputs[0] = Tap::new(0, 1 << 64);
    assert!(compose(&tile, &tile).is_err());
    assert!(synthesize(&[vec![i128::MIN, 1]], 1).is_err());
}

#[test]
fn analytical_noise_checks_denominators_and_decoder_columns() {
    let mut tile = schoolbook(2);
    assert_eq!(analytical_l1_noise_factor(&tile), Ok(8.));
    for d in [0, 3] {
        tile.w.denominator = d;
        assert!(matches!(
            analytical_l1_noise_factor(&tile),
            Err(PackingError::Invalid(_))
        ));
    }
    tile.w.denominator = 1;
    tile.w.outputs[0] = Tap::unit(tile.w.inputs + tile.w.gates.len());
    assert!(analytical_l1_noise_factor(&tile).is_err());
    tile.w.inputs += 1;
    tile.w.outputs[0] = Tap::unit(tile.rank());
    assert!(matches!(
        analytical_l1_noise_factor(&tile),
        Err(PackingError::Invalid(_))
    ));
}

#[test]
fn simulate_rejects_nonphysical_receiver_and_noise() {
    let tile = schoolbook(2);
    let (a, b, target) = samples(2, 1, 314159).unwrap().pop().unwrap();
    let cases = [(quantize(&a, 8).unwrap(), quantize(&b, 8).unwrap())];
    let targets = [target];
    let run = |r: Receiver, sigma| simulate(&tile, &cases, &targets, 8, sigma, 314160, &r);
    let r = Receiver::default();
    for bad in [-1., 0.] {
        for invalid in [
            Receiver {
                watts_per_arm: bad,
                ..r
            },
            Receiver {
                bandwidth_hz: bad,
                ..r
            },
            Receiver {
                responsivity_a_w: bad,
                ..r
            },
            Receiver { charge_c: bad, ..r },
        ] {
            assert!(matches!(run(invalid, 0.01), Err(PackingError::Invalid(_))));
        }
    }
    for invalid in [
        Receiver {
            extinction_db: -1.,
            ..r
        },
        Receiver { dark_a: -1e-9, ..r },
        Receiver {
            tia_a_per_sqrt_hz: -1e-12,
            ..r
        },
    ] {
        assert!(matches!(run(invalid, 0.01), Err(PackingError::Invalid(_))));
    }
    assert!(run(r, -0.01).is_err());
    assert!(field(0., 0., 0., -0.1).is_err());
    let ideal = Receiver {
        dark_a: 0.,
        tia_a_per_sqrt_hz: 0.,
        ..r
    };
    assert!(run(ideal, 0.).is_ok());
}

#[test]
fn simulate_rejects_nonfinite_inputs_and_results_at_source() {
    let tile = schoolbook(2);
    let receiver = Receiver::default();
    let src = samples(2, 2, 314159).unwrap();
    let cases = src
        .iter()
        .map(|(a, b, _)| (quantize(a, 8).unwrap(), quantize(b, 8).unwrap()))
        .collect::<Vec<_>>();
    let targets = src.into_iter().map(|(_, _, c)| c).collect::<Vec<_>>();
    let run = |truth: &[Vec<f64>], r: Receiver, sigma| {
        simulate(&tile, &cases, truth, 8, sigma, 314160, &r)
    };
    run(&targets, receiver, 0.01).unwrap();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut truth = targets.clone();
        truth[1][2] = bad;
        assert_eq!(
            run(&truth, receiver, 0.01),
            Err(PackingError::NonFinite("target"))
        );
        for r in [
            Receiver {
                bandwidth_hz: bad,
                ..receiver
            },
            Receiver {
                extinction_db: bad,
                ..receiver
            },
            Receiver {
                dark_a: bad,
                ..receiver
            },
            Receiver {
                responsivity_a_w: bad,
                ..receiver
            },
            Receiver {
                watts_per_arm: bad,
                ..receiver
            },
            Receiver {
                tia_a_per_sqrt_hz: bad,
                ..receiver
            },
            Receiver {
                charge_c: bad,
                ..receiver
            },
        ] {
            assert!(matches!(
                run(&targets, r, 0.01),
                Err(PackingError::NonFinite(_))
            ));
        }
        assert!(run(&targets, receiver, bad).is_err());
    }
    let mut zero = targets;
    zero[0].fill(0.);
    assert_eq!(
        run(&zero, receiver, 0.01),
        Err(PackingError::NonFinite("trial SNR"))
    );
    let huge = vec![vec![5e153; 4]; 2];
    assert_eq!(
        run(&huge, receiver, 0.01),
        Err(PackingError::NonFinite("aggregate SNR"))
    );
}

#[test]
fn python_rounding_and_saturation() {
    assert_eq!(
        quantize(&[-3., -1., -0.625, 0.375, 0.875, 1., 3.], 3).unwrap(),
        [-4, -4, -2, 2, 3, 3, 3]
    );
    assert!(quantize(&[f64::MAX], 8).is_err());
}
