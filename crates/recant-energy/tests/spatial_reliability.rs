//! Live Edition 2028 transient, aging and temperature-regime checks.

use recant_energy::adiabatic::Calibration;
use recant_energy::spatial_reliability::{
    Report,
    aging::{Mission, age, effective_temperature_k, mttf_years},
    cryo::{REGIMES_K, regime},
    render_json, render_markdown, suite,
};
use recant_energy::spatial_thermal_yield::{Outcome, evaluate, sobol, space::Space};
use recant_energy::spatial_yield::fabric::Fabric;
use recant_sim::presets_tgate::{K_C_TOTAL_LOW, TG_R_ON_MIN_OHM, WIRE_MEDIAN_OHM};
use recant_sim::spatial_cosim::LinkKind;
use recant_sim::spatial_transient::{TransientVerdict, benchmarks, solve_with};
use std::sync::OnceLock;

const K: f64 = 1.380649e-23 / 1.602176634e-19;
const SAMPLES: usize = 8;

fn report() -> &'static Report {
    static REPORT: OnceLock<Report> = OnceLock::new();
    REPORT.get_or_init(|| suite(Mission::default(), SAMPLES).unwrap())
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-11 * expected.abs(),
        "{actual} vs {expected}"
    );
}

fn check_integral(t: f64, temperatures: &[f64], ea: f64) {
    let low = temperatures.iter().copied().reduce(f64::min).unwrap();
    let high = temperatures.iter().copied().reduce(f64::max).unwrap();
    assert!(low < t && t < high);
    let sum: f64 = temperatures.iter().map(|k| (-ea / (K * k)).exp()).sum();
    near((-ea / (K * t)).exp(), sum / temperatures.len() as f64);
}

#[test]
fn every_accepted_step_contributes_to_each_device_and_link() {
    let r = report();
    assert_eq!(r.scenarios.len(), 4);
    let mut fabrics = Vec::new();
    for ((name, base, cfg), s) in benchmarks::canonical().into_iter().zip(&r.scenarios) {
        let p = &s.nominal;
        assert_eq!(s.name, name);
        let mut temps = vec![Vec::new(); base.islands.len()];
        let mut metal = vec![Vec::new(); base.links.len()];
        let mut q = vec![f64::INFINITY; base.islands.len()];
        let run = solve_with(&base, &cfg, |step| {
            for (i, island) in step.islands.iter().enumerate() {
                temps[i].push(island.junction_c + 273.15);
                q[i] = q[i].min(island.q);
            }
            for (i, link) in base.links.iter().enumerate() {
                let hot = step
                    .islands
                    .iter()
                    .filter(|a| a.id == link.src || a.id == link.dst)
                    .map(|a| a.junction_c)
                    .reduce(f64::max)
                    .unwrap();
                metal[i].push(hot + 273.15 + step.links[i].heater_w * 40.0);
            }
        })
        .unwrap();
        assert_eq!(p.steps, run.completed_steps);
        assert_eq!(p.bol, run.verdict);
        if run.runaway_cause.is_some() {
            assert!(p.steps < cfg.steps && p.steps > 1);
        } else {
            assert_eq!(p.steps, cfg.steps);
        }
        assert_eq!(p.devices.len(), temps.len());
        for (i, d) in p.devices.iter().enumerate() {
            let a = d.aging;
            assert_eq!(d.id, base.islands[i].id);
            check_integral(a.nbti_k, &temps[i], 0.12);
            check_integral(a.hci_k, &temps[i], 0.18);
            near(d.bol_q, q[i]);
            near(a.r_on_ratio, 0.58 / (0.58 - a.delta_vth_v()));
            near(
                a.leakage_ratio,
                (-a.delta_vth_v() / (1.4 * K * 298.15)).exp(),
            );
            let cal = Calibration::asap7();
            let loss = 20.0
                * cal.resistance_ohm
                * cal.capacitance_f.powi(2)
                * base.config.vdd_v.powi(2)
                * base.islands[i].frequency_hz;
            near(d.bol_switch_j, loss);
            near(d.eol_switch_j, d.bol_switch_j * a.r_on_ratio);
            assert!(d.eol_switch_j > d.bol_switch_j && a.leakage_ratio < 1.0);
            if p.bol == TransientVerdict::Pass {
                assert!(d.eol_q.unwrap() < d.bol_q);
            } else {
                assert_eq!(p.eol, None);
                assert_eq!(d.eol_q, None);
            }
        }
        if run.verdict == TransientVerdict::Pass {
            let mut aged = base.clone();
            for (node, d) in aged.islands.iter_mut().zip(&p.devices) {
                node.capacitance_f *= d.aging.r_on_ratio;
                node.leak_ref_w *= d.aging.leakage_ratio;
            }
            let mut minima = vec![f64::INFINITY; p.devices.len()];
            let replay = solve_with(&aged, &cfg, |step| {
                for (min, row) in minima.iter_mut().zip(&step.islands) {
                    *min = min.min(row.q);
                }
            })
            .unwrap();
            assert_eq!(p.eol, Some(replay.verdict));
            for (d, q) in p.devices.iter().zip(minima) {
                near(d.eol_q.unwrap(), q);
            }
        }
        assert_eq!(p.links.len(), metal.len());
        for (i, l) in p.links.iter().enumerate() {
            assert_eq!(l.id, base.links[i].id);
            let (fabric, j) = match base.links[i].kind {
                LinkKind::SyncWire => (Fabric::SyncWire, 1.0),
                LinkKind::SerDes => (Fabric::SerDes, 0.85),
                LinkKind::HybridBond => (Fabric::HybridBond, 1.1),
                LinkKind::OpticalWdm => (Fabric::OpticalWdm, 0.9),
            };
            assert_eq!(l.fabric, fabric);
            assert_eq!(l.j_ma_cm2, j);
            check_integral(l.em_k, &metal[i], 0.80);
            near(l.mttf_years, 2e-11 * (0.8 / (K * l.em_k)).exp() / j.powi(2));
            assert!(l.swing_k > 0.0);
            fabrics.push(fabric);
        }
    }
    assert!(Fabric::ALL.iter().all(|f| fabrics.contains(f)));
    assert!(matches!(
        r.scenarios[3].nominal.bol,
        TransientVerdict::ThermalRunaway { .. }
    ));
}

#[test]
fn isothermal_and_unequal_duration_integrals() {
    let (base, mut cfg) = benchmarks::planar_2lal_step();
    cfg.dt_s = 1e-24;
    cfg.steps = 4;
    let mut history = Vec::new();
    solve_with(&base, &cfg, |s| {
        history.push((cfg.dt_s, s.islands[0].junction_c + 273.15))
    })
    .unwrap();
    assert_eq!(history.len(), cfg.steps);
    assert_eq!(effective_temperature_k(&history, 0.8).unwrap(), 298.15);
    let (hot, cfg) = benchmarks::photonic_wdm_burst();
    let last = recant_sim::spatial_transient::solve(&hot, &cfg)
        .unwrap()
        .islands[1]
        .t_final_c
        + 273.15;
    let t = effective_temperature_k(&[(1.0, 298.15), (3.0, last)], 0.8).unwrap();
    let rate = |kelvin: f64| (-0.8_f64 / (K * kelvin)).exp();
    near(rate(t), 0.25 * rate(298.15) + 0.75 * rate(last));
}

#[test]
fn threshold_and_black_laws_at_mission_boundaries() {
    let m = Mission::default();
    let stress = |k, years, duty| {
        age(
            &[(1.0, k)],
            Mission {
                mission_years: years,
                duty,
                ..m
            },
            0.8,
            298.15,
        )
        .unwrap()
    };
    let fresh = stress(300.0, 10.0, 0.0);
    assert_eq!(
        (fresh.delta_vth_v(), fresh.r_on_ratio, fresh.leakage_ratio),
        (0.0, 1.0, 1.0)
    );
    let reference = stress(300.0, 1.0, 1.0);
    near(reference.nbti_v, 2.0 * (-0.12 / (K * 300.0)).exp());
    near(reference.hci_v, 5.0 * (-0.18 / (K * 300.0)).exp());
    let aged = stress(300.0, 10.0, 1.0);
    let hot = stress(350.0, 10.0, 1.0);
    assert!(reference.delta_vth_v() < aged.delta_vth_v() && aged.delta_vth_v() < hot.delta_vth_v());
    near(aged.nbti_v / reference.nbti_v, 10.0_f64.powf(1.0 / 6.0));
    near(aged.hci_v / reference.hci_v, 10.0_f64.sqrt());
    let partial = stress(300.0, 10.0, 0.25);
    near(partial.nbti_v, aged.nbti_v * 0.5);
    near(partial.hci_v, aged.hci_v * 0.25);
    let em = |t, j| mttf_years(t, m.em_ev, j).unwrap();
    assert!(em(300.0, 1.0) > em(350.0, 1.0));
    near(
        em(300.0, 1.0) / em(350.0, 1.0),
        (0.8 / K * (1.0 / 300.0 - 1.0 / 350.0)).exp(),
    );
    near(em(300.0, 1.0) / em(300.0, 2.0), 4.0);
}

#[test]
fn cryogenic_sweep_balances_ramp_and_leakage_at_the_minimum() {
    assert_eq!(REGIMES_K, [77.0, 150.0, 220.0, 300.0, 350.0]);
    let cal = Calibration::asap7();
    let rows = REGIMES_K.map(|k| regime(k).unwrap());
    for pair in rows.windows(2) {
        let [cold, warm] = [pair[0], pair[1]];
        assert!(cold.copper_ohm < warm.copper_ohm && cold.leakage_w < warm.leakage_w);
        assert!(cold.tank_q > warm.tank_q && cold.slope_v_dec < warm.slope_v_dec);
        assert!(cold.f_opt_hz < warm.f_opt_hz && cold.min_energy_j < warm.min_energy_j);
    }
    for r in rows {
        let k = r.temperature_k;
        let rho = (1.0 + 19.0 * k / 298.15) / 20.0;
        near(r.copper_ohm, rho * WIRE_MEDIAN_OHM);
        near(r.slope_v_dec, 1.4 * K * k * 10.0_f64.ln());
        near(
            r.leakage_w,
            cal.leakage_w * (0.22 / (1.4 * K) * (1.0 / 298.15 - 1.0 / k)).exp(),
        );
        near(r.tank_q, 120.0 / rho);
        let resistance = TG_R_ON_MIN_OHM + (cal.resistance_ohm - TG_R_ON_MIN_OHM) * rho;
        let swing = 32.0 * cal.capacitance_f * cal.vdd_v.powi(2);
        let ramp = 20.0 * resistance * cal.capacitance_f * r.f_opt_hz * swing;
        near(ramp, 64.0 * r.leakage_w / r.f_opt_hz);
        near(
            r.min_energy_j,
            2.0 * ramp + std::f64::consts::FRAC_PI_4 * swing / r.tank_q,
        );
        near(r.cmos_j, swing / K_C_TOTAL_LOW);
        near(r.savings(), r.cmos_j / r.min_energy_j);
    }
}

#[test]
fn paired_draws_keep_failures_and_replay_the_correlated_space() {
    let mut losses = 0;
    for ((_, base, mut cfg), s) in benchmarks::canonical().into_iter().zip(&report().scenarios) {
        let mut bol = 0;
        for (a, _) in sobol::pairs().take(SAMPLES) {
            let corner = Space::default().draw(a).unwrap();
            if evaluate(&base, corner).unwrap().outcome == Outcome::Pass {
                cfg.t0_c.fill(corner.t_amb_c);
                let trial = corner.perturb(&base).unwrap();
                let run = recant_sim::spatial_transient::solve(&trial, &cfg).unwrap();
                bol += usize::from(run.verdict == TransientVerdict::Pass);
            }
        }
        assert_eq!(s.bol_pass, bol);
        assert_eq!(s.samples, SAMPLES);
        assert!(s.eol_pass <= s.aged_pass && s.aged_pass <= bol);
        near(s.bol_pct(), 100.0 * bol as f64 / SAMPLES as f64);
        near(s.eol_pct(), 100.0 * s.eol_pass as f64 / SAMPLES as f64);
        losses += bol - s.eol_pass;
    }
    assert!(losses > 0);
}

#[test]
fn reports_replay_byte_for_byte_and_escape_hostile_cells() {
    let mut r = report().clone();
    let replay = suite(Mission::default(), SAMPLES).unwrap();
    assert_eq!(r, replay);
    assert_eq!(render_json(&r).unwrap(), render_json(&replay).unwrap());
    assert_eq!(
        render_markdown(&r).unwrap(),
        render_markdown(&replay).unwrap()
    );
    r.scenarios[0].name = "Cu|\"\\\r\n\t\0\u{1f}\u{2028}\u{2029}\u{85}<&>".into();
    let json = render_json(&r).unwrap();
    let md = render_markdown(&r).unwrap();
    assert!(json.contains(r#"Cu|\"\\\u000d\u000a\u0009\u0000\u001f\u2028\u2029\u0085<&>"#));
    assert!(md.contains(
        r#"Cu&#124;"&#92;\u000d\u000a\u0009\u0000\u001f\u2028\u2029\u0085&#60;&#38;&#62;"#
    ));
    assert!(json.contains(r#""edition":"2028""#));
    assert!(json.contains(r#""calibrated":false"#));
    for output in [&md, &json] {
        assert!(output.contains("[I] UNCALIBRATED"));
        assert!(!output.chars().any(|c| c.is_control() && c != '\n'));
    }
    assert_eq!(json, render_json(&r).unwrap());
    assert_eq!(md, render_markdown(&r).unwrap());
}

#[test]
fn reject_bad_physical_inputs_before_signoff() {
    let m = Mission::default();
    let valid = [(1.0, 300.0)];
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for invalid in [
            Mission {
                mission_years: bad,
                ..m
            },
            Mission { nbti_ev: bad, ..m },
            Mission { hci_ev: bad, ..m },
            Mission { em_ev: bad, ..m },
        ] {
            assert!(suite(invalid, 1).is_err());
            assert!(age(&valid, invalid, 0.8, 300.0).is_err());
        }
        assert!(age(&valid, m, bad, 300.0).is_err());
        assert!(age(&valid, m, 0.8, bad).is_err());
        assert!(effective_temperature_k(&valid, bad).is_err());
        assert!(effective_temperature_k(&[valid[0], (1.0, bad)], 0.8).is_err());
        assert!(effective_temperature_k(&[valid[0], (bad, 300.0)], 0.8).is_err());
        assert!(mttf_years(bad, 0.8, 1.0).is_err());
        assert!(mttf_years(300.0, bad, 1.0).is_err());
        assert!(mttf_years(300.0, 0.8, bad).is_err());
        assert!(regime(bad).is_err());
    }
    for duty in [-0.01, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(suite(Mission { duty, ..m }, 1).is_err());
    }
    assert!(age(&valid, m, 0.23, 300.0).is_err());
    assert!(age(&valid, m, 0.8, 1e-10).is_err());
    assert!(age(&[], m, 0.8, 300.0).is_err());
    assert!(effective_temperature_k(&[], 0.8).is_err());
    assert!(effective_temperature_k(&valid, f64::MAX).is_err());
    assert!(effective_temperature_k(&[(f64::MAX, 300.0); 2], 0.8).is_err());
    assert!(mttf_years(1.0, 0.8, 1.0).is_err());
    assert!(regime(0.01).is_err());
    assert!(regime(f64::MAX).is_err());
    assert!(suite(m, 0).is_err());
    assert!(suite(m, 65537).is_err());
}

#[test]
fn neither_format_accepts_a_damaged_report() {
    let reject = |change: fn(&mut Report)| {
        let mut r = report().clone();
        change(&mut r);
        assert!(render_json(&r).is_err());
        assert!(render_markdown(&r).is_err());
    };
    reject(|r| r.mission.duty = f64::NAN);
    reject(|r| r.scenarios.clear());
    reject(|r| r.regimes.clear());
    reject(|r| r.scenarios[0].samples = 0);
    reject(|r| r.scenarios[0].samples = 65537);
    reject(|r| r.scenarios[0].bol_pass = SAMPLES + 1);
    reject(|r| r.scenarios[0].aged_pass = SAMPLES + 1);
    reject(|r| r.scenarios[0].eol_pass = SAMPLES + 1);
    reject(|r| r.scenarios[0].nominal.steps = 0);
    reject(|r| r.scenarios[0].nominal.eol = None);
    reject(|r| r.scenarios[0].nominal.devices[0].eol_q = None);
    reject(|r| r.scenarios[0].nominal.devices[0].eol_q = Some(f64::NAN));
    reject(|r| r.scenarios[0].nominal.devices.clear());
    reject(|r| r.scenarios[0].nominal.links.clear());
    reject(|r| r.scenarios[0].nominal.devices[0].aging.nbti_v = f64::NAN);
    reject(|r| r.scenarios[0].nominal.links[0].j_ma_cm2 = 0.0);
    reject(|r| r.scenarios[0].nominal.links[0].swing_k = -1.0);
    reject(|r| r.regimes[0].tank_q = f64::INFINITY);
    reject(|r| r.regimes[0].cmos_j = f64::MAX);
}
