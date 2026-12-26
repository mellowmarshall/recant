//! Physical references, convergence, jitter and input boundaries.

use recant_sim::tank::tank_loss_per_cycle_j;
use recant_sim::tank_transient::*;

fn close(actual: f64, expected: f64, rel: f64) {
    assert!(
        (actual - expected).abs() <= rel * expected.abs(),
        "{actual} vs {expected}"
    );
}

#[test]
fn lagging_banks_match_the_resonant_solution() {
    for (family, count) in [(ClockFamily::Lal2, 4), (ClockFamily::S2lal, 8)] {
        let cfg = TankTransientConfig {
            family,
            ..Default::default()
        };
        let result = simulate_tank_transient(&cfg).unwrap();
        assert_eq!(result.phases.len(), count);
        let period = cfg.freq_hz.recip();
        let loss = tank_loss_per_cycle_j(cfg.c_base_f, cfg.vdd_v, 120.0) * cfg.cycles as f64;
        let stored = cfg.c_base_f * cfg.vdd_v.powi(2) / 4.0;
        for (k, p) in result.phases.iter().enumerate() {
            assert_eq!(p.lag_s, k as f64 * (period / count as f64));
            close(
                p.first_handoff_s,
                (0.25 + k as f64 / count as f64) * period,
                1e-15,
            );
            let m = p.metrics;
            assert_eq!(m, result.phases[0].metrics);
            assert_eq!(m.max_phase_skew_s, 0.0);
            assert!(m.jitter_margin_ok);
            close(m.stored_start_j, stored, 1e-14);
            close(m.stored_end_j, stored, 2e-7);
            close(m.esr_loss_j, loss, 1e-7);
            close(m.drive_input_j, loss, 1e-6);
            assert_eq!(m.load_dissipation_j, 0.0);
            assert!(m.peak_voltage_droop_v < 1e-7);
            close(m.loaded_q, 120.0, 1e-14);
        }
        close(result.overall.esr_loss_j, loss * count as f64, 1e-7);
    }
}

#[test]
fn independent_load_work_closes_the_energy_ledger_and_converges() {
    let mut cfg = TankTransientConfig {
        family: ClockFamily::S2lal,
        load_modulation_frac: 0.075,
        jitter_rms_s: 2e-9,
        ..Default::default()
    };
    let coarse = simulate_tank_transient(&cfg).unwrap();
    cfg.dt_s *= 0.5;
    let mut fine_samples = Vec::new();
    let fine = simulate_with_samples(&cfg, |s| {
        if s.phase == 0 {
            fine_samples.push((s.cycle, s.time_s, s.voltage_v, s.current_a));
        }
    })
    .unwrap();
    let m = fine.overall;
    for p in fine.phases.iter().map(|p| p.metrics).chain([m]) {
        assert!(p.load_dissipation_j > 0.0);
        close(
            p.stored_start_j + p.drive_input_j,
            p.stored_end_j + p.esr_loss_j + p.load_dissipation_j,
            1e-8,
        );
        assert!(p.energy_balance_rel_err < 1e-8);
    }
    let period = cfg.freq_hz.recip();
    let w = std::f64::consts::TAU * cfg.freq_hz;
    let h = period / fine.steps_per_cycle as f64;
    let q0 = cfg.c_base_f * fine_samples[0].2;
    let mut q_int = 0.0;
    let mut max_q_err = 0.0_f64;
    for idx in (0..fine_samples.len() - 2).step_by(2) {
        q_int += (h / 3.0)
            * (fine_samples[idx].3 + 4.0 * fine_samples[idx + 1].3 + fine_samples[idx + 2].3);
        let t_loc = fine_samples[idx + 2].1 - fine_samples[idx + 2].0 as f64 * period;
        let cap = cfg.c_base_f * (1.0 - cfg.load_modulation_frac * (2.0 * w * t_loc).sin());
        let dq = cap * fine_samples[idx + 2].2 - q0;
        max_q_err = max_q_err.max((dq - q_int).abs() / (cfg.c_base_f * cfg.vdd_v));
    }
    assert!(max_q_err < 1e-8, "charge conservation err {max_q_err}");
    let mut cycled_p0 = 0.0;
    for cycle in 0..cfg.cycles {
        let slice = &fine_samples[cycle * fine.steps_per_cycle..(cycle + 1) * fine.steps_per_cycle];
        let v_min = slice.iter().map(|x| x.2).fold(f64::INFINITY, f64::min);
        let v_max = slice.iter().map(|x| x.2).fold(f64::NEG_INFINITY, f64::max);
        cycled_p0 += cfg.c_base_f * (v_max - v_min).powi(2);
    }
    let p0 = fine.phases[0].metrics;
    close(
        p0.effective_eta,
        1.0 - (p0.esr_loss_j + p0.load_dissipation_j) / cycled_p0,
        1e-4,
    );
    cfg.dt_s *= 0.5;
    let refined = simulate_tank_transient(&cfg).unwrap().overall;
    let convergence =
        (coarse.overall.stored_end_j - m.stored_end_j) / (m.stored_end_j - refined.stored_end_j);
    assert!((15.0..17.0).contains(&convergence));
    assert!(refined.energy_balance_rel_err < m.energy_balance_rel_err);
    assert!(m.energy_balance_rel_err < coarse.overall.energy_balance_rel_err);
    for field in [
        (|m: TankMetrics| m.stored_start_j) as fn(TankMetrics) -> f64,
        |m| m.stored_end_j,
        |m| m.drive_input_j,
        |m| m.esr_loss_j,
        |m| m.load_dissipation_j,
    ] {
        assert_eq!(
            field(m),
            fine.phases.iter().map(|p| field(p.metrics)).sum::<f64>()
        );
    }
}

#[test]
fn esr_and_modulated_load_reduce_recovery() {
    let mut c = TankTransientConfig::default();
    let nominal = simulate_tank_transient(&c).unwrap().overall;
    let mut last = nominal;
    for factor in [1.5, 2.0, 3.0] {
        c.r_esr_ohm = TankTransientConfig::default().r_esr_ohm * factor;
        let m = simulate_tank_transient(&c).unwrap().overall;
        assert!(m.esr_loss_j > last.esr_loss_j && m.effective_eta < last.effective_eta);
        assert!(m.peak_voltage_droop_v > last.peak_voltage_droop_v && m.loaded_q < last.loaded_q);
        last = m;
    }
    let mut previous = nominal;
    for load in [0.01, 0.03, 0.06] {
        let m = simulate_tank_transient(&TankTransientConfig {
            load_modulation_frac: load,
            ..Default::default()
        })
        .unwrap()
        .overall;
        assert!(m.load_dissipation_j > previous.load_dissipation_j);
        assert!(m.effective_eta < previous.effective_eta && m.loaded_q < previous.loaded_q);
        assert!(m.peak_voltage_droop_v > previous.peak_voltage_droop_v);
        previous = m;
    }
}

#[test]
fn jitter_replays_changes_droop_and_exhausts_margin() {
    let mut c = TankTransientConfig {
        family: ClockFamily::S2lal,
        seed: 45,
        ..Default::default()
    };
    let mut previous = simulate_tank_transient(&c).unwrap().overall;
    for jitter in [0.1e-9, 1.0e-9, 5.0e-9] {
        c.jitter_rms_s = jitter;
        let burst = simulate_tank_transient(&c).unwrap();
        assert_eq!(burst, simulate_tank_transient(&c).unwrap());
        let m = burst.overall;
        assert!(m.max_phase_skew_s > previous.max_phase_skew_s);
        assert!(m.peak_voltage_droop_v > previous.peak_voltage_droop_v);
        assert_eq!(m.jitter_margin_ok, jitter < 5.0e-9);
        previous = m;
    }
    c.seed += 1;
    let other = simulate_tank_transient(&c).unwrap().overall;
    assert_ne!(other.drive_input_j, previous.drive_input_j);
    assert_ne!(other.max_phase_skew_s, previous.max_phase_skew_s);
}

#[test]
fn both_time_step_bounds_and_work_limits_are_enforced() {
    use TankTransientError::*;
    let mut cfg = TankTransientConfig::default();
    let period = cfg.freq_hz.recip();
    cfg.dt_s = period / 64.0;
    assert!(cfg.validate().is_ok());
    cfg.dt_s = cfg.dt_s.next_up();
    assert_eq!(simulate_tank_transient(&cfg), Err(UnstableTimeStep));
    cfg.load_modulation_frac = 0.5;
    cfg.dt_s = 0.1 * (cfg.l_h * (cfg.c_base_f * 0.5)).sqrt();
    assert!(cfg.validate().is_ok());
    cfg.dt_s = cfg.dt_s.next_up();
    assert_eq!(cfg.validate(), Err(UnstableTimeStep));
    cfg.dt_s = period / 256.0;
    cfg.r_esr_ohm = 3.0 * cfg.l_h / cfg.dt_s;
    assert_eq!(cfg.validate(), Err(UnstableTimeStep));
    let mut stiff = TankTransientConfig::default();
    stiff.dt_s = 0.1 * (stiff.l_h * (stiff.c_base_f * 0.5)).sqrt();
    stiff.r_esr_ohm = 1.95 * stiff.l_h / stiff.dt_s;
    assert!(stiff.validate().is_ok());
    stiff.load_modulation_frac = 0.5;
    assert_eq!(stiff.validate(), Err(UnstableTimeStep));
    cfg.dt_s = f64::MIN_POSITIVE;
    assert_eq!(simulate_tank_transient(&cfg), Err(TooManySteps));
    for cycles in [0, MAX_CYCLES + 1, usize::MAX] {
        cfg.cycles = cycles;
        assert_eq!(cfg.validate(), Err(InvalidCycles));
    }
}

#[test]
fn reject_nonphysical_inputs_and_numeric_overflow() {
    let d = TankTransientConfig::default();
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0] {
        for cfg in [
            TankTransientConfig { l_h: x, ..d },
            TankTransientConfig { c_base_f: x, ..d },
            TankTransientConfig { r_esr_ohm: x, ..d },
            TankTransientConfig { drive_q: x, ..d },
            TankTransientConfig { freq_hz: x, ..d },
            TankTransientConfig { vdd_v: x, ..d },
            TankTransientConfig { dt_s: x, ..d },
        ] {
            assert!(simulate_tank_transient(&cfg).is_err());
        }
    }
    for x in [f64::NAN, f64::INFINITY, -1.0, 0.5_f64.next_up()] {
        assert!(
            TankTransientConfig {
                load_modulation_frac: x,
                ..d
            }
            .validate()
            .is_err()
        );
    }
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        let bound = d.freq_hz.recip() / (2 * family.phases()) as f64;
        for x in [f64::NAN, f64::INFINITY, -1.0, bound] {
            assert!(
                TankTransientConfig {
                    family,
                    jitter_rms_s: x,
                    ..d
                }
                .validate()
                .is_err()
            );
        }
    }
    assert_eq!(
        simulate_tank_transient(&TankTransientConfig {
            vdd_v: f64::MAX,
            ..d
        }),
        Err(TankTransientError::NumericOverflow)
    );
}

#[test]
fn deterministic_rendering_guards_every_numeric_section() {
    let mut r = simulate_tank_transient(&TankTransientConfig::default()).unwrap();
    for text in [r.to_json(), r.to_markdown()] {
        assert!(text.contains(PROVENANCE) && text.contains(TANK_TRANSIENT_SCHEMA_VERSION));
    }
    let original = r.to_json();
    let replay = simulate_tank_transient(&r.config).unwrap();
    assert_eq!(original, replay.to_json());
    assert_eq!(r.to_markdown(), replay.to_markdown());
    r.config.dt_s = f64::INFINITY;
    r.overall.loaded_q = f64::NEG_INFINITY;
    r.phases[1].lag_s = f64::NAN;
    r.phases[2].metrics.esr_loss_j = f64::NAN;
    let text = r.to_json();
    assert_eq!(text.matches(":null").count(), 4);
    assert!(!text.contains("NaN") && !text.contains("inf"));
    let script = r#"
import json, sys
def reject(value):
    raise ValueError(value)
def unique(pairs):
    assert len(pairs) == len(dict(pairs))
    return dict(pairs)
a, b = [json.loads(x, parse_constant=reject, object_pairs_hook=unique) for x in sys.argv[1:]]
assert a['schema_version'] == '1.0.0' and a['config']['family'] == 'Lal2'
assert a['config']['drive_q'] == 120.0
assert len(a['phases']) == 4
assert a['overall']['esr_loss_j'] == sum(p['metrics']['esr_loss_j'] for p in a['phases'])
assert all('[I] UNCALIBRATED' in p['metrics']['provenance'] for p in a['phases'])
assert b['config']['dt_s'] is None and b['overall']['loaded_q'] is None
assert b['phases'][1]['lag_s'] is None and b['phases'][2]['metrics']['esr_loss_j'] is None
"#;
    assert!(
        std::process::Command::new("python3")
            .args(["-I", "-B", "-c", script, &original, &text])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn absolute_time_waveforms_lag_by_a_slot_for_every_step() {
    for (family, phases) in [(ClockFamily::Lal2, 4), (ClockFamily::S2lal, 8)] {
        let c = TankTransientConfig {
            family,
            cycles: 2,
            ..Default::default()
        };
        let mut count = 0;
        let w = std::f64::consts::TAU * c.freq_hz;
        let r = simulate_with_samples(&c, |sample| {
            let angle =
                w * sample.time_s - std::f64::consts::TAU * sample.phase as f64 / phases as f64;
            let amplitude = 0.5 * c.vdd_v;
            assert!((sample.voltage_v / amplitude - 1.0 - angle.sin()).abs() < 1e-7);
            assert!((sample.current_a / (w * c.c_base_f * amplitude) - angle.cos()).abs() < 1e-7);
            count += 1;
        })
        .unwrap();
        assert_eq!(count, c.cycles * phases * r.steps_per_cycle);
        assert_eq!(r, simulate_tank_transient(&c).unwrap());
    }
}

#[test]
fn configurable_drive_q_sustains_high_q_steady_state_without_ringup() {
    let base = TankTransientConfig::default();
    let cfg = TankTransientConfig {
        r_esr_ohm: base.r_esr_ohm / 2.0,
        drive_q: 240.0,
        cycles: 32,
        ..base
    };
    let mut v_peak = 0.0_f64;
    let report = simulate_with_samples(&cfg, |s| {
        v_peak = v_peak.max(s.voltage_v);
    })
    .unwrap();
    let p = report.phases[0].metrics;
    let expected_loss = tank_loss_per_cycle_j(cfg.c_base_f, cfg.vdd_v, 240.0) * cfg.cycles as f64;
    assert!(v_peak <= cfg.vdd_v + 1e-7, "unexpected ring-up {v_peak}");
    assert!(p.peak_voltage_droop_v < 1e-7);
    close(p.stored_end_j, p.stored_start_j, 1e-6);
    close(p.esr_loss_j, expected_loss, 1e-7);
    close(p.unloaded_q, 240.0, 1e-13);
    close(p.loaded_q, 240.0, 1e-13);
    let mut overdriven_peak = 0.0_f64;
    let _ = simulate_with_samples(
        &TankTransientConfig {
            drive_q: 120.0,
            ..cfg
        },
        |s| {
            overdriven_peak = overdriven_peak.max(s.voltage_v);
        },
    )
    .unwrap();
    assert!(overdriven_peak > cfg.vdd_v + 0.05);
}

#[test]
fn high_esr_collapse_and_parametric_runaway_report_honest_metrics() {
    let base = TankTransientConfig::default();
    let eta_for_factor = |factor: f64| {
        simulate_tank_transient(&TankTransientConfig {
            r_esr_ohm: base.r_esr_ohm * factor,
            cycles: 256,
            ..base
        })
        .unwrap()
        .overall
    };
    let q120 = eta_for_factor(1.0);
    let q40 = eta_for_factor(3.0);
    let q1_2 = eta_for_factor(100.0);
    assert!(q120.effective_eta > q40.effective_eta);
    assert!(q40.effective_eta > q1_2.effective_eta);
    assert!(q1_2.effective_eta < 0.5);
    assert!(q120.loaded_q > q40.loaded_q && q40.loaded_q > q1_2.loaded_q);

    let sub_cfg = TankTransientConfig {
        load_modulation_frac: 0.05,
        cycles: 64,
        ..base
    };
    let mut sub_v = Vec::new();
    let sub_report = simulate_with_samples(&sub_cfg, |s| {
        if s.phase == 0 {
            sub_v.push(s.voltage_v);
        }
    })
    .unwrap();
    let sub = sub_report.phases[0].metrics;
    assert!(sub.load_dissipation_j < 0.0 && sub.esr_loss_j + sub.load_dissipation_j > 0.0);
    let mut sub_cycled = 0.0;
    for cyc in 0..sub_cfg.cycles {
        let sl = &sub_v[cyc * sub_report.steps_per_cycle..(cyc + 1) * sub_report.steps_per_cycle];
        let lo = sl.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = sl.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        sub_cycled += sub_cfg.c_base_f * (hi - lo).powi(2);
    }
    let credited = 1.0 - (sub.esr_loss_j + sub.load_dissipation_j) / sub_cycled;
    assert!(sub.effective_eta < credited - 1e-3);
    assert!(sub.effective_eta < 1.0);

    for (m_frac, cycles) in [(0.05, 128), (0.075, 128), (0.2, 128), (0.5, 8)] {
        let cfg = TankTransientConfig {
            load_modulation_frac: m_frac,
            cycles,
            ..base
        };
        let mut p0_samples = Vec::new();
        let report = simulate_with_samples(&cfg, |s| {
            if s.phase == 0 {
                p0_samples.push((s.cycle, s.time_s, s.voltage_v, s.current_a));
            }
        })
        .unwrap();
        let m = report.overall;
        assert!(m.load_dissipation_j < 0.0);
        assert!(m.esr_loss_j + m.load_dissipation_j <= 0.0);
        assert_eq!(m.effective_eta, 0.0);
        assert_eq!(m.loaded_q, 0.0);
        assert!(m.loaded_q < m.unloaded_q);
        assert!(m.energy_balance_rel_err < 1e-7);
        let period = cfg.freq_hz.recip();
        let w = std::f64::consts::TAU * cfg.freq_hz;
        let h = period / report.steps_per_cycle as f64;
        let q0 = cfg.c_base_f * p0_samples[0].2;
        let mut q_int = 0.0;
        let mut max_q_scale = cfg.c_base_f * cfg.vdd_v;
        let mut max_q_diff = 0.0_f64;
        for idx in (0..p0_samples.len() - 2).step_by(2) {
            q_int += (h / 3.0)
                * (p0_samples[idx].3 + 4.0 * p0_samples[idx + 1].3 + p0_samples[idx + 2].3);
            let t_loc = p0_samples[idx + 2].1 - p0_samples[idx + 2].0 as f64 * period;
            let cap = cfg.c_base_f * (1.0 - m_frac * (2.0 * w * t_loc).sin());
            let q_cur = cap * p0_samples[idx + 2].2;
            max_q_scale = max_q_scale.max(q_cur.abs());
            max_q_diff = max_q_diff.max((q_cur - q0 - q_int).abs());
        }
        assert!(max_q_diff / max_q_scale < 1e-6);
    }
}
