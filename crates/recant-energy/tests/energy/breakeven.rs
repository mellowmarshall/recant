//! Tests for closed-form `eta_breakeven` (`crates/recant-energy/src/breakeven.rs`)
//! evaluated against the repository's real shipped parameter sets
//! (`stage2_10mhz.params` and `stage2_1mhz.params`, both composing `assumed.params`) and real
//! profiled kernel step counts.

use recant_energy::{
    Base, Breakeven, Params, Reference, default_set, estimate, eta_breakeven, eta_breakeven_of,
    eta_breakeven_point, parse,
};

fn stage2_1mhz() -> Params {
    parse(include_str!("../../params/stage2_1mhz.params")).expect("stage2_1mhz.params parses")
}

/// Evaluate `E_sys(eta) / E_CMOS` directly from `Params` at the `hi` or `lo`
/// uncertainty endpoint, over all classes or data-only classes.
fn eval_ratio(
    p: &Params,
    counts: &[(&str, u64)],
    n_cmos: u64,
    eta: f64,
    hi: bool,
    data_only: bool,
) -> f64 {
    let at = |v: &recant_energy::Value| if hi { v.hi } else { v.lo };
    let e_rev = at(&p.e_cell) + (1.0 - eta) * at(&p.d);
    let total: f64 = counts
        .iter()
        .map(|(name, n)| {
            let c = p.costs.iter().find(|c| c.class == *name).unwrap();
            if data_only && !c.data {
                return 0.0;
            }
            let step = match c.base {
                Base::Rev => at(&c.k) * e_rev,
                Base::Cmos => at(&c.k),
            };
            *n as f64 * step
        })
        .sum();
    total / n_cmos as f64
}

#[test]
fn point_solver_handles_all_boundary_cases() {
    assert_eq!(eta_breakeven_point(0.8, 0.0), Breakeven::Always);
    assert_eq!(eta_breakeven_point(1.0, 0.0), Breakeven::Always);
    assert_eq!(eta_breakeven_point(1.01, 0.0), Breakeven::Never);
    assert_eq!(eta_breakeven_point(1.0, 0.5), Breakeven::At(1.0));
    assert_eq!(eta_breakeven_point(1.2, 0.5), Breakeven::Never);
    assert_eq!(eta_breakeven_point(0.2, 0.5), Breakeven::Always);
    assert_eq!(eta_breakeven_point(0.5, 0.5), Breakeven::Always);

    match eta_breakeven_point(0.2, 1.6) {
        Breakeven::At(eta) => assert!((eta - 0.5).abs() < 1e-12, "got {eta}"),
        other => panic!("expected At(0.5), got {other:?}"),
    }
    match eta_breakeven_point(0.9, 1.0) {
        Breakeven::At(eta) => assert!((eta - 0.9).abs() < 1e-12, "got {eta}"),
        other => panic!("expected At(0.9), got {other:?}"),
    }
}

/// Real profiled counts from `recant-workloads` and `spec/lang/examples/memory/burn.rc`
/// checked across all three shipped parameter sets: whenever `eta_breakeven`
/// returns `At(eta*)`, `E_sys(eta*) / E_CMOS == 1.0` to floating-point precision,
/// and whenever it returns `Always` or `Never`, the inequality holds at eta = 0 or 1.
#[test]
fn breakeven_satisfies_exact_energy_identity_on_shipped_params_and_real_kernels() {
    // Real profiled (R-MIR / PISA-T) class counts paired with real PicoRV32 / Baseline A N_CMOS:
    type RealCase = (&'static str, [(&'static str, u64); 7], u64);
    let real_cases: &[RealCase] = &[
        // chacha20::quarter_round (R-MIR == PISA-T, PicoRV32 measured N_CMOS = 25)
        (
            "chacha20::quarter_round",
            [
                ("forward", 12),
                ("uncompute", 0),
                ("burn", 0),
                ("park", 0),
                ("memory", 0),
                ("control", 1),
                ("io", 0),
            ],
            25,
        ),
        // crc32::update_byte R-MIR (PicoRV32 measured N_CMOS = 59)
        (
            "crc32::update_byte (R-MIR)",
            [
                ("forward", 55),
                ("uncompute", 54),
                ("burn", 0),
                ("park", 0),
                ("memory", 0),
                ("control", 1),
                ("io", 0),
            ],
            59,
        ),
        // crc32::update_byte PISA-T (PicoRV32 measured N_CMOS = 59)
        (
            "crc32::update_byte (PISA-T)",
            [
                ("forward", 241),
                ("uncompute", 240),
                ("burn", 0),
                ("park", 0),
                ("memory", 684),
                ("control", 3),
                ("io", 0),
            ],
            59,
        ),
        // aes128::sbox R-MIR (PicoRV32 measured N_CMOS = 103)
        (
            "aes128::sbox (R-MIR)",
            [
                ("forward", 93),
                ("uncompute", 92),
                ("burn", 0),
                ("park", 0),
                ("memory", 0),
                ("control", 157),
                ("io", 0),
            ],
            103,
        ),
        // chacha20::rounds PISA-T against whole-workload Baseline A chacha20 (retired = 6688)
        (
            "chacha20::rounds (PISA-T vs Baseline A)",
            [
                ("forward", 1042),
                ("uncompute", 1026),
                ("burn", 0),
                ("park", 0),
                ("memory", 14883),
                ("control", 479),
                ("io", 0),
            ],
            6688,
        ),
        // crc32::step PISA-T (PicoRV32 measured N_CMOS = 9)
        (
            "crc32::step (PISA-T)",
            [
                ("forward", 26),
                ("uncompute", 25),
                ("burn", 0),
                ("park", 0),
                ("memory", 0),
                ("control", 1),
                ("io", 0),
            ],
            9,
        ),
        // crc32::update_byte_table R-MIR (PicoRV32 measured N_CMOS = 10)
        (
            "crc32::update_byte_table (R-MIR)",
            [
                ("forward", 5),
                ("uncompute", 4),
                ("burn", 0),
                ("park", 0),
                ("memory", 2),
                ("control", 5),
                ("io", 0),
            ],
            10,
        ),
        // spec/lang/examples/memory/burn.rc ([3, 0] R-MIR: 1 forward, 1 burn, 1 control)
        (
            "burn.rc (R-MIR)",
            [
                ("forward", 1),
                ("uncompute", 0),
                ("burn", 1),
                ("park", 0),
                ("memory", 0),
                ("control", 1),
                ("io", 0),
            ],
            1,
        ),
    ];

    let param_sets = [
        ("stage2_10mhz", default_set()),
        ("stage2_1mhz", stage2_1mhz()),
    ];

    let mut checked_at = 0usize;
    for (pset_name, p) in &param_sets {
        for (label, counts, n_cmos) in real_cases {
            let est = estimate(p, counts, "forward", Some((*n_cmos, Reference::Measured)))
                .expect("estimate");
            let b1 = eta_breakeven(p, counts, "forward", Some((*n_cmos, Reference::Measured)))
                .expect("eta_breakeven");
            let b2 = eta_breakeven_of(p, &est).expect("eta_breakeven_of");
            assert_eq!(b1, b2, "{pset_name} {label}");

            for (bound, hi, data_only) in [
                (b1.lo, false, false),
                (b1.hi, true, false),
                (b1.data_only_lo, false, true),
                (b1.data_only_hi, true, true),
            ] {
                match bound {
                    Breakeven::At(eta) => {
                        assert!(eta > 0.0 && eta < 1.0, "{pset_name} {label}: eta={eta}");
                        let r = eval_ratio(p, counts, *n_cmos, eta, hi, data_only);
                        assert!(
                            (r - 1.0).abs() < 1e-12,
                            "{pset_name} {label} hi={hi} data_only={data_only}: E(eta*={eta})={r}"
                        );
                        checked_at += 1;
                    }
                    Breakeven::Always => {
                        let r0 = eval_ratio(p, counts, *n_cmos, 0.0, hi, data_only);
                        assert!(
                            r0 <= 1.0 + 1e-12,
                            "{pset_name} {label} hi={hi} data_only={data_only}: Always but E(0)={r0}"
                        );
                    }
                    Breakeven::Never => {
                        let r1 = eval_ratio(p, counts, *n_cmos, 1.0, hi, data_only);
                        assert!(
                            r1 >= 1.0 - 1e-12,
                            "{pset_name} {label} hi={hi} data_only={data_only}: Never but E(1)={r1}"
                        );
                    }
                }
            }
        }
    }
    assert!(
        checked_at >= 20,
        "expected >= 20 finite At(eta*) identities checked, got {checked_at}"
    );
}

#[test]
fn real_kernels_hit_always_at_and_never_regimes_on_default_stage2_10mhz() {
    let p = default_set();

    // chacha20::quarter_round (N_CMOS = 25) is Always at the low bound and At(...) at the high bound.
    let qr = [
        ("forward", 12),
        ("uncompute", 0),
        ("burn", 0),
        ("park", 0),
        ("memory", 0),
        ("control", 1),
        ("io", 0),
    ];
    let b_qr = eta_breakeven(&p, &qr, "forward", Some((25, Reference::Measured))).unwrap();
    assert_eq!(b_qr.lo, Breakeven::Always);
    assert!(matches!(b_qr.hi, Breakeven::At(e) if e > 0.0 && e < 0.5));
    assert!(b_qr.range_text().starts_with("<=0.."));

    // chacha20::rounds PISA-T (14,883 memory steps): Never with the [I] CMOS-priced memory class; with
    // the measured EXCH-RAM word (#996) it pays at Baseline A N_CMOS = 6688 from eta <=0..0.1011, and
    // data-only (ignoring memory/control) is Always.
    let rounds_pisa = [
        ("forward", 1042),
        ("uncompute", 1026),
        ("burn", 0),
        ("park", 0),
        ("memory", 14883),
        ("control", 479),
        ("io", 0),
    ];
    let b_rounds = eta_breakeven(
        &p,
        &rounds_pisa,
        "forward",
        Some((6688, Reference::Measured)),
    )
    .unwrap();
    assert_eq!(b_rounds.lo, Breakeven::Always);
    assert!(matches!(b_rounds.hi, Breakeven::At(e) if (e - 0.10106).abs() < 5e-5));
    assert_eq!(b_rounds.data_only_lo, Breakeven::Always);
    assert_eq!(b_rounds.data_only_hi, Breakeven::Always);
    assert_eq!(b_rounds.range_text(), "<=0..0.1011");
    assert_eq!(b_rounds.data_only_text(), "<=0");

    // burn.rc ([3, 0] R-MIR: 1 forward, 1 burn, 1 control, N_CMOS = 1):
    // burn (CMOS 1.0) + control (CMOS 0.25..0.5) alone exceed 1.0 even at eta = 1.0 -> Never.
    let burn_rmir = [
        ("forward", 1),
        ("uncompute", 0),
        ("burn", 1),
        ("park", 0),
        ("memory", 0),
        ("control", 1),
        ("io", 0),
    ];
    let b_burn = eta_breakeven(&p, &burn_rmir, "forward", None).unwrap();
    assert_eq!(b_burn.lo, Breakeven::Never);
    assert_eq!(b_burn.hi, Breakeven::Never);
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
        ("io", 0),
    ];
    assert!(eta_breakeven(&p, &zero, "forward", None).is_err());

    let missing = [("forward", 10)];
    assert!(eta_breakeven(&p, &missing, "forward", None).is_err());
}
