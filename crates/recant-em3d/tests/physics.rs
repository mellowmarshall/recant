#![doc = "Field, loss, electrothermal and geometry checks."]
use recant_em3d::{
    Family, Geometry, Loop, Stack, Winding, evaluate, inductance, skin_depth, solve_stack,
    solve_winding, thermal_validation,
};
use std::f64::consts::PI;

#[test]
fn wheeler_and_skin_depth() {
    let radius = 0.01;
    let pitch = 0.001;
    let turns: Vec<_> = (0..20)
        .map(|i| Loop {
            radius,
            wire: 0.0004,
            z: i as f64 * pitch,
        })
        .collect();
    let r = radius / 0.0254;
    let height = 20. * pitch / 0.0254;
    let wheeler = r * r * 400. / (9. * r + 10. * height) * 1e-6;
    let neumann = inductance(&turns).unwrap();
    assert!((neumann / 5.212826710510081e-6 - 1.).abs() < 1e-12);
    assert!((neumann / wheeler - 1. + 0.04005796125956851).abs() < 1e-12);
    let ring = turns[0];
    let exact = 4e-7 * PI * radius * ((8. * radius / ring.wire).ln() - 2.);
    assert!((inductance(&[ring]).unwrap() / exact - 1.).abs() < 1e-12);
    let delta = skin_depth(1e6, 20.).unwrap();
    assert!((delta * 1e6 - 66.0855).abs() < 0.001);
    assert!((skin_depth(100e6, 20.).unwrap() / delta - 0.1).abs() < 1e-12);
    assert!(skin_depth(1e6, 65.).unwrap() > delta);
    assert!(inductance(&[ring, ring]).is_err());
}

fn ferrite() -> Winding {
    Winding {
        core: "RM6I".into(),
        material: "ferroxcube_3f4".into(),
        turns: 16,
        air_gap_mm: 0.25,
        strand_diam_mm: 0.0398,
        strands: 45,
        standoff_mm: 0.4,
        freq_hz: 2.5e6,
        v_ac_rms_v: 1.,
        ambient_c: 95.,
        air_radius_mm: 7.5,
        air_length_mm: 12.,
        bobbin_sections: 2,
        worst_case_core_loss: false,
        tan_delta_ins: 0.008,
    }
}
#[test]
fn steinmetz_and_copper_loss() {
    let mut d = ferrite();
    let low = solve_winding(&d).unwrap();
    assert!(low.r_ac_cu_ohm > low.r_dc_ohm && low.r_diel_ohm > 0.);
    assert!((low.r_ac_ohm - low.r_ac_cu_ohm - low.r_core_ohm - low.r_diel_ohm).abs() < 1e-12);
    d.v_ac_rms_v = 150.;
    let high = solve_winding(&d).unwrap();
    assert!(high.r_core_ohm > 2. * low.r_core_ohm);
    assert!(high.delta_t_k < 80.);
    d.v_ac_rms_v = 500.;
    assert!(solve_winding(&d).is_err());
}
#[test]
fn rm_datasheets_and_winding_packing() {
    let mut d = Winding {
        turns: 20,
        air_gap_mm: 0.,
        strand_diam_mm: 0.2546,
        strands: 1,
        standoff_mm: 0.,
        freq_hz: 1e5,
        ambient_c: 25.,
        bobbin_sections: 1,
        ..ferrite()
    };
    for (name, al) in [("RM6I", 1250.), ("RM8I", 1700.)] {
        d.core = name.into();
        let v = solve_winding(&d).unwrap();
        assert!((v.l_h * 1e9 / 400. / al - 1.).abs() < 0.025);
    }
    let mut d = Winding {
        core: "RM8I".into(),
        material: "ferroxcube_4c65".into(),
        turns: 36,
        air_gap_mm: 1.5,
        strand_diam_mm: 0.035,
        strands: 60,
        ambient_c: 25.,
        freq_hz: 1e6,
        ..ferrite()
    };
    let split = solve_winding(&d).unwrap();
    d.bobbin_sections = 1;
    let single = solve_winding(&d).unwrap();
    assert!(single.c_p_f > 1.5 * split.c_p_f);
    assert!(split.f_srf_hz > 1.2 * single.f_srf_hz);
    d.turns = 500;
    assert!(solve_winding(&d).is_err());
}
#[test]
fn exact_uniform_slab_and_nonlinear_silicon() {
    let d = Stack {
        tiers: 1,
        p_circ_per_tier_w: 0.,
        p_active_per_tier_w: 1.5,
        p_leak_ref_per_tier_w: 0.,
        hotspot_ratio: 1.,
        ..Stack::default()
    };
    let flux = d.p_active_per_tier_w / (d.die_side_mm * 1e-3).powi(2);
    let bottom = flux * (1. / d.h_sink_w_m2k + 150e-6 / 385.);
    let temp = bottom + d.ambient_c + 273.15;
    let top = (temp.powf(-0.3)
        - 0.3 * flux * d.si_thick_um * 1e-6 / (2. * 148. * 300f64.powf(1.3)))
    .powf(-1. / 0.3)
        - 273.15
        - d.ambient_c;
    for n in [1, 4, 8] {
        let v = solve_stack(&d, n).unwrap();
        assert!((v.max_dt_k - top).abs() < 1e-8);
        assert!((v.tier_mean_dt_k[0] - 0.5 * (bottom + top)).abs() < 1e-8);
        assert!((v.total_power_w - d.p_active_per_tier_w).abs() < 1e-10);
    }
}
#[test]
fn hotspot_mesh_lumped_and_runaway() {
    let v = thermal_validation().unwrap();
    assert!((v["uniform_1d_max_err_pct"].as_f64().unwrap() - 0.038).abs() < 0.0005);
    assert!(
        (v["thermal_mesh_convergence"]["max_mesh_err_pct"]
            .as_f64()
            .unwrap()
            - 0.4568)
            .abs()
            < 0.00005
    );
    let one = solve_stack(&Stack::default(), 6).unwrap();
    let two = solve_stack(
        &Stack {
            dual_sided_cooling: true,
            ..Stack::default()
        },
        6,
    )
    .unwrap();
    assert!(two.max_dt_k < one.max_dt_k);
    assert!(one.tier_mean_dt_k[9] > one.tier_mean_dt_k[0]);
    assert!(one.residual_k < 1e-4);
}
#[test]
fn rejects_nonphysical_inputs() {
    let d = Geometry {
        family: Family::Air,
        radius_m: 0.015,
        width_m: 1e-3,
        thickness_m: 1e-3,
        pitch_m: 1.5e-3,
        turns: 16,
    };
    assert!(evaluate(d, 5e8).is_err());
    assert!(
        evaluate(
            Geometry {
                pitch_m: d.width_m,
                ..d
            },
            1e6
        )
        .is_err()
    );
    assert!(
        solve_stack(
            &Stack {
                tiers: 17,
                ..Stack::default()
            },
            6
        )
        .is_err()
    );
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0., -1.] {
        assert!(evaluate(Geometry { radius_m: x, ..d }, 1e6).is_err());
        assert!(skin_depth(x, 25.).is_err());
        assert!(evaluate(d, x).is_err());
        assert!(
            solve_stack(
                &Stack {
                    si_thick_um: x,
                    ..Stack::default()
                },
                6
            )
            .is_err()
        );
        assert!(
            solve_winding(&Winding {
                strand_diam_mm: x,
                ..ferrite()
            })
            .is_err()
        );
    }
}
