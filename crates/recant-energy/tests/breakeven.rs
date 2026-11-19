//! Closed-form breakeven efficiency η* (`recant_energy::breakeven`):
//! exact algebraic identity `E_sys(η*) == E_CMOS`, boundary cases
//! (`η* = 0`, `η* = 1`, unreachable / leakage-dominated / burn-dominated,
//! zero dynamic energy), parameter uncertainty ordering (`lo <= hi`), and
//! validation parity with `recant_energy::estimate`.

use recant_energy::{
    ASSUMED, Breakeven, Params, Reference, default_set, estimate, eta_breakeven, eta_breakeven_of,
    eta_breakeven_point, parse,
};

fn params_with(e_cell: &str, d: &str, eta: &str) -> Params {
    parse(&format!(
        "calibration UNCALIBRATED test gate-open unit test
         E_cell/E_CMOS {e_cell} [I] test
         D/E_CMOS {d} [I] test
         eta {eta} [I] test
         {ASSUMED}"
    ))
    .expect("valid params")
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * b.abs().max(1.0)
}

#[test]
fn point_solver_handles_all_boundary_cases() {
    // Already cheaper or equal at eta = 0
    assert_eq!(eta_breakeven_point(0.0, 0.0), Breakeven::Always);
    assert_eq!(eta_breakeven_point(0.4, 0.0), Breakeven::Always);
    assert_eq!(eta_breakeven_point(1.0, 0.0), Breakeven::Always);
    assert_eq!(eta_breakeven_point(0.4, 0.6), Breakeven::Always);
    assert_eq!(eta_breakeven_point(0.1, 0.2), Breakeven::Always);

    // Exact interior breakeven: 0.2 + (1 - 0.6) * 2.0 == 1.0
    match eta_breakeven_point(0.2, 2.0) {
        Breakeven::At(e) => assert!(near(e, 0.6), "got {e}"),
        other => panic!("expected At(0.6), got {other:?}"),
    }

    // Exact eta* = 1.0 boundary: fixed == 1.0, dynamic > 0
    assert_eq!(eta_breakeven_point(1.0, 2.0), Breakeven::At(1.0));

    // Unreachable (never cheaper even at eta = 1): leakage/burn/control dominated
    assert_eq!(eta_breakeven_point(1.0001, 2.0), Breakeven::Never);
    assert_eq!(eta_breakeven_point(1.5, 0.0), Breakeven::Never);
    assert_eq!(eta_breakeven_point(10.0, 100.0), Breakeven::Never);
}

#[test]
fn breakeven_satisfies_exact_energy_identity_at_both_bounds() {
    let counts = [
        ("forward", 100),
        ("uncompute", 80),
        ("burn", 5),
        ("park", 4),
        ("memory", 10),
        ("control", 20),
    ];
    let p = params_with("0.002..0.004", "1.5..3.0", "0.5");
    let b = eta_breakeven(&p, &counts, "forward", Some((100, Reference::Given))).expect("solves");

    // Check all-classes lo and hi satisfy E_sys(eta*) / E_CMOS == 1.0
    for (bound, hi, data_only) in [
        (b.lo, false, false),
        (b.hi, true, false),
        (b.data_only_lo, false, true),
        (b.data_only_hi, true, true),
    ] {
        let Breakeven::At(eta_star) = bound else {
            panic!("expected interior breakeven for hi={hi} data_only={data_only}, got {bound:?}");
        };
        assert!(eta_star > 0.0 && eta_star <= 1.0, "eta* = {eta_star}");
        let mut p_star = p.clone();
        p_star.eta.0 = vec![eta_star];
        let est =
            estimate(&p_star, &counts, "forward", Some((100, Reference::Given))).expect("est");
        let got = match (hi, data_only) {
            (false, false) => est.at[0].ratio.lo,
            (true, false) => est.at[0].ratio.hi,
            (false, true) => est.at[0].data_only.lo,
            (true, true) => est.at[0].data_only.hi,
        };
        assert!(
            near(got, 1.0),
            "hi={hi} data_only={data_only}: E_sys({eta_star})/E_CMOS = {got}, expected 1.0"
        );
    }

    // Optimistic bound is never harder than pessimistic bound: lo <= hi
    assert!(b.lo.eta().unwrap() <= b.hi.eta().unwrap());
    assert!(b.data_only_lo.eta().unwrap() <= b.data_only_hi.eta().unwrap());
    // Data-only omits unrecovered memory/control, so it is easier than all-classes
    assert!(b.data_only_lo.eta().unwrap() <= b.lo.eta().unwrap());
    assert!(b.data_only_hi.eta().unwrap() <= b.hi.eta().unwrap());
}

#[test]
fn leakage_and_burn_dominated_regimes_are_never() {
    // Leakage / cell dominated: E_cell = 1.1 > 1.0 with forward = N_CMOS
    let p_leak = params_with("1.1..1.2", "0.5..1.0", "0.95");
    let counts = [
        ("forward", 10),
        ("uncompute", 0),
        ("burn", 0),
        ("park", 0),
        ("memory", 0),
        ("control", 0),
    ];
    let b = eta_breakeven(&p_leak, &counts, "forward", None).expect("solves");
    assert_eq!(b.lo, Breakeven::Never);
    assert_eq!(b.hi, Breakeven::Never);
    assert_eq!(b.data_only_lo, Breakeven::Never);
    assert_eq!(b.data_only_hi, Breakeven::Never);

    // Burn dominated: 11 burns for N_CMOS = 10 -> irreducible burn ratio = 1.1 > 1.0
    let p_std = default_set();
    let burn_counts = [
        ("forward", 10),
        ("uncompute", 0),
        ("burn", 11),
        ("park", 0),
        ("memory", 0),
        ("control", 0),
    ];
    let b = eta_breakeven(&p_std, &burn_counts, "forward", None).expect("solves");
    assert_eq!(b.lo, Breakeven::Never);
    assert_eq!(b.hi, Breakeven::Never);
    assert_eq!(b.data_only_lo, Breakeven::Never);
    assert_eq!(b.data_only_hi, Breakeven::Never);
}

#[test]
fn zero_dynamic_energy_and_always_cheaper_regimes() {
    // D = 0, E_cell = 0.25 -> E_sys(eta) = 0.25 * E_CMOS for all eta -> Always
    let p_zero_d = params_with("0.25..0.5", "0..0", "0.95");
    let counts = [
        ("forward", 10),
        ("uncompute", 0),
        ("burn", 0),
        ("park", 0),
        ("memory", 0),
        ("control", 0),
    ];
    let b = eta_breakeven(&p_zero_d, &counts, "forward", None).expect("solves");
    assert_eq!(b.lo, Breakeven::Always);
    assert_eq!(b.hi, Breakeven::Always);
    assert_eq!(b.lo.eta(), Some(0.0));
    assert_eq!(b.range_text(), "<=0");

    // Default stage2-10MHz on ChaCha quarter round (12 forward, 1 control, N_CMOS = 12)
    let p = default_set();
    let qr = [
        ("forward", 12),
        ("uncompute", 0),
        ("burn", 0),
        ("park", 0),
        ("memory", 0),
        ("control", 1),
    ];
    let est = estimate(&p, &qr, "forward", None).expect("est");
    let b = eta_breakeven_of(&p, &est).expect("of");
    assert_eq!(b.lo, Breakeven::Always);
    match b.hi {
        Breakeven::At(e) => {
            assert!(e > 0.6 && e < 0.75, "got {e}");
            let mut p_star = p.clone();
            p_star.eta.0 = vec![e];
            let check = estimate(&p_star, &qr, "forward", None).expect("check");
            assert!(
                near(check.at[0].ratio.hi, 1.0),
                "got {}",
                check.at[0].ratio.hi
            );
        }
        other => panic!("expected At(..) at hi, got {other:?}"),
    }
}

#[test]
fn validation_matches_estimate() {
    let p = default_set();
    let zero = [
        ("forward", 0),
        ("uncompute", 0),
        ("burn", 0),
        ("park", 0),
        ("memory", 0),
        ("control", 0),
    ];
    assert!(eta_breakeven(&p, &zero, "forward", None).is_err());
    assert!(eta_breakeven(&p, &[("forward", 1)], "forward", None).is_err());
}
