#![doc = "Input validation and precision boundaries shared by all signoff formats."]

use recant_viz::signoff_dashboard::SignoffDashboard;
use recant_viz::sobol_tornado_svg::{SobolWorkload, render_sobol_tornado_svg};
use recant_viz::thermal_bifurcation_svg::{
    Stability, ThermalBifurcation, render_thermal_bifurcation_svg,
};

fn reject_sobol(change: impl FnOnce(&mut Vec<SobolWorkload>)) {
    let mut d = SignoffDashboard::demo();
    change(&mut d.workloads);
    assert!(render_sobol_tornado_svg(&d.workloads).is_err());
    assert!(d.render().is_err());
}

fn reject_thermal(change: impl FnOnce(&mut ThermalBifurcation)) {
    let mut d = SignoffDashboard::demo();
    change(&mut d.thermal);
    assert!(render_thermal_bifurcation_svg(&d.thermal).is_err());
    assert!(d.render().is_err());
}

#[test]
fn named_series_must_be_unique_bounded_and_printable() {
    reject_sobol(Vec::clear);
    reject_sobol(|w| w[0].factors.clear());
    reject_sobol(|w| w.push(w[1].clone()));
    reject_sobol(|w| w[0].factors[2].factor = w[0].factors[3].factor);
    reject_sobol(|w| w.resize(65, w[0].clone()));
    reject_thermal(|t| t.curves.clear());
    reject_thermal(|t| t.curves[0].points.clear());
    reject_thermal(|t| t.curves[0].tiers = 4);
    reject_thermal(|t| t.curves[0].tiers = 0);
    reject_thermal(|t| t.curves[0].tiers = 3);
    reject_thermal(|t| {
        let points = &mut t.curves[0].points;
        points.resize(4097, points[0]);
    });
    for bad in ["", " ", "x\0", "y\u{ffff}", "\u{fffe}", "a\rb", "a\tb"] {
        reject_sobol(|w| w[0].name = bad.into());
        reject_thermal(|t| t.label = bad.into());
        let mut d = SignoffDashboard::demo();
        d.note = bad.into();
        assert!(d.render().is_err());
    }
}

#[test]
fn invalid_fractions_and_non_finite_samples_are_rejected() {
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e-12] {
        reject_sobol(|w| w[0].factors[0].s_i = v);
        reject_sobol(|w| {
            w[0].factors[0].s_i = 0.0;
            w[0].factors[0].s_ti = v;
        });
        reject_sobol(|w| w[0].win_rates[0] = v);
        reject_thermal(|t| t.curves[0].points[0].loop_gain = v);
        reject_thermal(|t| t.curves[0].points[0].r_th_k_per_w = v);
        reject_thermal(|t| t.curves[0].points[0].junction_k = v);
        reject_thermal(|t| t.t_max_k = v);
        reject_thermal(|t| t.r_crit_k_per_w = v);
        reject_thermal(|t| t.nominal_r_th_k_per_w = v);
    }
    reject_sobol(|w| w[0].win_rates[3] = 1.0 + 1e-8);
    reject_sobol(|w| w[0].win_rates[3] = 1.0 - 1.1e-6);
    reject_sobol(|w| w[0].win_rates[0] = 1.1e-6);
    reject_sobol(|w| w[0].factors[0].s_i = w[0].factors[0].s_ti + 1.1e-6);
    reject_sobol(|w| w[0].factors[0].s_ti = 1.0 + 1.1e-6);
}

#[test]
fn inclusive_sobol_tolerances_preserve_the_source_estimates() {
    let mut d = SignoffDashboard::demo();
    d.workloads[0].win_rates[3] = 1.0 - 1e-6;
    d.workloads[1].win_rates[0] = 1e-6;
    let f = &mut d.workloads[2].factors[0];
    f.s_ti = 1.0 + 1e-6;
    f.s_i = 0.9;
    let f = &mut d.workloads[3].factors[0];
    f.s_ti = 0.5;
    f.s_i = 0.5 + 1e-6;
    let out = d.render().unwrap();
    assert!(out.sobol_svg.contains("data-source=\"1.000001\""));
    assert!(out.sobol_svg.contains("data-source=\"0.500001\""));
    super::strict(&out);
}

#[test]
fn degenerate_sweeps_and_inverted_limits_are_rejected() {
    reject_thermal(|t| t.t_max_k = 0.0);
    reject_thermal(|t| t.r_crit_k_per_w = 0.0);
    reject_thermal(|t| t.r_crit_k_per_w = 8.0);
    reject_thermal(|t| t.r_crit_k_per_w = 7.0);
    reject_thermal(|t| t.nominal_r_th_k_per_w = 0.0);
    reject_thermal(|t| t.nominal_r_th_k_per_w = 7.875);
    reject_thermal(|t| t.curves[0].points.swap(0, 1));
    reject_thermal(|t| t.curves[0].points[0].r_th_k_per_w = 2.0);
    reject_thermal(|t| t.curves[0].points[0].r_th_k_per_w = -0.0);
    reject_thermal(|t| t.curves[0].points[0].junction_k = 0.0);
    reject_thermal(|t| t.curves[0].points.retain(|p| p.r_th_k_per_w == 8.0));
    reject_thermal(|t| {
        for p in &mut t.curves[0].points {
            p.junction_k = 360.0;
        }
    });
    reject_thermal(|t| {
        for p in &mut t.curves[0].points {
            p.loop_gain = 0.25;
        }
    });
}

#[test]
fn stability_is_strict_and_nominal_must_be_an_equilibrium() {
    reject_thermal(|t| t.curves[1].points[1].loop_gain = 1.0);
    reject_thermal(|t| t.curves[1].points[1].loop_gain = 1.1);
    reject_thermal(|t| t.curves[1].points[1].junction_k = t.t_max_k);
    reject_thermal(|t| t.curves[1].points[9].r_th_k_per_w = t.r_crit_k_per_w);
    reject_thermal(|t| t.curves[1].points[7].state = Stability::ThermalRunaway);
    reject_thermal(|t| t.curves[3].points.last_mut().unwrap().loop_gain = -1.0);
    reject_thermal(|t| t.curves[3].points.last_mut().unwrap().junction_k = f64::NAN);
    let mut d = SignoffDashboard::demo();
    d.thermal.curves[1].points[7].loop_gain = 1.0_f64.next_down();
    let out = d.render().unwrap();
    assert!(
        out.thermal_svg
            .contains("0.00000000000000011102230246251565")
    );
    super::strict(&out);
}

#[test]
fn zero_sign_cannot_change_ties_coordinates_or_json() {
    let mut d = SignoffDashboard::demo();
    for factor in &mut d.workloads[0].factors {
        factor.s_i = 0.0;
        factor.s_ti = 0.0;
    }
    d.thermal.curves[0].points[0].loop_gain = 0.0;
    let expected = d.render().unwrap();
    d.workloads[0].factors[4].s_ti = -0.0;
    d.workloads[0].factors[4].s_i = -0.0;
    d.workloads[0].win_rates[0] = -0.0;
    d.thermal.curves[0].points[0].loop_gain = -0.0;
    let out = d.render().unwrap();
    assert_eq!(expected, out);
    assert!(!out.html.contains("-0.0"));
    assert!(!out.json.contains("-0.0"));
    super::strict(&out);
}
