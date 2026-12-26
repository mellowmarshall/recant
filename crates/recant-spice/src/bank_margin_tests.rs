use super::*;

#[test]
fn a_refit_card_moves_the_cell_bench_key() {
    use crate::bank_card_key::sample_card;
    let t = Timing::new(VDD, RAMPS[1]).with_shape(Shape::Trapezoid);
    let (a, b) = (sample_card(1.80), sample_card(1.81));
    assert_ne!(card_key(&t, &a), card_key(&t, &b));
    assert_ne!(card_key(&t, &a), key_on(FLAVOR, &t));
    assert!(card_key(&t, &a).starts_with(&key_on(FLAVOR, &t)));
}

#[test]
fn the_bench_keys_carry_the_card_and_binary_of_the_tools_given() {
    use crate::bank_card_key::{
        fingerprint_bytes, model_text, sample_bench, sample_card, sample_tools,
    };
    let dir = std::env::temp_dir().join(format!("recant-bench-keys-{}", std::process::id()));
    let (a, b) = (
        sample_tools(&dir, "a", &sample_card(1.80), b"osdi 1"),
        sample_tools(&dir, "b", &sample_card(1.80), b"osdi 2"),
    );
    let ba = sample_bench(&dir, "ba", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &a);
    let bb = sample_bench(&dir, "bb", Flavor::Sram, ("TT", 25.0), (0.0, 0.0), &b);
    let jobs = [(RAMPS[1], None), (RAMPS[1], Some(Error::None))];
    let ka = bench_keys_on(&ba, (Flavor::Sram, 0.60), &jobs).unwrap();
    let fp = crate::lal2_chain_jobs::fingerprint(&model_text(&a).unwrap());
    let bsfx = crate::bank_card_key::bench_suffix(&ba);
    assert!(
        ka.iter()
            .all(|k| k.ends_with(&format!("{bsfx} card {fp:016x}"))),
        "{ka:?}"
    );
    assert_ne!(fingerprint_bytes(b"osdi 1"), fingerprint_bytes(b"osdi 2"));
    let kb = bench_keys_on(&bb, (Flavor::Sram, 0.60), &jobs).unwrap();
    assert!(ka.iter().zip(&kb).all(|(x, y)| x != y));
    assert!(ka[0].contains(" SRAM 0.6 ") && ka[0] != ka[1]);
}

#[test]
fn the_bench_key_holds_the_flavor() {
    let t = Timing::new(VDD, RAMPS[1]).with_shape(Shape::Trapezoid);
    let card = crate::bank_card_key::sample_card(1.80);
    assert_ne!(
        card_key_on(Flavor::Sram, &t, &card),
        card_key_on(Flavor::Lvt, &t, &card)
    );
    assert_eq!(card_key_on(FLAVOR, &t, &card), card_key(&t, &card));
}

#[test]
fn the_margin_is_where_the_rise_reaches_the_cost() {
    let curve = [(2.0, 0.001), (5.0, 0.004), (10.0, 0.02)];
    assert!((margin(&curve, 0.0025).unwrap() - 3.5).abs() < 1e-12);
    assert!((margin(&curve, 0.0005).unwrap() - 1.0).abs() < 1e-12);
    assert_eq!(margin(&curve, 0.05), None);
    let dip = [(2.0, -0.001), (5.0, 0.003)];
    let m = margin(&dip, 0.001).unwrap();
    assert!((m - (2.0 + 3.0 * 0.5)).abs() < 1e-12, "{m}");
}

#[test]
fn the_wave_bound_inverts_the_harmonics_deviation() {
    let rc = 0.1;
    for k in [3, 9] {
        let (p, a) = wave_bound(k, rc, 0.011);
        let ak = harmonic::coefficient(rc, k).abs();
        assert!((ak * a / 100.0 - 0.011).abs() < 1e-12);
        let p = p.unwrap().to_radians();
        assert!((2.0 * ak * (p / 2.0).sin() - 0.011).abs() < 1e-12);
    }
    assert!(wave_bound(9, rc, 0.5).0.is_none());
}

#[test]
fn every_error_is_one_resonator_of_the_banks_order() {
    let all = Error::all();
    assert_eq!(all.len(), 1 + HARMONICS.len() * (10 + 7) + 11 + 1);
    assert!(matches!(Error::Even(EVEN).shape(), Shape::Even(b, e) if b.is_ideal() && e == EVEN));
    let es = [EVEN; crate::clocks::TICKS];
    assert!(matches!(Error::Evens(es).shape(), Shape::Evens(b, got) if b.is_ideal() && got == es));
    let both = Error::Phases(&BOTH).bank();
    assert_eq!((both.phase_deg[3], both.phase_deg[4]), (11.0, 36.0));
    assert!(all[0].bank().is_ideal());
    let b = Error::Phase(9, 5.0).bank();
    assert_eq!(b.n, crate::bank::ORDER);
    assert_eq!(b.phase_deg[4], 5.0);
    assert_eq!(Error::Amp(7, -5.0).bank().amp_pct[3], -5.0);
    let t = Bank::ideal(crate::bank::ORDER).with_phase(7, 3.0);
    assert_eq!(Error::Target(t).bank(), t);
    assert!(matches!(Error::Target(t).shape(), Shape::Harmonic(x) if x == t));
}

#[test]
fn a_joint_error_puts_every_harmonic_at_its_share_of_its_margin() {
    let ph = Error::Joint {
        set: END_EFFECT,
        phase: 0.5,
        amp: 0.0,
        pflip: 0b1010,
        aflip: 0,
    }
    .bank();
    assert_eq!(ph.phase_deg[0], 0.0);
    for (got, want) in ph.phase_deg[1..].iter().zip([1.0, -2.1, 5.35, -17.35]) {
        assert!((got - want).abs() < 1e-12, "{got} {want}");
    }
    assert!(ph.amp_pct.iter().all(|x| *x == 0.0));
    let both = Error::Joint {
        set: END_EFFECT,
        phase: 0.25,
        amp: 0.5,
        pflip: 0b0001,
        aflip: 0b1001,
    }
    .bank();
    for (got, want) in both.phase_deg[1..].iter().zip([-0.5, 1.05, 2.675, 8.675]) {
        assert!((got - want).abs() < 1e-12, "{got} {want}");
    }
    for (got, want) in both.amp_pct[1..].iter().zip([-1.0, 2.1, 4.95, -10.0]) {
        assert!((got - want).abs() < 1e-12, "{got} {want}");
    }
    assert_eq!((both.phase_deg[0], both.amp_pct[0]), (0.0, 0.0));
    let sram = Error::Joint {
        set: crate::bank_margins::END_EFFECT[0].set,
        phase: 1.0,
        amp: 1.0,
        pflip: 0,
        aflip: 0,
    }
    .bank();
    assert_eq!((sram.phase_deg[3], sram.amp_pct[1]), (2.1, 0.3));
}
