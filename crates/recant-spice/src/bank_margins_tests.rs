use super::*;

#[test]
fn a_sign_margin_is_the_crossing_else_the_largest_error() {
    let c = [(2.0, 0.001), (5.0, 0.004), (20.0, 0.03)];
    assert!((side(&c, 0.0025) - 3.5).abs() < 1e-12);
    assert_eq!(side(&c, 0.05), 20.0);
    assert_eq!(side(&[], 0.05), 0.0);
}

#[test]
fn a_margin_is_the_smaller_sign_rounded_to_a_tenth() {
    let up = [(2.0, 0.001), (5.0, 0.004)];
    let down = [(2.0, 0.002), (5.0, 0.005)];
    let (k, p, a) = derive(5, [&up, &down, &up, &[(2.0, 0.0), (20.0, 0.0)]], 0.003);
    assert_eq!(k, 5);
    assert!((p - 3.0).abs() < 1e-12, "{p}");
    assert!((a - 0.04).abs() < 1e-12, "{a}");
    assert_eq!(round1(2.0 - 1e-12), 2.0);
    assert_eq!(round1(4.26), 4.3);
    assert_eq!(round1(4.24), 4.2);
}

#[test]
fn the_smaller_set_takes_each_margin_alone() {
    let a: Set = [
        (3, 2.0, 0.03),
        (5, 4.0, 0.05),
        (7, 9.0, 0.1),
        (9, 30.0, 0.2),
    ];
    let b: Set = [
        (3, 1.5, 0.04),
        (5, 5.0, 0.04),
        (7, 9.0, 0.1),
        (9, 35.0, 0.1),
    ];
    let s = smaller(&a, &b);
    assert_eq!(
        s,
        [
            (3, 1.5, 0.03),
            (5, 4.0, 0.04),
            (7, 9.0, 0.1),
            (9, 30.0, 0.1)
        ]
    );
}

#[test]
fn the_joint_share_is_the_largest_firm_step() {
    let cases = [(0.05, 0.2), (0.1, 0.949), (0.15, 0.951), (0.2, 1.01)];
    assert_eq!(joint_share(&cases), Some((0.1, 0.949)));
    assert_eq!(not_firm(&cases), vec![(0.15, 0.951)]);
    assert_eq!(joint_share(&[(0.05, 1.2)]), None);
    assert_eq!(joint_share(&[(0.05, FIRM)]), Some((0.05, 0.95)));
    assert_eq!(FIRM, 0.95);
    assert_eq!(joint_share(&[(0.2, 0.9), (0.1, 0.3)]), Some((0.2, 0.9)));
    assert!(not_firm(&[(0.2, 0.9), (0.25, 1.0001), (0.3, FIRM)]).is_empty());
    assert!(((1.0 - FIRM) / (0.996 - 0.995) - 50.0).abs() < 1e-6);
}

#[test]
fn a_curve_keeps_one_sign_by_size_and_a_set_takes_each_harmonics_curves() {
    let c = curve(&[-5.0, -2.0, 2.0, 5.0, 10.0], 1.0, &|e| e * 1e-3);
    assert_eq!(c, vec![(2.0, 2e-3), (5.0, 5e-3), (10.0, 1e-2)]);
    let m = curve(&[-5.0, -2.0, 2.0], -1.0, &|e| -e * 1e-3);
    assert_eq!(m, vec![(2.0, 2e-3), (5.0, 5e-3)]);
    let cs: Curves = std::array::from_fn(|i| {
        let s = 10f64.powi(-(i as i32));
        let ph = vec![(2.0, 2.0 * s), (10.0, 10.0 * s)];
        let am = vec![(5.0, 0.0), (20.0, 0.0)];
        [ph.clone(), ph, am.clone(), am]
    });
    let set = set_at(&cs, 0.5);
    assert_eq!(set[0], (3, 0.5, 0.2));
    assert_eq!(set[1], (5, 5.0, 0.2));
    assert_eq!(set[2], (7, 10.0, 0.2));
}

#[test]
fn the_resolution_is_the_residual_from_the_line() {
    let x = [0.01, 0.02, 0.03, 0.04];
    assert!(fit_residual(&x, &x.map(|a| -3.0 * a)) < 1e-15);
    let mut y = x.map(|a| -3.0 * a);
    y[2] += 1e-6;
    let r = fit_residual(&x, &y);
    assert!(r > 0.5e-6 && r < 1e-6, "{r}");
}

fn design(p: crate::bank::Pick) -> Design {
    use crate::bank::{C_REF, Load, QModel};
    let l = |c| Load { c, tau: 1e-11 };
    Design::new(p, (l(C_REF), l(0.0)), QModel::Equal)
}

#[test]
fn each_pick_takes_its_own_device_not_lvt() {
    use crate::bank::PICKS;
    assert_eq!(of_design(&design(PICKS[0])), &SRAM_070);
    assert_eq!(of_design(&design(PICKS[1])), &SRAM_060);
    assert_eq!(of(Flavor::Sram, 0.70), Some(&SRAM_070));
    assert_eq!(of(Flavor::Sram, 0.6005), Some(&SRAM_060));
    assert!(of(Flavor::Sram, 0.65).is_none() && of(Flavor::Sram, 0.702).is_none());
    for d in [LVT_070].iter().chain(&READING_C) {
        assert!((d.even + d.worst - 1.0).abs() < 1e-12, "{d:?}");
        assert!(d.worst <= 1.0 && d.joint > 0.0, "{d:?}");
    }
    for (i, d) in [SRAM_070, SRAM_060].iter().enumerate() {
        assert_eq!(d.joint, crate::bank_anchor::PRIMARY_JOINT_SHARE);
        assert_eq!(d.even, crate::bank_anchor::FROZEN_EVEN_BUDGET[i]);
        assert!(d.worst <= FIRM && d.even + d.worst > 1.0, "{d:?}");
    }
}

#[test]
fn reading_d_is_looser_than_the_own_unit_and_its_budgets_are_separate() {
    for (((d, own), hybrid), edge) in READING_D
        .iter()
        .zip([&SRAM_070, &SRAM_060])
        .zip(crate::steady_lvt::HYBRID_D)
        .zip(crate::steady_lvt::AS_WRITTEN_D)
    {
        assert_eq!((d.flavor, d.vdd), (own.flavor, own.vdd));
        for (((a, b), h), e) in d.set.iter().zip(own.set).zip(hybrid.set).zip(edge.set) {
            assert!(a.0 == b.0 && a.1 >= b.1 && a.2 >= b.2, "{a:?} {b:?}");
            assert!(
                a.1 >= h.1 && a.2 >= h.2 && e.1 < b.1 && e.2 < b.2,
                "{a:?} {h:?}"
            );
        }
        assert!(d.joint == 0.15 && d.worst <= FIRM && d.even == 1.0, "{d:?}");
    }
    assert_eq!(
        READING_D[0].set,
        [
            (3, 6.4, 0.05),
            (5, 13.9, 0.20),
            (7, 34.6, 0.20),
            (9, 45.0, 0.20)
        ]
    );
    assert_eq!(
        READING_D[1].set,
        [
            (3, 9.0, 0.05),
            (5, 18.4, 0.20),
            (7, 45.0, 0.20),
            (9, 45.0, 0.20)
        ]
    );
    assert_eq!((READING_D[0].worst, READING_D[1].worst), (0.330, 0.195));
    assert_eq!(ABSOLUTE_SHARE, LVT_070.even);
    assert_eq!(crate::steady_lvt::END_EFFECT_LVT.even, 0.34);
}

#[test]
fn the_steady_sets_are_pinned_and_the_end_effect_kept() {
    let pin = |d: &Device| (d.set, d.joint, d.worst, d.even);
    assert_eq!(
        pin(&SRAM_070),
        (
            [
                (3, 2.0, 0.017),
                (5, 4.2, 0.034),
                (7, 11.1, 0.077),
                (9, 35.6, 0.20)
            ],
            0.15,
            0.728,
            0.50
        )
    );
    assert_eq!(
        pin(&SRAM_060),
        (
            [
                (3, 2.0, 0.026),
                (5, 3.8, 0.044),
                (7, 11.6, 0.081),
                (9, 38.5, 0.20)
            ],
            0.15,
            0.607,
            0.45
        )
    );
    assert_eq!(
        pin(&END_EFFECT[0]),
        (
            [
                (3, 2.0, 0.003),
                (5, 2.5, 0.017),
                (7, 2.1, 0.20),
                (9, 5.7, 0.126)
            ],
            0.05,
            0.608,
            0.392
        )
    );
    assert_eq!(
        pin(&END_EFFECT[1]),
        (
            [
                (3, 2.0, 0.011),
                (5, 3.1, 0.044),
                (7, 5.4, 0.123),
                (9, 15.4, 0.20)
            ],
            0.15,
            0.902,
            0.098
        )
    );
    assert_eq!(
        (END_EFFECT_D[0].set[2], END_EFFECT_D[1].set[2]),
        ((7, 23.6, 0.20), (7, 43.5, 0.20))
    );
    assert_eq!(
        (END_EFFECT_D[0].worst, END_EFFECT_D[1].worst),
        (0.545, 0.266)
    );
    assert_eq!(
        (END_EFFECT_D[0].set[1], END_EFFECT_D[1].set[0]),
        ((5, 12.7, 0.182), (3, 8.9, 0.05))
    );
    assert!(
        END_EFFECT
            .iter()
            .chain(&END_EFFECT_D)
            .all(|d| d.flavor == Flavor::Sram)
    );
    assert_eq!(END_EFFECT.map(|d| d.vdd), [0.70, 0.60]);
}

#[test]
#[should_panic(expected = "no derived margins")]
fn a_pick_without_a_device_is_refused() {
    let p = crate::bank::Pick {
        name: "5 MHz, SRAM 0.65 V",
        f: 5e6,
        vdd: 0.65,
    };
    of_design(&design(p));
}

#[test]
fn lvt_is_383s_set_and_budget() {
    let d = of(Flavor::Lvt, 0.70).unwrap();
    assert_eq!(d.set, crate::bank_margin::DERIVED);
    assert_eq!((d.joint, d.worst, d.even), (0.15, 0.637, 0.363));
    assert!((d.even + d.worst - 1.0).abs() < 1e-12);
    assert!(of(Flavor::Lvt, 0.60).is_none());
    assert_eq!(margin_in(&d.set, 7), (0.099, 11.0));
    assert_eq!(margin_in(&d.set, 1), (0.02, 2.0));
}
