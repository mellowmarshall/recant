use super::*;
use crate::bank_slow::SLOW;
use crate::bank_slow_gdc_modes::inverse3;
use crate::bank_slow_gdc_multi_cal::inverse;

fn matrix() -> [[f64; 4]; 4] {
    std::array::from_fn(|i| {
        std::array::from_fn(|j| [0.780e-3, -0.203e-3, 0.017e-3, -0.261e-3][(j + 4 - i) % 4])
    })
}

fn matrix3() -> [[f64; 3]; 3] {
    [
        [99.67e-6, -61.83e-6, -10.47e-6],
        [-125.35e-6, 184.06e-6, -1.40e-6],
        [25.97e-6, 2.19e-6, 201.22e-6],
    ]
}

fn near(a: [f64; 4], b: [f64; 4]) {
    for (a, b) in a.into_iter().zip(b) {
        assert!((a - b).abs() <= 1e-12 * b.abs().max(1.0), "{a:e} != {b:e}");
    }
}

fn near_cx(a: Cx, b: Cx) {
    assert!(
        (a.re - b.re).abs() <= 1e-12 * b.re.abs().max(1.0)
            && (a.im - b.im).abs() <= 1e-12 * b.im.abs().max(1.0),
        "{a:?} != {b:?}"
    );
}

#[test]
fn inverse_decouples_common_checker_and_single_rail_steps() {
    let g = matrix();
    let r = inverse(g).unwrap();
    for sign in [[1.0; 4], [1.0, -1.0, 1.0, -1.0], [1.0, 0.0, 0.0, 0.0]] {
        near(apply(&r, apply(&g, sign)), sign);
    }
    near(apply(&g, [1.0; 4]), [0.333e-3; 4]);
    near(
        apply(&g, [1.0, -1.0, 1.0, -1.0]),
        [1.261e-3, -1.261e-3, 1.261e-3, -1.261e-3],
    );
    near(
        apply(&g, [1.0, 0.0, 0.0, 0.0]),
        std::array::from_fn(|i| g[i][0]),
    );
}

fn uniform(conductance: [[f64; 4]; 4], step_v: f64, p_dc: f64, quant: DcQuant) -> CoupledDc {
    CoupledDc {
        conductance,
        step_v,
        step_v_diff: step_v,
        p_dc,
        d_dc: 0.0,
        p_diff: p_dc,
        hold_cm: 0.0,
        hold_diff: 0.0,
        quant,
        cm_h1: None,
        cm_all: None,
    }
}

#[test]
fn zero_dc_counters_preserve_integral_and_harmonic_behavior() {
    let start = Drive {
        dc: 2e-6,
        j: vec![Cx::new(1e-6, -2e-6)],
    };
    let mut states = std::array::from_fn(|_| State::new(&start));
    let acc = std::array::from_fn(|_| Acc {
        dc: 0,
        k: vec![[1, -1]],
    });
    let steps = std::array::from_fn(|_| (0.1875, vec![Cx::new(2e-8, 3e-8)]));
    let mut reference = State::new(&start);
    let expected = SLOW.update_by(&mut reference, &acc[0], &(0.0, steps[0].1.clone()));
    let ctl = uniform(matrix(), 1e-4, 0.0, DcQuant::Sign);
    let out = ctl.update(&SLOW, &mut states, &acc, &steps, &mut None);
    assert!(out.iter().all(|drive| *drive == expected));
    assert!(states.iter().all(|state| *state == reference));
}

#[test]
fn shared_hold_scale_precedes_decoupling_and_lead_does_not_integrate() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let mut states = std::array::from_fn(|_| State::new(&start));
    let acc = [1, -1, 0, 1].map(|dc| Acc { dc, k: Vec::new() });
    let steps = [1.0, 0.1875, 1.0, 0.1875].map(|scale| (scale, Vec::new()));
    let mean_scale = 0.5 * (1.0 + 0.1875);
    let ctl = uniform(matrix(), 1e-4, 1.5, DcQuant::Sign);
    let di = apply(
        &matrix(),
        [1.0, -1.0, 0.0, 1.0].map(|q| mean_scale * 1e-4 * q),
    );
    let out = ctl.update(&SLOW, &mut states, &acc, &steps, &mut None);
    near(states.clone().map(|s| s.i.dc), di);
    near(out.map(|d| d.dc), di.map(|d| d * 2.5));
    ctl.update(&SLOW, &mut states, &acc, &steps, &mut None);
    near(states.map(|s| s.i.dc), di.map(|d| 2.0 * d));
    near(
        apply(
            &CoupledDc::scalar(0.2e-3, 1e-4).conductance,
            [1.0, -1.0, 0.0, 1.0],
        ),
        [0.2e-3, -0.2e-3, 0.0, 0.2e-3],
    );
}

#[test]
fn normalized_preserves_checkerboard_when_all_signs_agree() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let g = matrix();
    let acc = [98, 208, 96, 194].map(|dc| Acc { dc, k: Vec::new() });
    let steps = std::array::from_fn(|_| (1.0, Vec::new()));
    let mut norm_states = std::array::from_fn(|_| State::new(&start));
    let mut sign_states = std::array::from_fn(|_| State::new(&start));
    let step_v = 0.385e-3;
    let norm_ctl = uniform(g, step_v, 1.5, DcQuant::Normalized);
    let sign_ctl = CoupledDc {
        quant: DcQuant::Sign,
        ..norm_ctl
    };
    let norm_out = norm_ctl.update(&SLOW, &mut norm_states, &acc, &steps, &mut None);
    let _sign_out = sign_ctl.update(&SLOW, &mut sign_states, &acc, &steps, &mut None);
    let expected_di = apply(&g, [98.0, 208.0, 96.0, 194.0].map(|c| step_v * c / 256.0));
    near(norm_states.clone().map(|s| s.i.dc), expected_di);
    near(norm_out.map(|d| d.dc), expected_di.map(|d| 2.5 * d));
    let checker = |v: [f64; 4]| 0.25 * (v[0] - v[1] + v[2] - v[3]);
    let sign_checker = checker(sign_states.map(|s| s.i.dc));
    let norm_checker = checker(norm_states.map(|s| s.i.dc));
    assert!(
        sign_checker.abs() < 1e-18,
        "sign lost diff: {sign_checker:e}"
    );
    let want_checker = 1.261e-3 * step_v * checker([98.0, 208.0, 96.0, 194.0]) / 256.0;
    assert!(
        (norm_checker - want_checker).abs() <= 1e-12 * want_checker.abs().max(1.0),
        "{norm_checker:e} != {want_checker:e}"
    );
    assert!(norm_checker.abs() > 9e-8);
}

#[test]
fn normalized_scales_linearly_and_saturates_at_full_scale() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let g = matrix();
    let step_v = 0.385e-3;
    let ctl = uniform(g, step_v, 0.0, DcQuant::Normalized);
    let steps = std::array::from_fn(|_| (1.0, Vec::new()));
    let mut s1 = std::array::from_fn(|_| State::new(&start));
    let mut s2 = std::array::from_fn(|_| State::new(&start));
    let acc1 = [16, -32, 64, 0].map(|dc| Acc { dc, k: Vec::new() });
    let acc2 = [32, -64, 128, 0].map(|dc| Acc { dc, k: Vec::new() });
    let o1 = ctl.update(&SLOW, &mut s1, &acc1, &steps, &mut None);
    let o2 = ctl.update(&SLOW, &mut s2, &acc2, &steps, &mut None);
    near(o2.map(|d| d.dc), o1.map(|d| 2.0 * d.dc));
    let mut s_sat = std::array::from_fn(|_| State::new(&start));
    let mut s_sign = std::array::from_fn(|_| State::new(&start));
    let acc_sat = [256, -256, 300, -512].map(|dc| Acc { dc, k: Vec::new() });
    let sign_ctl = CoupledDc {
        quant: DcQuant::Sign,
        ..ctl
    };
    let o_sat = ctl.update(&SLOW, &mut s_sat, &acc_sat, &steps, &mut None);
    let o_sign = sign_ctl.update(&SLOW, &mut s_sign, &acc_sat, &steps, &mut None);
    near(o_sat.map(|d| d.dc), o_sign.map(|d| d.dc));
}

#[test]
fn normalized_lead_does_not_integrate_and_vanishes_at_zero() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let g = matrix();
    let step_v = 0.385e-3;
    let ctl = uniform(g, step_v, 1.5, DcQuant::Normalized);
    let steps = std::array::from_fn(|_| (1.0, Vec::new()));
    let mut states = std::array::from_fn(|_| State::new(&start));
    let acc = [64, -128, 32, -64].map(|dc| Acc { dc, k: Vec::new() });
    let di = apply(&g, [64.0, -128.0, 32.0, -64.0].map(|c| step_v * c / 256.0));
    let out1 = ctl.update(&SLOW, &mut states, &acc, &steps, &mut None);
    near(states.clone().map(|s| s.i.dc), di);
    near(out1.map(|d| d.dc), di.map(|d| 2.5 * d));
    let zero = [0; 4].map(|dc| Acc { dc, k: Vec::new() });
    let out2 = ctl.update(&SLOW, &mut states, &zero, &steps, &mut None);
    near(states.map(|s| s.i.dc), di);
    near(out2.map(|d| d.dc), di);
}

#[test]
fn uniform_modal_gains_match_uniform_scale_reference() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let g = matrix();
    let step_v = 0.385e-3;
    let p_dc = 1.5;
    let ctl = uniform(g, step_v, p_dc, DcQuant::Normalized);
    let mut states = std::array::from_fn(|_| State::new(&start));
    let mut ref_int = [0.0; 4];
    for (counts, scale) in [([120, -40, 80, -16], 1.0), ([-64, -64, 192, 0], 0.1875)] {
        let acc = counts.map(|dc| Acc { dc, k: Vec::new() });
        let steps = std::array::from_fn(|_| (scale, Vec::new()));
        let out = ctl.update(&SLOW, &mut states, &acc, &steps, &mut None);
        let dv = std::array::from_fn(|i| step_v * scale * (counts[i] as f64 / 256.0));
        let di = apply(&g, dv);
        for i in 0..4 {
            ref_int[i] += di[i];
        }
        near(states.clone().map(|s| s.i.dc), ref_int);
        near(
            out.map(|d| d.dc),
            std::array::from_fn(|i| ref_int[i] + p_dc * di[i]),
        );
    }
}

#[test]
fn modal_separation_has_zero_cross_mode_leakage_under_staggered_hold() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let g = matrix();
    let ctl = CoupledDc {
        conductance: g,
        step_v: 0.75e-3,
        step_v_diff: 0.90e-3,
        p_dc: 2.0,
        d_dc: 0.0,
        p_diff: 0.25,
        hold_cm: 0.0,
        hold_diff: 0.0,
        quant: DcQuant::Normalized,
        cm_h1: None,
        cm_all: None,
    };
    let staggered = [1.0, 0.1875, 1.0, 0.1875].map(|s| (s, Vec::new()));
    let mean_scale = 0.5 * (1.0 + 0.1875);

    let mut s_cm = std::array::from_fn(|_| State::new(&start));
    let acc_cm = [128, 128, 128, 128].map(|dc| Acc { dc, k: Vec::new() });
    let out_cm = ctl.update(&SLOW, &mut s_cm, &acc_cm, &staggered, &mut None);
    let want_cm_int = apply(&g, [mean_scale * ctl.step_v * 0.5; 4]);
    let want_cm_lead = apply(&g, [mean_scale * ctl.step_v * ctl.p_dc * 0.5; 4]);
    near(s_cm.clone().map(|s| s.i.dc), want_cm_int);
    near(
        out_cm.map(|d| d.dc),
        std::array::from_fn(|i| want_cm_int[i] + want_cm_lead[i]),
    );
    let spread = s_cm
        .iter()
        .map(|s| (s.i.dc - s_cm[0].i.dc).abs())
        .fold(0.0, f64::max);
    assert!(spread <= 1e-18, "CM leaked into diff: {spread:e}");

    let mut s_diff = std::array::from_fn(|_| State::new(&start));
    let acc_diff = [128, -128, 64, -64].map(|dc| Acc { dc, k: Vec::new() });
    let out_diff = ctl.update(&SLOW, &mut s_diff, &acc_diff, &staggered, &mut None);
    let qd = [0.5, -0.5, 0.25, -0.25];
    let want_diff_int = apply(&g, qd.map(|q| mean_scale * ctl.step_v_diff * q));
    let want_diff_lead = apply(
        &g,
        qd.map(|q| mean_scale * ctl.step_v_diff * ctl.p_diff * q),
    );
    near(s_diff.clone().map(|s| s.i.dc), want_diff_int);
    near(
        out_diff.map(|d| d.dc),
        std::array::from_fn(|i| want_diff_int[i] + want_diff_lead[i]),
    );
    assert!(s_diff.iter().map(|s| s.i.dc).sum::<f64>().abs() <= 1e-18);
}

#[test]
fn cm_derivative_has_no_startup_kick_does_not_integrate_and_hold_floors_apply_per_mode() {
    let start = Drive {
        dc: 0.0,
        j: Vec::new(),
    };
    let g = matrix();
    let ctl = CoupledDc {
        conductance: g,
        step_v: 0.75e-3,
        step_v_diff: 0.90e-3,
        p_dc: 1.0,
        d_dc: 2.5,
        p_diff: 0.25,
        hold_cm: 1.0,
        hold_diff: 0.4,
        quant: DcQuant::Normalized,
        cm_h1: None,
        cm_all: None,
    };
    let held = std::array::from_fn(|_| (0.1875, Vec::new()));
    let mut states = std::array::from_fn(|_| State::new(&start));
    let mut prev_q_cm = None;
    let acc1 = [192, 64, 192, 64].map(|dc| Acc { dc, k: Vec::new() });
    let out1 = ctl.update(&SLOW, &mut states, &acc1, &held, &mut prev_q_cm);
    assert_eq!(prev_q_cm, Some([0.5, 0.0, 0.0]));
    let qd1 = [0.25, -0.25, 0.25, -0.25];
    let dv_int1 = std::array::from_fn(|i| 1.0 * ctl.step_v * 0.5 + 0.4 * ctl.step_v_diff * qd1[i]);
    let dv_lead1 = std::array::from_fn(|i| {
        1.0 * ctl.step_v * (1.0 * 0.5) + 0.4 * ctl.step_v_diff * 0.25 * qd1[i]
    });
    let di_int1 = apply(&g, dv_int1);
    let di_lead1 = apply(&g, dv_lead1);
    near(states.clone().map(|s| s.i.dc), di_int1);
    near(
        out1.map(|d| d.dc),
        std::array::from_fn(|i| di_int1[i] + di_lead1[i]),
    );

    let acc2 = [64, 64, 64, 64].map(|dc| Acc { dc, k: Vec::new() });
    let out2 = ctl.update(&SLOW, &mut states, &acc2, &held, &mut prev_q_cm);
    assert_eq!(prev_q_cm, Some([0.25, 0.0, 0.0]));
    let di_int2 = apply(&g, [1.0 * ctl.step_v * 0.25; 4]);
    let di_lead2 = apply(&g, [1.0 * ctl.step_v * (1.0 * 0.25 + 2.5 * -0.25); 4]);
    let int_sum = std::array::from_fn(|i| di_int1[i] + di_int2[i]);
    near(states.map(|s| s.i.dc), int_sum);
    near(
        out2.map(|d| d.dc),
        std::array::from_fn(|i| int_sum[i] + di_lead2[i]),
    );
}

#[test]
fn cm_h1_decouples_dc_and_k1_modes_and_preserves_diff_and_higher_harmonics() {
    let g4 = matrix();
    let g3 = matrix3();
    let r3 = inverse3(g3).unwrap();
    let ctl = CoupledDc {
        conductance: g4,
        step_v: 1.0e-3,
        step_v_diff: 0.9e-3,
        p_dc: 1.75,
        d_dc: 1.50,
        p_diff: 0.25,
        hold_cm: 0.35,
        hold_diff: 0.40,
        quant: DcQuant::Normalized,
        cm_h1: Some(CoupledCmH1 {
            conductance: g3,
            step_h1: 2.0e-3,
            p_h1: 1.75,
            d_h1: 1.50,
            hold_h1: 0.375,
        }),
        cm_all: None,
    };
    let start = Drive {
        dc: 1.0e-6,
        j: vec![Cx::new(1.0e-6, -0.2e-6), Cx::new(0.3e-6, 0.4e-6)],
    };
    let steps = std::array::from_fn(|_| (0.1875, vec![Cx::new(7e-8, 4e-9), Cx::new(1e-8, -2e-8)]));

    // 1. Pure CM step on all three axes (dc +128 -> q_cm=0.5, unblind=0.75; cos +128, sin -64), no startup derivative kick
    let mut s = std::array::from_fn(|_| State::new(&start));
    let mut prev = None;
    let acc1 = std::array::from_fn(|_| Acc {
        dc: 128,
        k: vec![[128, -64], [10, -20]],
    });
    let out1 = ctl.update(&SLOW, &mut s, &acc1, &steps, &mut prev);
    let q1_re = 0.5 / 0.75;
    let q1_im = 0.25 / 0.75;
    assert_eq!(prev, Some([0.5, q1_re, q1_im]));
    let want_dv1 = [
        0.35 * 1.0e-3 * 0.5,
        0.375 * 2.0e-3 * q1_re,
        0.375 * 2.0e-3 * q1_im,
    ];
    let want_di1 = apply3(&g3, want_dv1);
    let want_lead1 = apply3(&g3, want_dv1.map(|v| 1.75 * v));
    // Verify R3 * di1 recovers exact pure voltage vector want_dv1
    let recovered = apply3(&r3, want_di1);
    for k in 0..3 {
        assert!((recovered[k] - want_dv1[k]).abs() <= 1e-15);
    }
    let mut ref_k3 = State::new(&start);
    let expected_k3 = SLOW.update_by(&mut ref_k3, &acc1[0], &(0.0, steps[0].1.clone()));
    for i in 0..4 {
        assert!((s[i].i.dc - (start.dc + want_di1[0])).abs() <= 1e-15);
        assert!((out1[i].dc - (start.dc + want_di1[0] + want_lead1[0])).abs() <= 1e-15);
        near_cx(s[i].i.j[0], start.j[0] + Cx::new(want_di1[1], want_di1[2]));
        near_cx(
            out1[i].j[0],
            start.j[0] + Cx::new(want_di1[1] + want_lead1[1], want_di1[2] + want_lead1[2]),
        );
        // k=3 (index 1) must be bit-identical to frozen Slow::update_by
        assert_eq!(s[i].i.j[1], ref_k3.i.j[1]);
        assert_eq!(out1[i].j[1], expected_k3.j[1]);
    }

    // 2. Second update with zero counters: integral stays fixed, derivative kicks negatively only on out
    let zero = std::array::from_fn(|_| Acc {
        dc: 0,
        k: vec![[0, 0], [0, 0]],
    });
    let out2 = ctl.update(&SLOW, &mut s, &zero, &steps, &mut prev);
    assert_eq!(prev, Some([0.0, 0.0, 0.0]));
    let want_d_lead = apply3(&g3, want_dv1.map(|v| -1.50 * v));
    for i in 0..4 {
        assert!((s[i].i.dc - (start.dc + want_di1[0])).abs() <= 1e-15);
        assert!((out2[i].dc - (start.dc + want_di1[0] + want_d_lead[0])).abs() <= 1e-15);
        near_cx(s[i].i.j[0], start.j[0] + Cx::new(want_di1[1], want_di1[2]));
        near_cx(
            out2[i].j[0],
            start.j[0] + Cx::new(want_di1[1] + want_d_lead[1], want_di1[2] + want_d_lead[2]),
        );
    }

    // 3. Zero-DC pure k=1 keeps exact 1.0x unblind factor; heavy DC saturation clamps unblind floor at 0.4 and q_h1 to [-1, 1]
    let mut s_small = std::array::from_fn(|_| State::new(&start));
    let mut prev_small = None;
    let acc_h1_only = std::array::from_fn(|_| Acc {
        dc: 0,
        k: vec![[64, -32], [0, 0]],
    });
    ctl.update(&SLOW, &mut s_small, &acc_h1_only, &steps, &mut prev_small);
    assert_eq!(prev_small, Some([0.0, 0.25, 0.125]));
    let mut s_sat = std::array::from_fn(|_| State::new(&start));
    let mut prev_sat = None;
    let acc_sat = std::array::from_fn(|_| Acc {
        dc: 240,
        k: vec![[128, 32], [0, 0]],
    });
    ctl.update(&SLOW, &mut s_sat, &acc_sat, &steps, &mut prev_sat);
    assert_eq!(prev_sat, Some([240.0 / 256.0, 1.0, -0.125 / 0.4]));

    // 4. Pure differential k=1 error must have zero CM or DC leakage and match Slow::update_by
    let mut s_diff = std::array::from_fn(|_| State::new(&start));
    let mut s_ref: [State; 4] = std::array::from_fn(|_| State::new(&start));
    let acc_diff = [
        Acc {
            dc: 0,
            k: vec![[64, -32], [0, 0]],
        },
        Acc {
            dc: 0,
            k: vec![[-64, 32], [0, 0]],
        },
        Acc {
            dc: 0,
            k: vec![[64, -32], [0, 0]],
        },
        Acc {
            dc: 0,
            k: vec![[-64, 32], [0, 0]],
        },
    ];
    let out_diff = ctl.update(&SLOW, &mut s_diff, &acc_diff, &steps, &mut None);
    let out_ref = std::array::from_fn::<_, 4, _>(|i| {
        SLOW.update_by(&mut s_ref[i], &acc_diff[i], &(0.0, steps[i].1.clone()))
    });
    for i in 0..4 {
        assert!((s_diff[i].i.dc - start.dc).abs() <= 1e-18);
        assert!((out_diff[i].dc - start.dc).abs() <= 1e-18);
        near_cx(s_diff[i].i.j[0], s_ref[i].i.j[0]);
        near_cx(out_diff[i].j[0], out_ref[i].j[0]);
    }
}
