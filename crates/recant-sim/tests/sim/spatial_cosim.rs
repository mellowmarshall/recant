use recant_sim::spatial_cosim::benchmarks::*;
use recant_sim::spatial_cosim::solver::{OperatingPoint, RunawayCause, SweepAxis, sweep_headroom};
use recant_sim::spatial_cosim::thermal::ThermalNetwork;
use recant_sim::spatial_cosim::*;
use std::f64::consts::{LN_2, TAU};

mod channels;
mod validation;

fn close(x: f64, y: f64, tol: f64) {
    assert!((x - y).abs() < tol, "{x} vs {y} at {tol}");
}

fn passing(t: &SpatialSimTopology) -> OperatingPoint {
    let run = solve(t).unwrap();
    assert_eq!(run.verdict, SignoffVerdict::Pass);
    run.point.unwrap()
}

fn single() -> SpatialSimTopology {
    let mut t = planar_2lal_pair();
    t.islands.truncate(1);
    t.links.clear();
    t
}

#[test]
fn single_island_independent_scalar_residual() {
    let mut t = single();
    t.config.ambient_c = 40.0;
    let p = &passing(&t).islands[0];
    let dt = p.junction_c - 25.0;
    let copper = 1.0 + 0.00393 * dt;
    let q = 1.0 / (copper * (1.0 / 150.0 + TAU * 0.00025));
    let clock = 0.64 * (1.0 - (-TAU / q).exp());
    let leak = 0.02 * (LN_2 * dt / 22.0).exp();
    close(p.clock_w, clock, 1e-14);
    close(p.leakage_w, leak, 1e-14);
    close((p.junction_c - 40.0) / 12.0, 0.16 + clock + leak, 1e-12);
    let net = ThermalNetwork::new(&t).unwrap();
    close(net.rises(&[2.0]).unwrap()[0], 24.0, 1e-13);
    assert!(net.rises(&[]).is_err());
    assert!(net.rises(&[f64::NAN]).is_err());
}

#[test]
fn symmetric_two_tier_inverse_and_conductance() {
    let mut t = stacked_3d_hybrid_4island();
    t.islands.retain(|a| a.id == 10 || a.id == 30);
    t.links.truncate(1);
    let net = ThermalNetwork::new(&t).unwrap();
    let g = net.matrix();
    let sink = 1.0 / 12.0;
    let bond = 32.0 * 0.0002 + 64.0 * 0.001;
    let vertical = 1.0 / 20.0 + bond;
    assert_eq!(net.sink_w_per_k(), &[sink, 0.0]);
    close(g[0][0], sink + vertical, 1e-15);
    close(g[1][1], vertical, 1e-15);
    close(g[0][1], -vertical, 1e-15);
    assert_eq!(g[1][0], g[0][1]);
    for (p, q) in [(1.0, 1.0), (0.0, 1.0), (3.0, 0.0)] {
        let dt = net.rises(&[p, q]).unwrap();
        let det = sink * vertical;
        close(dt[0], vertical * (p + q) / det, 1e-13);
        close(dt[1], (vertical * p + (sink + vertical) * q) / det, 1e-13);
    }
    let hot = passing(&t).islands[1].junction_c;
    t.links[0].tsvs *= 8;
    t.links[0].cu_bumps *= 4;
    assert!(passing(&t).islands[1].junction_c < hot);
}

#[test]
fn three_tier_partial_overlap_and_lateral_spreading() {
    let mut t = planar_2lal_pair();
    let mut middle = t.islands[0].clone();
    middle.id = 33;
    middle.name = "middle".into();
    middle.tier = 1;
    middle.x_um = 500.0;
    let mut top = middle.clone();
    top.id = 47;
    top.name = "top".into();
    top.tier = 2;
    top.area_mm2 = 0.25;
    t.islands.extend([middle, top]);
    let net = ThermalNetwork::new(&t).unwrap();
    let g = net.matrix();
    close(g[0][1], -1.0 / 60.0, 1e-15);
    close(g[0][2], -0.50 / 20.0, 1e-15);
    close(g[1][2], -0.30 / 20.0, 1e-15);
    close(g[2][3], -0.25 / 20.0, 1e-15);
    assert_eq!(g[0][3], 0.0);
    let p = passing(&t);
    for (i, row) in g.iter().enumerate() {
        let heat = row
            .iter()
            .zip(&p.islands)
            .map(|(g, a)| g * (a.junction_c - 25.0))
            .sum();
        close(heat, p.islands[i].power_w(), 1e-12);
    }
    t.islands.reverse();
    for (a, b) in p.islands.iter().zip(passing(&t).islands.iter().rev()) {
        assert_eq!(a.id, b.id);
        close(a.junction_c, b.junction_c, 1e-12);
    }
}

#[test]
fn kirchhoff_and_endpoint_conservation() {
    for (_, t) in canonical().iter().take(3) {
        let p = passing(t);
        assert!(p.residual_k < 1e-12);
        let sink: f64 = t
            .islands
            .iter()
            .zip(&p.islands)
            .filter(|(a, _)| a.tier == 0)
            .map(|(a, b)| {
                a.area_mm2 * (b.junction_c - t.config.ambient_c) / t.config.sink_k_mm2_per_w
            })
            .sum();
        close(p.power_w(), sink, 1e-11);
        close(p.rejected_w, sink, 1e-11);
        for a in &p.islands {
            let mut links = 0.0;
            for (l, b) in t.links.iter().zip(&p.links) {
                close(l.bit_rate() * b.energy_j_per_bit, b.power_w(), 1e-14);
                if l.src == a.id {
                    links += b.endpoint_w[0];
                }
                if l.dst == a.id {
                    links += b.endpoint_w[1];
                }
            }
            close(a.links_w, links, 1e-14);
        }
    }
}

#[test]
fn transient_energy_storage_and_relaxation() {
    let t = stacked_3d_hybrid_4island();
    let steady = passing(&t);
    let mut initial = vec![25.0; 4];
    let dt_s = 0.002;
    for _ in 0..120 {
        let run = transient_step(&t, &initial, dt_s).unwrap();
        assert_eq!(run.verdict, SignoffVerdict::Pass);
        let p = run.point.unwrap();
        let mut stored = 0.0;
        for (old, a) in initial.iter_mut().zip(&p.islands) {
            stored += 0.0002 * (a.junction_c - *old) / dt_s;
            assert!(a.junction_c >= *old - 1e-12);
            *old = a.junction_c;
        }
        close(p.power_w(), p.rejected_w + stored, 1e-11);
    }
    for (t, a) in initial.iter().zip(&steady.islands) {
        close(*t, a.junction_c, 1e-9);
    }
    let s = single();
    let cold = transient_step(&s, &[60.0], 0.001).unwrap().point.unwrap();
    let j = cold.islands[0].junction_c;
    close((j - 25.0) / 12.0 + 0.2 * (j - 60.0), cold.power_w(), 1e-12);
    assert!(j < 60.0);
}

#[test]
fn headroom_brackets_exact_thermal_fold_and_signal_boundary() {
    let mut t = single();
    t.islands[0].capacitance_f = 1e-25;
    t.islands[0].leak_ref_w = 0.2;
    t.islands[0].t_max_c = None;
    let k = LN_2 / 22.0;
    let critical = ((1.0 / (12.0 * k * 0.2)).ln() - 1.0) / (12.0 * k);
    let h = sweep_headroom(&t, SweepAxis::AddedPowerW, 10.0).unwrap();
    close(h.last_pass, critical, 1e-9);
    assert_eq!(h.last_pass.next_up(), h.first_fail);
    assert!(matches!(h.violations[..], [Violation::ThermalRunaway(_)]));
    let mut wire = planar_2lal_pair();
    let h = sweep_headroom(&wire, SweepAxis::FrequencyScale, 10.0).unwrap();
    assert_eq!(h.violations, [Violation::Phase(1)]);
    for (x, pass) in [(h.last_pass, true), (h.first_fail, false)] {
        for node in &mut wire.islands {
            node.frequency_hz = 1e9 * x;
        }
        assert_eq!(solve(&wire).unwrap().verdict == SignoffVerdict::Pass, pass);
    }
    let h = sweep_headroom(&single(), SweepAxis::AmbientC, 160.0).unwrap();
    assert_eq!(h.violations, [Violation::Junction(10)]);
    assert_eq!(h.last_pass.next_up(), h.first_fail);
    assert!(sweep_headroom(&single(), SweepAxis::AmbientC, 26.0).is_err());
    assert!(sweep_headroom(&single(), SweepAxis::AmbientC, f64::NAN).is_err());
}

#[test]
fn runaway_is_never_a_partial_equilibrium() {
    let mut capped = single();
    capped.config.t_runaway_c = 26.0;
    let mut unresolved = single();
    unresolved.config.max_iters = 1;
    let mut overflow = single();
    overflow.config.ambient_c = 100.0;
    overflow.config.doubling_k = 0.001;
    for (t, why) in [
        (high_power_runaway_probe(), RunawayCause::Cutoff),
        (capped, RunawayCause::Cutoff),
        (unresolved, RunawayCause::IterationLimit),
        (overflow, RunawayCause::Divergence),
    ] {
        let run = solve(&t).unwrap();
        assert_eq!(
            run.verdict,
            SignoffVerdict::Fail(vec![Violation::ThermalRunaway(why)])
        );
        assert!(run.point.is_none());
        assert!(run.iterations <= t.config.max_iters);
    }
}

#[test]
fn decoupled_limit_reproduces_both_independent_solutions() {
    let mut pair = planar_2lal_pair();
    pair.links.clear();
    pair.config.lateral_k_per_w_mm = 1e18;
    pair.islands[0].area_mm2 = 0.5;
    pair.islands[1].fixed_w = 0.8;
    pair.islands[1].arch = ClockArch::S2Lal;
    let p = passing(&pair);
    assert!(p.islands[0].junction_c < p.islands[1].junction_c);
    for (i, node) in pair.islands.iter().enumerate() {
        let mut isolated = pair.clone();
        isolated.islands = vec![node.clone()];
        let one = passing(&isolated);
        close(p.islands[i].junction_c, one.islands[0].junction_c, 1e-12);
        close(p.islands[i].power_w(), one.power_w(), 1e-13);
    }
}
