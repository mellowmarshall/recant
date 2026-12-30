#![doc = "Compare the public plane evaluator and the qualified designs from the built CLI."]
use recant_em3d::{
    Family, Geometry, PlaneModel,
    ReferencePlane::{KeepOut, SolidCopper},
    evaluate, evaluate_with_plane, evaluate_with_plane_model, optimize,
};
use serde_json::{Value, json};
use std::{f64::consts::TAU, process::Command};

#[test]
fn reject_overlapping_nonfinite_and_out_of_range_planes() {
    let d = Geometry {
        family: Family::Package,
        radius_m: 1.5e-3,
        width_m: 75e-6,
        thickness_m: 75e-6,
        pitch_m: 187.5e-6,
        turns: 3,
    };
    let test = |height_m, thickness_m| {
        evaluate_with_plane(
            d,
            500e6,
            SolidCopper {
                height_m,
                thickness_m,
            },
        )
    };
    for bad in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.,
        0.,
        1e-12,
        2.,
    ] {
        assert!(test(bad, 35e-6).is_err());
        assert!(test(250e-6, bad).is_err());
    }
    assert!(test(d.thickness_m / 2., 35e-6).is_err());
    assert!(test(250e-6, 35e-6).is_ok());
}

#[test]
fn chip_rejects_a_second_shield() {
    let d = Geometry {
        family: Family::Chip,
        radius_m: 600e-6,
        width_m: 50e-6,
        thickness_m: 5e-6,
        pitch_m: 75e-6,
        turns: 2,
    };
    let plane = SolidCopper {
        height_m: 250e-6,
        thickness_m: 35e-6,
    };
    assert!(evaluate_with_plane(d, 500e6, KeepOut).is_ok());
    assert_eq!(
        evaluate_with_plane(d, 500e6, plane).unwrap_err(),
        "chip geometry already includes a substrate and shield"
    );
}

#[test]
fn qualified_spirals_match_cli_and_obey_height_limits() {
    let output = Command::new(env!("CARGO_BIN_EXE_recant-em3d"))
        .arg("qualify-planes")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = data["comparisons"].as_array().unwrap();
    assert_eq!(rows.len(), 10);
    for (i, row) in rows.iter().enumerate() {
        let f = [10e6, 50e6, 100e6, 250e6, 500e6][i / 2];
        let d: Geometry = serde_json::from_value(row["keep_out"]["design"].clone()).unwrap();
        let (family, height) = [(Family::Pcb, 1.6e-3), (Family::Package, 250e-6)][i % 2];
        assert_eq!(d.family, family);
        assert_eq!(row["family"], json!(family));
        assert_eq!(row["f_hz"], f);
        assert_eq!(row["height_m"], height);
        assert_eq!(row["thickness_m"], 35e-6);
        let isolated = evaluate(d, f).unwrap();
        assert_eq!(isolated.r_plane_ohm, 0.);
        assert!(row["keep_out"].get("r_plane_ohm").is_none());
        assert_eq!(json!(isolated), row["keep_out"]);
        assert_eq!(
            json!(evaluate_with_plane(d, f, KeepOut).unwrap()),
            row["keep_out"]
        );
        let solid = |height_m| {
            evaluate_with_plane(
                d,
                f,
                SolidCopper {
                    height_m,
                    thickness_m: 35e-6,
                },
            )
            .unwrap()
        };
        let far = solid(0.25);
        for (value, reference) in [
            (far.l_h, isolated.l_h),
            (far.r_ac_ohm, isolated.r_ac_ohm),
            (far.q_eff, isolated.q_eff),
            (far.f_srf_hz, isolated.f_srf_hz),
        ] {
            assert!((value / reference - 1.).abs() < 0.001);
        }
        let mut prev = far;
        for h in [1.6e-3, 500e-6, 250e-6, 100e-6] {
            let v = solid(h);
            assert!(v.l_h > 0. && v.l_h < prev.l_h);
            assert!(v.r_plane_ohm > prev.r_plane_ohm);
            assert!(v.q_eff > 0. && v.q_eff < prev.q_eff);
            assert!(v.f_srf_hz > isolated.f_srf_hz);
            let contact = if family == Family::Package {
                0.02
            } else {
                0.01
            };
            let radiation = isolated.r_ac_ohm - isolated.r_ac_cu_ohm - contact;
            let series = v.r_ac_cu_ohm + contact + radiation + v.r_plane_ohm;
            assert!((v.r_ac_ohm / series - 1.).abs() < 1e-12);
            let shunt = v.g_loss_s * (series.powi(2) + (TAU * f * v.l_h).powi(2));
            let heat = 0.01_f64.powi(2) * (series - radiation + shunt);
            assert!((v.loss_w / heat - 1.).abs() < 1e-12);
            let copper = |rise| 1. + 0.00393 * (5. + rise);
            let ratio = copper(v.delta_t_k) / copper(isolated.delta_t_k);
            assert!((v.r_dc_ohm / isolated.r_dc_ohm - ratio).abs() < 1e-9);
            let resonance =
                ((1. - series.powi(2) * v.c_p_f / v.l_h) / (v.l_h * v.c_p_f)).sqrt() / TAU;
            assert!((v.f_srf_hz / resonance - 1.).abs() < 1e-12);
            assert!((v.delta_t_k / (v.loss_w * v.theta_k_w) - 1.).abs() < 1e-12);
            if h == height {
                assert_eq!(json!(v), row["solid_copper"]);
                if f == 500e6 {
                    if family == Family::Package {
                        assert!((isolated.q_eff - 117.).abs() < 1.);
                        assert!((50.0..=65.).contains(&v.q_eff));
                    } else {
                        assert!(v.q_eff > 130.);
                    }
                }
            }
            prev = v;
        }
    }
}

#[test]
fn dodd_deeds_matches_leontovich_in_strong_screening_and_unlocks_weak_screening() {
    let mut pkg_10m = None;
    for f in [10e6, 50e6, 100e6, 500e6] {
        for search in optimize(f).unwrap() {
            let height_m = match search.family {
                Family::Package => 250e-6,
                Family::Pcb => 1.6e-3,
                _ => continue,
            };
            let best = search.best.unwrap();
            let design = best.design;
            if f == 10e6 && search.family == Family::Package {
                pkg_10m = Some(best);
            }
            let plane = SolidCopper {
                height_m,
                thickness_m: 35e-6,
            };
            let dd = evaluate_with_plane_model(design, f, plane, PlaneModel::DoddDeeds).unwrap();
            let leo = evaluate_with_plane_model(design, f, plane, PlaneModel::Leontovich).unwrap();
            let l_err = (leo.l_h / dd.l_h - 1.0).abs();
            let r_err = (leo.r_plane_ohm / dd.r_plane_ohm - 1.0).abs();
            assert!(
                l_err <= 0.0005,
                "{:?} {f} Hz L diff {l_err:.6} exceeds 0.05%",
                search.family
            );
            assert!(
                r_err <= 0.031,
                "{:?} {f} Hz R diff {r_err:.6} exceeds 3.1%",
                search.family
            );
        }
    }
    let pkg_10m = pkg_10m.unwrap();
    for thickness_m in [1e-6, 10e-9] {
        let plane = SolidCopper {
            height_m: 250e-6,
            thickness_m,
        };
        assert!(
            evaluate_with_plane_model(pkg_10m.design, 10e6, plane, PlaneModel::Leontovich).is_err()
        );
        let dd = evaluate_with_plane(pkg_10m.design, 10e6, plane).unwrap();
        assert!(dd.l_h > 0.0 && dd.l_h < pkg_10m.l_h);
        assert!(dd.r_plane_ohm > 0.0 && dd.r_plane_ohm.is_finite());
        assert!(dd.q_eff > 0.0 && dd.q_eff < pkg_10m.q_eff);
    }
    for f in [1e6, 500e3] {
        let pkg = optimize(f)
            .unwrap()
            .into_iter()
            .find(|s| s.family == Family::Package)
            .unwrap()
            .best
            .unwrap();
        let plane = SolidCopper {
            height_m: 250e-6,
            thickness_m: 35e-6,
        };
        assert!(evaluate_with_plane_model(pkg.design, f, plane, PlaneModel::Leontovich).is_err());
        let dd = evaluate_with_plane(pkg.design, f, plane).unwrap();
        assert!(dd.l_h > 0.0 && dd.l_h < pkg.l_h);
        assert!(dd.r_plane_ohm > 0.0 && dd.r_plane_ohm.is_finite());
        assert!(dd.q_eff > 0.0 && dd.q_eff < pkg.q_eff);
    }
}
