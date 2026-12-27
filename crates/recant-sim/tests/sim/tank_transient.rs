//! Physical references, convergence, jitter and input boundaries.

use recant_sim::tank::tank_loss_per_cycle_j;
use recant_sim::tank_transient::*;
use std::collections::{BTreeMap, BTreeSet};

type Res<T> = Result<T, &'static str>;

fn parse_json(mut src: &str) -> Res<BTreeMap<String, String>> {
    const WS: [char; 4] = [' ', '\t', '\n', '\r'];
    fn digs(s: &mut &str) -> Res<()> {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        (n > 0).then(|| *s = &s[n..]).ok_or("digit")
    }
    fn jstr(s: &mut &str) -> Res<String> {
        *s = s.strip_prefix('"').ok_or("quote")?;
        let mut out = String::new();
        while let Some(c) = s.chars().next() {
            *s = &s[c.len_utf8()..];
            match c {
                '"' => return Ok(out),
                '\0'..='\x1f' => return Err("ctrl"),
                '\\' => {
                    let e = s.chars().next().ok_or("eof")?;
                    *s = &s[e.len_utf8()..];
                    if let Some(i) = "\"\\/bfnrt".find(e) {
                        out.push(b"\"\\/\x08\x0c\n\r\t"[i] as char);
                    } else if e == 'u' {
                        let h = s.get(..4).ok_or("u")?;
                        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                            return Err("u");
                        }
                        *s = &s[4..];
                        let cp = u32::from_str_radix(h, 16).map_err(|_| "u")?;
                        out.push(char::from_u32(cp).ok_or("cp")?);
                    } else {
                        return Err("esc");
                    }
                }
                _ => out.push(c),
            }
        }
        Err("eof")
    }
    fn val(s: &mut &str, path: &str, out: &mut BTreeMap<String, String>) -> Res<()> {
        *s = s.trim_start_matches(WS);
        if let Some(r) = s.strip_prefix('{') {
            *s = r.trim_start_matches(WS);
            let mut seen = BTreeSet::new();
            while !s.starts_with('}') {
                if !seen.is_empty() {
                    *s = s.strip_prefix(',').ok_or(",")?.trim_start_matches(WS);
                }
                let k = jstr(s)?;
                if !seen.insert(k.clone()) {
                    return Err("dup");
                }
                *s = s.trim_start_matches(WS).strip_prefix(':').ok_or(":")?;
                let next = if path.is_empty() {
                    k
                } else {
                    format!("{path}.{k}")
                };
                val(s, &next, out)?;
                *s = s.trim_start_matches(WS);
            }
            *s = &s[1..];
            return Ok(());
        }
        if let Some(r) = s.strip_prefix('[') {
            *s = r.trim_start_matches(WS);
            let mut idx = 0usize;
            while !s.starts_with(']') {
                if idx > 0 {
                    *s = s.strip_prefix(',').ok_or(",")?;
                }
                val(s, &format!("{path}.{idx}"), out)?;
                idx += 1;
                *s = s.trim_start_matches(WS);
            }
            *s = &s[1..];
            out.insert(format!("{path}.#"), idx.to_string());
            return Ok(());
        }
        if s.starts_with('"') {
            out.insert(path.to_owned(), format!("\"{}\"", jstr(s)?));
            return Ok(());
        }
        for lit in ["true", "false", "null"] {
            if let Some(r) = s.strip_prefix(lit) {
                *s = r;
                out.insert(path.to_owned(), lit.to_owned());
                return Ok(());
            }
        }
        let orig = *s;
        *s = s.strip_prefix('-').unwrap_or(s);
        if let Some(r) = s.strip_prefix('0') {
            *s = r;
        } else {
            digs(s)?;
        }
        if let Some(r) = s.strip_prefix('.') {
            *s = r;
            digs(s)?;
        }
        if let Some(r) = s.strip_prefix(['e', 'E']) {
            *s = r.strip_prefix(['+', '-']).unwrap_or(r);
            digs(s)?;
        }
        let slice = &orig[..orig.len() - s.len()];
        if !slice.parse::<f64>().is_ok_and(f64::is_finite) {
            return Err("inf");
        }
        out.insert(path.to_owned(), slice.to_owned());
        Ok(())
    }
    let mut out = BTreeMap::new();
    val(&mut src, "", &mut out)?;
    src.trim_start_matches(WS)
        .is_empty()
        .then_some(out)
        .ok_or("tail")
}

fn simpson_charge_err(
    cfg: &TankTransientConfig,
    samples: &[(usize, f64, f64, f64)],
    steps: usize,
    scale_by_peak: bool,
) -> f64 {
    let period = cfg.freq_hz.recip();
    let w = std::f64::consts::TAU * cfg.freq_hz;
    let h = period / steps as f64;
    let q0 = cfg.c_base_f * samples[0].2;
    let (mut q_int, mut scale, mut max_diff) = (0.0, cfg.c_base_f * cfg.vdd_v, 0.0_f64);
    for idx in (0..samples.len() - 2).step_by(2) {
        q_int += (h / 3.0) * (samples[idx].3 + 4.0 * samples[idx + 1].3 + samples[idx + 2].3);
        let t_loc = samples[idx + 2].1 - samples[idx + 2].0 as f64 * period;
        let cap = cfg.c_base_f * (1.0 - cfg.load_modulation_frac * (2.0 * w * t_loc).sin());
        let q_cur = cap * samples[idx + 2].2;
        if scale_by_peak {
            scale = scale.max(q_cur.abs());
        }
        max_diff = max_diff.max((q_cur - q0 - q_int).abs());
    }
    max_diff / scale
}

fn cycled_energy(v: &[f64], steps: usize, cycles: usize, c_base_f: f64) -> f64 {
    (0..cycles)
        .map(|c| {
            let sl = &v[c * steps..(c + 1) * steps];
            let lo = sl.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = sl.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            c_base_f * (hi - lo).powi(2)
        })
        .sum()
}

fn p0_run(cfg: &TankTransientConfig) -> (TankTransientReport, Vec<(usize, f64, f64, f64)>) {
    let mut samples = Vec::new();
    let report = simulate_with_samples(cfg, |s| {
        if s.phase == 0 {
            samples.push((s.cycle, s.time_s, s.voltage_v, s.current_a));
        }
    })
    .unwrap();
    (report, samples)
}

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
    let (fine, fine_samples) = p0_run(&cfg);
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
    let max_q_err = simpson_charge_err(&cfg, &fine_samples, fine.steps_per_cycle, false);
    assert!(max_q_err < 1e-8, "charge conservation err {max_q_err}");
    let v_p0: Vec<f64> = fine_samples.iter().map(|x| x.2).collect();
    let cycled_p0 = cycled_energy(&v_p0, fine.steps_per_cycle, cfg.cycles, cfg.c_base_f);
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
        let cfg = TankTransientConfig {
            load_modulation_frac: load,
            ..Default::default()
        };
        let m = simulate_tank_transient(&cfg).unwrap().overall;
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
        let cfg = TankTransientConfig {
            load_modulation_frac: x,
            ..d
        };
        assert!(cfg.validate().is_err());
    }
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        let bound = d.freq_hz.recip() / (2 * family.phases()) as f64;
        for x in [f64::NAN, f64::INFINITY, -1.0, bound] {
            let cfg = TankTransientConfig {
                family,
                jitter_rms_s: x,
                ..d
            };
            assert!(cfg.validate().is_err());
        }
    }
    let over = TankTransientConfig {
        vdd_v: f64::MAX,
        ..d
    };
    assert_eq!(
        simulate_tank_transient(&over),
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
    let (a, b) = (parse_json(&original).unwrap(), parse_json(&text).unwrap());
    assert_eq!(a["schema_version"], "\"1.0.0\"");
    assert_eq!(a["config.family"], "\"Lal2\"");
    assert_eq!(a["config.drive_q"].parse::<f64>().unwrap(), 120.0);
    assert_eq!(a["phases.#"], "4");
    let esr_sum: f64 = (0..4)
        .map(|i| {
            a[&format!("phases.{i}.metrics.esr_loss_j")]
                .parse::<f64>()
                .unwrap()
        })
        .sum();
    assert_eq!(a["overall.esr_loss_j"].parse::<f64>().unwrap(), esr_sum);
    for i in 0..4 {
        assert!(a[&format!("phases.{i}.metrics.provenance")].contains("[I] UNCALIBRATED"));
    }
    for path in [
        "config.dt_s",
        "overall.loaded_q",
        "phases.1.lag_s",
        "phases.2.metrics.esr_loss_j",
    ] {
        assert_eq!(b[path], "null");
    }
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
    let over = TankTransientConfig {
        drive_q: 120.0,
        ..cfg
    };
    let _ = simulate_with_samples(&over, |s| {
        overdriven_peak = overdriven_peak.max(s.voltage_v)
    })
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
    let (sub_report, sub_samples) = p0_run(&sub_cfg);
    let sub_v: Vec<f64> = sub_samples.iter().map(|x| x.2).collect();
    let sub = sub_report.phases[0].metrics;
    assert!(sub.load_dissipation_j < 0.0 && sub.esr_loss_j + sub.load_dissipation_j > 0.0);
    let sub_cycled = cycled_energy(
        &sub_v,
        sub_report.steps_per_cycle,
        sub_cfg.cycles,
        sub_cfg.c_base_f,
    );
    let credited = 1.0 - (sub.esr_loss_j + sub.load_dissipation_j) / sub_cycled;
    assert!(sub.effective_eta < credited - 1e-3);
    assert!(sub.effective_eta < 1.0);

    for (m_frac, cycles) in [(0.05, 128), (0.075, 128), (0.2, 128), (0.5, 8)] {
        let cfg = TankTransientConfig {
            load_modulation_frac: m_frac,
            cycles,
            ..base
        };
        let (report, p0_samples) = p0_run(&cfg);
        let m = report.overall;
        assert!(m.load_dissipation_j < 0.0);
        assert!(m.esr_loss_j + m.load_dissipation_j <= 0.0);
        assert_eq!(m.effective_eta, 0.0);
        assert_eq!(m.loaded_q, 0.0);
        assert!(m.loaded_q < m.unloaded_q);
        assert!(m.energy_balance_rel_err < 1e-7);
        assert!(simpson_charge_err(&cfg, &p0_samples, report.steps_per_cycle, true) < 1e-6);
    }
}
