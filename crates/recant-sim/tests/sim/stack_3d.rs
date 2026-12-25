//! Integration tests for 3D-stack tier-to-tier power-clock delivery.

use recant_sim::delivery::{Segment, die_voltage_ratio};
use recant_sim::stack_3d::{MAX_STACK_TIERS, Stack3dInputs, analyze_3d_stack};
use std::f64::consts::PI;

#[test]
fn stack_3d_single_tier_matches_die_voltage_ratio_and_multi_tier_adds_skew() {
    let pkg = [Segment {
        ohm: 0.05,
        henry: 0.5e-9,
        parallel: 1,
    }];
    let hop = Segment {
        ohm: 0.5,
        henry: 50.0e-12,
        parallel: 100,
    };
    let s1 = analyze_3d_stack(&Stack3dInputs {
        tiers: 1,
        frequency_hz: 10.0e6,
        q_tank: 200.0,
        base_eta: 0.9842,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 2.0e-12,
        package_cap_f: 5.0e-12,
        package_path: &pkg,
        vertical_hop: hop,
        phase_margin_deg: 2.0,
    })
    .expect("1-tier stack");
    let (want_mag, want_rad) = die_voltage_ratio(10.0e6, 0.05, 0.5e-9, 20.0e-12);
    assert!((s1.per_tier[0].voltage_gain - want_mag).abs() < 1e-12);
    assert!((s1.per_tier[0].phase_deg - want_rad.to_degrees()).abs() < 1e-12);
    assert_eq!(s1.added_delivery_loss_frac, 0.0);
    assert_eq!(s1.eta_3d, 0.9842);
    assert_eq!(s1.max_tier_skew_deg, 0.0);

    let s4 = analyze_3d_stack(&Stack3dInputs {
        tiers: 4,
        frequency_hz: 10.0e6,
        q_tank: 200.0,
        base_eta: 0.9842,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 2.0e-12,
        package_cap_f: 5.0e-12,
        package_path: &pkg,
        vertical_hop: Segment {
            ohm: 2.0,
            henry: 100.0e-12,
            parallel: 4,
        },
        phase_margin_deg: 2.0,
    })
    .expect("4-tier stack");
    assert!(s4.stack_loaded_q < s4.single_tier_loaded_q);
    assert!(s4.eta_3d < 0.9842);
    assert!(s4.max_tier_skew_deg > 0.0);
    assert!(s4.per_tier[3].phase_deg < s4.per_tier[0].phase_deg);

    let s2_lo = analyze_3d_stack(&Stack3dInputs {
        tiers: 2,
        frequency_hz: 10.0e6,
        q_tank: 200.0,
        base_eta: 0.9842,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 0.0,
        package_cap_f: 0.0,
        package_path: &pkg,
        vertical_hop: hop,
        phase_margin_deg: 2.0,
    })
    .expect("2-tier zero inter-tier C");
    let s2_hi = analyze_3d_stack(&Stack3dInputs {
        tiers: 2,
        frequency_hz: 10.0e6,
        q_tank: 200.0,
        base_eta: 0.9842,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 10.0e-12,
        package_cap_f: 0.0,
        package_path: &pkg,
        vertical_hop: hop,
        phase_margin_deg: 2.0,
    })
    .expect("2-tier 10 pF inter-tier C");
    assert!(s2_hi.added_delivery_loss_frac > s2_lo.added_delivery_loss_frac);
    assert!(s2_hi.eta_3d < s2_lo.eta_3d);

    for bad_tiers in [0, MAX_STACK_TIERS + 1] {
        assert!(
            analyze_3d_stack(&Stack3dInputs {
                tiers: bad_tiers,
                frequency_hz: 10.0e6,
                q_tank: 200.0,
                base_eta: 0.9842,
                tier_load_f: 20.0e-12,
                inter_tier_cap_f: 0.0,
                package_cap_f: 0.0,
                package_path: &pkg,
                vertical_hop: hop,
                phase_margin_deg: 2.0,
            })
            .is_err()
        );
    }
}

#[test]
fn stack_3d_unwraps_tier_phase_across_branch_cut() {
    let s = analyze_3d_stack(&Stack3dInputs {
        tiers: 2,
        frequency_hz: 1.0e9,
        q_tank: 100.0,
        base_eta: 0.98,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 0.0,
        package_cap_f: 1.0e-12,
        package_path: &[Segment {
            ohm: 0.1,
            henry: 2.0e-9,
            parallel: 1,
        }],
        vertical_hop: Segment {
            ohm: 0.5,
            henry: 10.0e-12,
            parallel: 1,
        },
        phase_margin_deg: 10.0,
    })
    .expect("2-tier 1 GHz stack");
    assert!(
        s.per_tier[0].phase_deg < -170.0 && s.per_tier[1].phase_deg > 170.0,
        "expected phases straddling +-180 deg, got {:?}",
        s.per_tier
    );
    assert!(
        s.max_tier_skew_deg > 0.0 && s.max_tier_skew_deg < 10.0,
        "expected unwrapped skew < 10 deg, got {}",
        s.max_tier_skew_deg
    );
    assert!(s.skew_within_margin);
    assert!(
        (s.eta_3d_for_ct_per_delivered(0.98, 2.0).expect("r=2") - s.eta_3d).abs() < 1e-15,
        "r=2 must match C_L basis"
    );
    let r = 3.5;
    let eta_ct = s.eta_3d_for_ct_per_delivered(0.98, r).expect("r=3.5");
    let booked_per_cl_v2 = (0.98 - eta_ct) * (r / 2.0);
    assert!(
        (booked_per_cl_v2 - s.added_delivery_loss_frac).abs() < 1e-12,
        "C_T conversion must preserve exact joules: {booked_per_cl_v2} vs {}",
        s.added_delivery_loss_frac
    );
    for bad_r in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            s.eta_3d_for_ct_per_delivered(0.98, bad_r).is_err(),
            "expected Err for ct_per_delivered={bad_r}"
        );
    }
    let s1 = analyze_3d_stack(&Stack3dInputs {
        tiers: 1,
        frequency_hz: 10.0e6,
        q_tank: 200.0,
        base_eta: 0.98,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 0.0,
        package_cap_f: 5.0e-12,
        package_path: &[Segment {
            ohm: 0.05,
            henry: 0.5e-9,
            parallel: 1,
        }],
        vertical_hop: Segment {
            ohm: 0.5,
            henry: 50.0e-12,
            parallel: 100,
        },
        phase_margin_deg: 2.0,
    })
    .expect("1-tier stack");
    assert_eq!(
        s1.eta_3d_for_ct_per_delivered(0.98, f64::from_bits(1))
            .expect("subnormal r with zero loss"),
        0.98
    );
}

#[test]
fn stack_3d_rejects_zero_tier_voltage_and_overflowing_ladder_phases() {
    let w = 2.0 * PI * 1.0e9;
    let null_err = analyze_3d_stack(&Stack3dInputs {
        tiers: 2,
        frequency_hz: 1.0e9,
        q_tank: 100.0,
        base_eta: 0.98,
        tier_load_f: 1.0 / w,
        inter_tier_cap_f: 0.0,
        package_cap_f: 1.0e-12,
        package_path: &[Segment {
            ohm: 0.001,
            henry: 0.0,
            parallel: 1,
        }],
        vertical_hop: Segment {
            ohm: 0.0,
            henry: 1.0 / w,
            parallel: 1,
        },
        phase_margin_deg: 91.0,
    });
    assert_eq!(
        null_err,
        Err("non-finite or zero tier delivery ratio or phase")
    );
    let err = analyze_3d_stack(&Stack3dInputs {
        tiers: 128,
        frequency_hz: 1.0e9,
        q_tank: 100.0,
        base_eta: 0.98,
        tier_load_f: 20.0e-12,
        inter_tier_cap_f: 0.0,
        package_cap_f: 1.0e-12,
        package_path: &[Segment {
            ohm: 0.1,
            henry: 2.0e-9,
            parallel: 1,
        }],
        vertical_hop: Segment {
            ohm: 0.5,
            henry: 400.0e-9,
            parallel: 1,
        },
        phase_margin_deg: 10.0,
    });
    assert!(err.is_err(), "overflowed ladder phases must be rejected");
}
