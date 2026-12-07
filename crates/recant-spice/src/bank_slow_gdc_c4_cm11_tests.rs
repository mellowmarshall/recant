use super::*;
use crate::bank_slow::{ROTATIONS, SLOW, STROBES, strobe};
use crate::bank_slow_gdc_modes::{CM11_HARMS, inverse_n};
use std::f64::consts::PI;

fn matrix4() -> [[f64; 4]; 4] {
    std::array::from_fn(|i| {
        std::array::from_fn(|j| [0.780e-3, -0.203e-3, 0.017e-3, -0.261e-3][(j + 4 - i) % 4])
    })
}

fn matrix11() -> [[f64; 11]; 11] {
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            if i == j {
                500e-6 + 40e-6 * i as f64
            } else if (i + j) % 2 == 0 {
                -15e-6
            } else {
                8e-6
            }
        })
    })
}

fn near_cx(a: Cx, b: Cx) {
    assert!(
        (a.re - b.re).abs() <= 1e-12 * b.re.abs().max(1.0)
            && (a.im - b.im).abs() <= 1e-12 * b.im.abs().max(1.0),
        "{a:?} != {b:?}"
    );
}

#[test]
fn dealias_matrices_invert_strobe_harmonic_correlation() {
    let (c_cos_inv, c_sin_inv) = dealias_matrices();
    let sg = |x: f64| if x >= 0.0 { 1.0 } else { -1.0 };
    let slots = (ROTATIONS * STROBES) as f64;
    let scale = 2.0 / PI;
    for (idx, &k_err) in CM11_HARMS.iter().enumerate() {
        let mut q_re = [0.0; 5];
        let mut q_im = [0.0; 5];
        for r in 0..ROTATIONS {
            for j in 0..STROBES {
                let th = strobe(r, j);
                let e_re = (k_err as f64 * th).cos();
                let e_im = (k_err as f64 * th).sin();
                for (h, &kh) in CM11_HARMS.iter().enumerate() {
                    q_re[h] += e_re * sg((kh as f64 * th).cos()) / (slots * scale);
                    q_im[h] += e_im * sg((kh as f64 * th).sin()) / (slots * scale);
                }
            }
        }
        let d_re = apply_n(&c_cos_inv, q_re);
        let d_im = apply_n(&c_sin_inv, q_im);
        for h in 0..5 {
            let want = if h == idx { 1.0 } else { 0.0 };
            assert!(
                (d_re[h] - want).abs() < 1e-12,
                "re k={k_err} h={h}: {}",
                d_re[h]
            );
            assert!(
                (d_im[h] - want).abs() < 1e-12,
                "im k={k_err} h={h}: {}",
                d_im[h]
            );
        }
    }
}

#[test]
fn cm11_decouples_all_eleven_channels_with_diagonal_harmonic_lead() {
    let g4 = matrix4();
    let g11 = matrix11();
    let r11 = inverse_n(g11).unwrap();
    let lead = std::array::from_fn(|k| 100e-6 * (k + 2) as f64);
    let ctl = CoupledDc {
        conductance: g4,
        step_v: 1.0e-3,
        step_v_diff: 0.7e-3,
        p_dc: 0.0,
        d_dc: 0.0,
        p_diff: 0.0,
        hold_cm: 0.0,
        hold_diff: 0.0,
        quant: DcQuant::Normalized,
        cm_h1: None,
        cm_all: Some(CoupledCm11 {
            conductance: g11,
            lead_conductance: lead,
            step_h: 1.5e-3,
            p_h: 1.5,
            hold_h: 0.0,
            diff_h_gain: 2.5,
        }),
    };
    let start = Drive {
        dc: 1.0e-6,
        j: vec![Cx::new(1.0e-6, -0.5e-6); 5],
    };
    let steps = std::array::from_fn(|_| (0.1875, vec![Cx::new(5e-8, 2e-9); 5]));
    let mut s = std::array::from_fn(|_| State::new(&start));
    let mut prev = None;
    let acc = std::array::from_fn(|_| Acc {
        dc: 128,
        k: vec![[64, -32], [-32, 16], [16, -8], [-8, 4], [4, -2]],
    });
    let out = ctl.update(&SLOW, &mut s, &acc, &steps, &mut prev);

    let (c_cos_inv, c_sin_inv) = dealias_matrices();
    let q_re = apply_n(
        &c_cos_inv,
        [64.0, -32.0, 16.0, -8.0, 4.0].map(|v| v / 256.0),
    );
    let q_im = apply_n(&c_sin_inv, [32.0, -16.0, 8.0, -4.0, 2.0].map(|v| v / 256.0));
    let unblind = 0.75;
    let mut dv = [0.0; 11];
    dv[0] = 0.1875 * 1.0e-3 * 0.5;
    for h in 0..5 {
        dv[1 + 2 * h] = 0.1875 * 1.5e-3 * (q_re[h] / unblind).clamp(-1.0, 1.0);
        dv[2 + 2 * h] = 0.1875 * 1.5e-3 * (q_im[h] / unblind).clamp(-1.0, 1.0);
    }
    let want_di = apply_n(&g11, dv);
    let mut actual_di = [0.0; 11];
    actual_di[0] = s[0].i.dc - start.dc;
    for h in 0..5 {
        actual_di[1 + 2 * h] = s[0].i.j[h].re - start.j[h].re;
        actual_di[2 + 2 * h] = s[0].i.j[h].im - start.j[h].im;
    }
    let recovered = apply_n(&r11, actual_di);
    for k in 0..11 {
        assert!((recovered[k] - dv[k]).abs() <= 1e-15);
    }
    for i in 0..4 {
        assert!((s[i].i.dc - (start.dc + want_di[0])).abs() <= 1e-15);
        assert!((out[i].dc - s[i].i.dc).abs() <= 1e-18);
        for h in 0..5 {
            let di_h = Cx::new(want_di[1 + 2 * h], want_di[2 + 2 * h]);
            let lead_h = Cx::new(
                lead[2 * h] * 1.5 * dv[1 + 2 * h],
                lead[2 * h + 1] * 1.5 * dv[2 + 2 * h],
            );
            near_cx(s[i].i.j[h], start.j[h] + di_h);
            near_cx(out[i].j[h], s[i].i.j[h] + lead_h);
        }
    }
}

#[test]
fn cm11_preserves_modal_separation_under_staggered_hold() {
    let g4 = matrix4();
    let g11 = matrix11();
    let lead = [200e-6; 10];
    let ctl = CoupledDc {
        conductance: g4,
        step_v: 1.0e-3,
        step_v_diff: 0.7e-3,
        p_dc: 0.0,
        d_dc: 0.0,
        p_diff: 0.0,
        hold_cm: 0.0,
        hold_diff: 0.0,
        quant: DcQuant::Normalized,
        cm_h1: None,
        cm_all: Some(CoupledCm11 {
            conductance: g11,
            lead_conductance: lead,
            step_h: 1.5e-3,
            p_h: 1.5,
            hold_h: 0.0,
            diff_h_gain: 2.5,
        }),
    };
    let start = Drive {
        dc: 0.0,
        j: vec![Cx::default(); 5],
    };
    let staggered =
        [1.0, 0.1875, 1.0, 0.1875].map(|sc| (sc, vec![Cx::new(sc * 4e-8, sc * 2e-9); 5]));
    let acc_diff = [
        Acc {
            dc: 0,
            k: vec![[64, -32], [32, 16], [0, 0], [-16, 8], [8, -4]],
        },
        Acc {
            dc: 0,
            k: vec![[-64, 32], [-32, -16], [0, 0], [16, -8], [-8, 4]],
        },
        Acc {
            dc: 0,
            k: vec![[64, -32], [32, 16], [0, 0], [-16, 8], [8, -4]],
        },
        Acc {
            dc: 0,
            k: vec![[-64, 32], [-32, -16], [0, 0], [16, -8], [-8, 4]],
        },
    ];
    let mut s = std::array::from_fn(|_| State::new(&start));
    let out = ctl.update(&SLOW, &mut s, &acc_diff, &staggered, &mut None);
    for i in 0..4 {
        assert!(s[i].i.dc.abs() <= 1e-18);
        assert!(out[i].dc.abs() <= 1e-18);
    }
    for h in 0..5 {
        let sum_int = (0..4).fold(Cx::default(), |a, i| a + s[i].i.j[h]);
        let sum_out = (0..4).fold(Cx::default(), |a, i| a + out[i].j[h]);
        assert!(sum_int.abs() <= 1e-18, "h={h} int cm leak {sum_int:?}");
        assert!(sum_out.abs() <= 1e-18, "h={h} out cm leak {sum_out:?}");
    }
    assert!(s[0].i.j[0].abs() > 1e-8);
    near_cx(out[0].j[0], s[0].i.j[0].scale(1.0 + SLOW.p));
}

#[test]
fn cm11_asymmetric_diff_clamp_has_zero_cm_leak_and_validate_fails_closed() {
    let g4 = matrix4();
    let g11 = matrix11();
    let base_cm = CoupledCm11 {
        conductance: g11,
        lead_conductance: [200e-6; 10],
        step_h: 1.5e-3,
        p_h: 1.5,
        hold_h: 0.0,
        diff_h_gain: 2.5,
    };
    let ctl = CoupledDc {
        conductance: g4,
        step_v: 1.0e-3,
        step_v_diff: 0.7e-3,
        p_dc: 0.0,
        d_dc: 0.0,
        p_diff: 0.0,
        hold_cm: 0.0,
        hold_diff: 0.0,
        quant: DcQuant::Normalized,
        cm_h1: None,
        cm_all: Some(base_cm),
    };
    assert!(ctl.validate(5).is_ok());
    assert!(ctl.validate(4).is_err());
    let mut both = ctl;
    both.cm_h1 = Some(CoupledCmH1 {
        conductance: [[1e-4; 3]; 3],
        step_h1: 1e-3,
        p_h1: 0.0,
        d_h1: 0.0,
        hold_h1: 0.0,
    });
    assert!(both.validate(5).is_err());
    let mut bad = ctl;
    bad.cm_all = Some(CoupledCm11 {
        step_h: 0.0,
        ..base_cm
    });
    assert!(bad.validate(5).is_err());
    bad.cm_all = Some(CoupledCm11 {
        hold_h: 1.1,
        ..base_cm
    });
    assert!(bad.validate(5).is_err());
    bad.cm_all = Some(CoupledCm11 {
        diff_h_gain: -0.1,
        ..base_cm
    });
    assert!(bad.validate(5).is_err());
    bad.cm_all = Some(CoupledCm11 {
        lead_conductance: [0.0; 10],
        ..base_cm
    });
    assert!(bad.validate(5).is_err());

    let start = Drive {
        dc: 0.0,
        j: vec![Cx::default(); 5],
    };
    let steps = std::array::from_fn(|_| (1.0, vec![Cx::new(4e-8, 2e-9); 5]));
    let acc_asym = [
        Acc {
            dc: 0,
            k: vec![[256, -256]; 5],
        },
        Acc {
            dc: 0,
            k: vec![[-128, 128]; 5],
        },
        Acc {
            dc: 0,
            k: vec![[-64, 64]; 5],
        },
        Acc {
            dc: 0,
            k: vec![[-64, 64]; 5],
        },
    ];
    let mut s = std::array::from_fn(|_| State::new(&start));
    let out = ctl.update(&SLOW, &mut s, &acc_asym, &steps, &mut None);
    for h in 0..5 {
        let sum_int = (0..4).fold(Cx::default(), |a, i| a + s[i].i.j[h]);
        let sum_out = (0..4).fold(Cx::default(), |a, i| a + out[i].j[h]);
        assert!(sum_int.abs() <= 1e-18, "h={h} asym int leak {sum_int:?}");
        assert!(sum_out.abs() <= 1e-18, "h={h} asym out leak {sum_out:?}");
    }
}

#[test]
fn cm11_dc_pd_lead_applies_column_zero_without_harmonic_to_dc_lead_kick() {
    let g4 = matrix4();
    let g11 = matrix11();
    let lead = [200e-6; 10];
    let ctl = CoupledDc {
        conductance: g4,
        step_v: 1.0e-3,
        step_v_diff: 0.7e-3,
        p_dc: 1.5,
        d_dc: 0.5,
        p_diff: 0.0,
        hold_cm: 0.0,
        hold_diff: 0.0,
        quant: DcQuant::Normalized,
        cm_h1: None,
        cm_all: Some(CoupledCm11 {
            conductance: g11,
            lead_conductance: lead,
            step_h: 1.5e-3,
            p_h: 1.5,
            hold_h: 0.0,
            diff_h_gain: 2.5,
        }),
    };
    let start = Drive {
        dc: 0.0,
        j: vec![Cx::default(); 5],
    };
    let steps = std::array::from_fn(|_| (1.0, vec![Cx::new(4e-8, 0.0); 5]));
    let mut s = std::array::from_fn(|_| State::new(&start));
    let mut prev = Some([0.25, 0.0, 0.0]);
    let acc = std::array::from_fn(|_| Acc {
        dc: 128,
        k: vec![[64, 0], [0, 0], [0, 0], [0, 0], [0, 0]],
    });
    let out = ctl.update(&SLOW, &mut s, &acc, &steps, &mut prev);
    let dv_dc_lead = 1.0e-3 * (1.5 * 0.5 + 0.5 * (0.5 - 0.25));
    assert!(((out[0].dc - s[0].i.dc) - g11[0][0] * dv_dc_lead).abs() <= 1e-18);
    let (c_cos_inv, _) = dealias_matrices();
    let q_re = apply_n(&c_cos_inv, [0.25, 0.0, 0.0, 0.0, 0.0]);
    for h in 0..5 {
        let q11_re = (q_re[h] / 0.75).clamp(-1.0, 1.0);
        let want_re = lead[2 * h] * 1.5e-3 * 1.5 * q11_re + g11[1 + 2 * h][0] * dv_dc_lead;
        let want_im = g11[2 + 2 * h][0] * dv_dc_lead;
        near_cx(out[0].j[h] - s[0].i.j[h], Cx::new(want_re, want_im));
    }
}
