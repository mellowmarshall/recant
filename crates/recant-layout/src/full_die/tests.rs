#![doc = "Global geometry, independent clearance witnesses and electrical oracles."]

use super::benchmarks::{adder, fft8_q15, hetero_pipeline};
use super::*;
use crate::wdm_drc::check_wdm_drc;

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} vs {expected}");
}

#[test]
fn canonical_comparisons() {
    for (spec, count, links, worst) in [
        (adder(), 2, 1, 1.024),
        (fft8_q15(), 4, 7, 1.076),
        (hetero_pipeline(), 3, 2, 1.076),
    ] {
        let (result, spent) = recant_meter::measure(|| assemble_full_die(&spec));
        let die = result.unwrap();
        assert!(spent.get(recant_meter::Unit::Route) > 0);
        assert_eq!(die, assemble_full_die(&spec).unwrap());
        check_co_drc(&die, &spec.clearances).unwrap();
        assert_eq!(die.clocks().len(), count);
        assert_eq!(die.routing().links.len(), links);
        close(die.worst_loss_db(), worst);
        for (site, clock) in die.floorplan().islands.iter().zip(die.clocks()) {
            let profile = &spec.profiles[&site.spec.name];
            assert_eq!(clock.phases.len(), site.spec.phase_count);
            let a = clock.extraction(Schedule::Unbalanced);
            let b = clock.extraction(Schedule::PhaseBalanced);
            assert!(a.timing.is_pass() && b.timing.is_pass());
            assert!(b.skew_ps < a.skew_ps && b.variance_ff2 < a.variance_ff2);
            assert_eq!((b.skew_ps, b.variance_ff2), (0., 0.));
            close(a.variance_ff2, 10.);
            assert!(a.worst_elmore_ps > b.worst_elmore_ps);
            close(
                a.phases.iter().map(|p| p.effective_ff).sum(),
                b.phases.iter().map(|p| p.effective_ff).sum(),
            );
            for (j, phase) in clock.phases.iter().enumerate() {
                assert_eq!(a.phases[j].tap_ff, profile.unbalanced_ff[j]);
                assert_eq!(b.phases[j].tap_ff, profile.phase_balanced_ff[j]);
                for &(x, y) in &phase.nodes_um {
                    assert!(x > site.core.x0 as f64 && x < site.core.x1 as f64);
                    assert!(y > site.core.y0 as f64 && y < site.core.y1 as f64);
                }
                let (x, y) = phase.nodes_um[0];
                assert!((x - (site.core.x0 + site.core.x1) as f64 / 2.).abs() < 0.25);
                assert!((y - (site.core.y0 + site.core.y1) as f64 / 2.).abs() < 0.25);
                assert_eq!(phase.taps.len(), 4);
                assert_eq!(phase.segments.len(), 9);
                assert_eq!(phase.nodes_um.len(), 10);
                close(
                    phase.segments.iter().map(|s| s.r_ohm).sum(),
                    a.phases[j].r_ohm,
                );
                close(
                    phase.segments.iter().map(|s| 2. * s.half_c_ff).sum(),
                    a.phases[j].wire_ff,
                );
            }
        }
    }
}

#[test]
fn hand_computed_two_by_two_pi_delay() {
    let die = assemble_full_die(&adder()).unwrap();
    let clock = &die.clocks()[0];
    let e = clock.extraction(Schedule::Unbalanced);
    let (rh, rv, via) = (60. * 18.0365, 50. * 18.9935, 11.8);
    let (ch, cv) = (60. * 0.178475, 50. * 0.164264);
    for (phase, tap) in e.phases.iter().zip([5., 6.5, 7., 5.5]) {
        let branch = 2. * (cv + tap);
        let total = 2. * (ch + branch);
        let delay = via * total + rh * (ch / 2. + branch) + via * branch + rv * (cv / 2. + tap);
        close(phase.elmore_ps, delay * 1e-3);
        close(phase.effective_ff, total);
        close(phase.r_ohm, 3. * via + 2. * rh + 4. * rv);
    }
    close(e.skew_ps, 6.36971);
    let edges = &clock.phases[0].segments;
    close(edges[0].r_ohm, via);
    close(edges[0].half_c_ff, 0.);
    close(edges[1].half_c_ff, ch / 2.);
    close(edges[2].r_ohm, via);
    close(edges[5].half_c_ff, cv / 2.);
}

fn violations(error: FullDieError) -> Vec<Violation> {
    let FullDieError::Violations(items) = error else {
        panic!("{error}")
    };
    assert!(!items.is_empty());
    for v in &items {
        assert!(!v.detail.is_empty());
        assert!(v.actual_um >= 0. && v.actual_um < v.required_um);
    }
    items
}

#[test]
fn metal_edges_respect_circular_banks_and_square_couplers() {
    let spec = adder();
    let mut die = assemble_full_die(&spec).unwrap();
    let test = |die: &FullDie| violations(check_co_drc(die, &spec.clearances).unwrap_err());
    let shape = &mut die.clocks[0].phases[0].metal[0];
    assert_eq!(shape.layer, "M4");
    shape.bounds = UmRect {
        x0: 210.,
        x1: 386.,
        y0: 259.99,
        y1: 260.01,
    };
    let v = test(&die);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].rule_id, "CLOCK.MRR");
    assert_eq!(
        (v[0].x_um, v[0].y_um, v[0].required_um, v[0].actual_um),
        (386., 260., 15., 14.)
    );
    die.clocks[0].phases[0].metal[0].bounds.x1 = 385.;
    check_co_drc(&die, &spec.clearances).unwrap();
    let vertical = die.clocks[0].phases[3]
        .metal
        .iter_mut()
        .find(|m| m.layer == "M5")
        .unwrap();
    vertical.bounds = UmRect {
        x0: 388.98,
        x1: 389.,
        y0: 271.,
        y1: 330.,
    };
    let v = test(&die);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].rule_id, "CLOCK.COUPLER");
    assert_eq!(
        (v[0].x_um, v[0].y_um, v[0].required_um, v[0].actual_um),
        (389., 271., 12., 11.)
    );
    let mut strict = spec;
    strict.clearances.mrr_keepout_um = 70.;
    strict.clearances.coupler_keepout_um = 70.;
    let failures = violations(assemble_full_die(&strict).unwrap_err());
    for rule in ["CLOCK.MRR", "CLOCK.COUPLER"] {
        assert!(failures.iter().any(|v| v.rule_id == rule));
    }
}

#[test]
fn both_curved_stubs_reserve_tangent_arms() {
    let spec = hetero_pipeline();
    let mut die = assemble_full_die(&spec).unwrap();
    for (x, gap) in [(425, 25), (531, 29), (430, 30), (530, 30)] {
        let guide = &mut die.routing.links[0];
        guide.points[1].0 = x;
        guide.points[2].0 = x;
        check_wdm_drc(&die.floorplan, &die.routing).unwrap();
        let result = check_co_drc(&die, &spec.clearances);
        if gap == 30 {
            result.unwrap();
        } else {
            let v = violations(result.unwrap_err());
            assert_eq!(v.len(), 2);
            for (item, y) in v.iter().zip([220., 300.]) {
                assert_eq!(item.rule_id, "WDM.BEND.GUARD");
                assert_eq!((item.x_um, item.y_um), (x as f64, y));
                assert_eq!((item.actual_um, item.required_um), (gap as f64, 30.));
            }
        }
    }
}

#[test]
fn thermal_distance_uses_hot_region_edges_across_domains() {
    let mut spec = adder();
    spec.profiles.get_mut("low").unwrap().hotspots_um[0].x1 = 200.;
    assemble_full_die(&spec).unwrap();
    spec.profiles.get_mut("low").unwrap().hotspots_um[0].x1 = 200.5;
    let v = violations(assemble_full_die(&spec).unwrap_err());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].rule_id, "THERMAL.MRR");
    assert_eq!(
        (v[0].x_um, v[0].y_um, v[0].required_um, v[0].actual_um),
        (360.5, 260., 40., 39.5)
    );
    spec.clearances.thermal_keepout_um = 200.;
    let v = violations(assemble_full_die(&spec).unwrap_err());
    assert!(
        v.iter()
            .any(|v| v.detail.contains("low hotspot near high.") && v.actual_um == 199.5)
    );
}

#[test]
fn invalid_inputs_are_refused() {
    let invalid = |change: fn(&mut FullDieSpec)| {
        let mut spec = adder();
        change(&mut spec);
        assert!(assemble_full_die(&spec).is_err());
    };
    invalid(|s| s.design.islands[1].width_um = -1);
    invalid(|s| s.design.islands[1].height_um = i64::MAX);
    invalid(|s| s.design.islands[0].clock_grid = (3, 2));
    invalid(|s| s.design.islands[0].phase_count = 8);
    invalid(|s| {
        s.profiles
            .get_mut("high")
            .unwrap()
            .phase_balanced_ff
            .clear()
    });
    invalid(|s| s.profiles.clear());
    invalid(|s| s.design.links.clear());
    invalid(|s| s.design.links[0].rx.port.clear());
    invalid(|s| s.photonic.min_bend_radius_um = 1000);
    invalid(|s| s.photonic.coupler_loss_db = f64::MAX);
    invalid(|s| s.profiles.get_mut("low").unwrap().hotspots_um[0].x1 = 241.);
    invalid(|s| s.profiles.get_mut("low").unwrap().hotspots_um[0].y0 = -1.);
    invalid(|s| s.profiles.get_mut("low").unwrap().unbalanced_ff[2] = f64::MAX);
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0., -1.] {
        let mut s = adder();
        s.clearances.mrr_keepout_um = value;
        assert!(assemble_full_die(&s).is_err());
        let mut s = adder();
        s.profiles.get_mut("high").unwrap().hotspots_um[0].y1 = value;
        assert!(assemble_full_die(&s).is_err());
        let mut s = adder();
        s.profiles.get_mut("high").unwrap().phase_balanced_ff[1] = value;
        assert!(assemble_full_die(&s).is_err());
    }
}

#[test]
fn independent_audit_rejects_invalid_final_geometry() {
    let spec = adder();
    let invalid = |change: fn(&mut FullDie)| {
        let mut die = assemble_full_die(&spec).unwrap();
        change(&mut die);
        assert!(check_co_drc(&die, &spec.clearances).is_err());
    };
    invalid(|d| d.floorplan.islands[0].core.x0 = -3);
    invalid(|d| d.routing.links[0].metrics.loss_db = f64::NAN);
    invalid(|d| d.clocks[1].phases.clear());
    invalid(|d| d.clocks[1].phases[0].nodes_um[0].1 = f64::INFINITY);
    invalid(|d| d.clocks[0].phases[0].metal[0].bounds.x0 = f64::NAN);
    invalid(|d| d.clocks[1].phases[0].metal[0].bounds.x0 = 0.);
}

#[test]
fn custom_loads_bind_by_name_and_preserve_timing_failures() {
    let mut spec = adder();
    let high = spec.profiles.get_mut("high").unwrap();
    high.unbalanced_ff = vec![1., 2., 3., 40.];
    high.phase_balanced_ff = vec![11., 12., 11., 12.];
    let die = assemble_full_die(&spec).unwrap();
    let clock = &die.clocks()[1];
    let original = clock.extraction(Schedule::Unbalanced);
    let adjusted = clock.extraction(Schedule::PhaseBalanced);
    assert!(!original.timing.is_pass());
    assert!(adjusted.timing.is_pass());
    assert!(adjusted.skew_ps > 0. && adjusted.skew_ps < original.skew_ps);
    close(adjusted.variance_ff2, 4.);
    assert_eq!(adjusted.phases[1].tap_ff, 12.);
    assert_eq!(
        die.clocks()[0].extraction(Schedule::PhaseBalanced).phases[1].tap_ff,
        6.
    );
    assert!(die.json().contains(r#""Unbalanced":{"timing":"fail""#));
}
