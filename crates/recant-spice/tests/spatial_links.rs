#![doc = "Spatial link decks, ngspice 45.2 measurement excerpts, budget comparisons and live replays."]

use recant_spice::spatial_links::*;

const WIRE: &str = "Circuit: spatial_links wire 6 6 1e0 6e1 2.5e-10 1.2e-13 1.8e1 2e-14 1e2 2e-14 3e-1 7e-1 1e-9 2.5e-10
sl_delay            =  7.320000e-12 targ=  4.132320e-09 trig=  4.125000e-09
sl_energy           =  6.16270e-15 from=  4.00000e-09 to=  6.00000e-09
sl_peak             =  3.920000e-04 at=  5.250000e-09
sl_rms              =  2.73797e-04 from=  4.00000e-09 to=  6.00000e-09
sl_start            =  1.291318e-52
sl_end = 1.291318495602559e-52
sl_high0            =  7.000000e-01
sl_low0             =  3.374079e-11
sl_high1            =  7.000000e-01
sl_low1             =  3.374079e-11
sl_stop = 6.000000000000000e-09
ngspice-45.2 done";

const HYBRID_BOND: &str = "Circuit: spatial_links hybrid_bond 2 6 1e-2 1e1 4e-10 8e-13 1.8e1 2e-14 1e2 2e-14 3e-1 7e-1 4e-10 1e-10
sl_delay            =  5.064000e-13 targ=  1.650506e-09 trig=  1.650000e-09
sl_energy           =  2.76811e-16 from=  1.60000e-09 to=  2.40000e-09
sl_peak             =  1.967407e-04 at=  1.801993e-09
sl_rms              =  1.38356e-04 from=  1.60000e-09 to=  2.40000e-09
sl_start            =  4.643399e-36
sl_end = 3.512203776210726e-41
sl_high0            =  7.000000e-01
sl_low0             =  3.024896e-11
sl_high1            =  7.000000e-01
sl_low1             =  2.326585e-11
sl_stop = 2.400000000000000e-09
ngspice-45.2 done";

const SERDES: &str = "Circuit: spatial_links serdes 8 6 2e0 2.5e0 2.5e-10 1e-13 4.5e1 2e-14 1e2 2e-14 3e-1 4e-1 2e-10 2e-11
sl_delay            =  1.045790e-11 targ=  8.204579e-10 trig=  8.100000e-10
sl_energy           =  2.93090e-13 from=  8.00000e-10 to=  1.20000e-09
sl_peak             =  2.182039e-03 at=  9.248133e-10
sl_rms              =  1.89485e-03 from=  8.00000e-10 to=  1.20000e-09
sl_start            =  1.320676e-14
sl_end = 1.320676242799936e-14
sl_high0            =  2.000795e-01
sl_low0             =  -2.000795e-01
sl_high1            =  2.000795e-01
sl_low1             =  -2.000795e-01
sl_stop = 1.200000000000000e-09
ngspice-45.2 done";

const WDM: &str = "Circuit: spatial_links wdm 1 6 2e0 6e1 2.5e-10 1.2e-13 5e1 1e-14 1e2 2e-14 3e-1 7e-1 4e-10 2e-11
sl_delay            =  3.097962e-11 targ=  1.640980e-09 trig=  1.610000e-09
sl_energy           =  1.68548e-13 from=  1.60000e-09 to=  2.40000e-09
sl_peak             =  1.033334e-03 at=  2.018378e-09
sl_rms              =  3.48904e-04 from=  1.60000e-09 to=  2.40000e-09
sl_start            =  8.888980e-18
sl_end = 8.888980065490764e-18
sl_high0            =  3.035381e-01
sl_low0             =  3.254643e-02
sl_high1            =  3.035378e-01
sl_low1             =  3.254679e-02
sl_stop = 2.400000000000000e-09
ngspice-45.2 done";

fn wire() -> LinkSpec {
    LinkSpec::nominal(LinkFabric::Wire)
}

fn close(observed: f64, expected: f64) {
    assert!(
        (observed - expected).abs() < 1e-8 * expected.abs(),
        "{observed} vs {expected}"
    );
}

fn values(deck: &str, prefix: &str) -> Vec<f64> {
    deck.lines()
        .filter(|line| line.starts_with(prefix))
        .map(|line| line.split_whitespace().last().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn deterministic_bounded_decks_and_window() {
    for mut s in LinkFabric::ALL.map(LinkSpec::nominal) {
        for (segments, cycles) in [(1, 3), (MAX_SEGMENTS, MAX_CYCLES)] {
            s.segments = segments;
            s.sim_cycles = cycles;
            let deck = build_deck(&s).unwrap();
            assert_eq!(deck, build_deck(&s).unwrap());
            assert!(deck.len() <= MAX_DECK_BYTES);
            assert!(deck.ends_with("quit\n.endc\n.end\n"));
            assert!(!deck.contains(".include"));
            let (from, to) = s.window_s().unwrap();
            close(from, (cycles - 2) as f64 * s.period_s);
            close(to - from, 2.0 * s.period_s);
            for op in ["integ watts", "max amps", "rms amps"] {
                assert!(deck.contains(&format!("{op} from={from:e} to={to:e}")));
            }
            assert!(deck.contains(".meas tran sl_delay TRIG v(tx)"));
            assert!(deck.contains("print sl_stop"));
            assert!(deck.contains("sl_high1 find v(rx)"));
        }
    }
}

#[test]
fn distributed_electrical_geometry_conserves_parasitics() {
    for fabric in [LinkFabric::Wire, LinkFabric::HybridBond, LinkFabric::SerDes] {
        let mut s = LinkSpec::nominal(fabric);
        for segments in [1, 7, MAX_SEGMENTS] {
            s.segments = segments;
            let d = build_deck(&s).unwrap();
            let r = values(&d, "Rtx");
            let c = values(&d, "Ctx");
            let l = values(&d, "Ltx");
            assert_eq!(r.len(), segments);
            assert_eq!(c.len(), segments + 1);
            close(r.iter().sum(), s.length_mm * s.r_ohm_per_mm);
            close(c.iter().sum(), s.length_mm * s.c_f_per_mm + s.load_f);
            close(c[0], s.length_mm * s.c_f_per_mm / (2 * segments) as f64);
            close(c[segments], c[0] + s.load_f);
            if fabric == LinkFabric::Wire {
                assert!(l.is_empty());
            } else {
                assert_eq!(l.len(), segments);
                close(l.iter().sum(), s.length_mm * s.l_h_per_mm);
                assert_eq!(d.matches(" * i(ltx").count(), segments);
            }
            if fabric == LinkFabric::SerDes {
                assert_eq!(values(&d, "Linv"), l);
                assert_eq!(values(&d, "Cinv"), c);
                assert_eq!(values(&d, "Rterm"), [s.termination_ohm]);
                assert!(d.contains(&format!("Esense rx 0 tx{segments} inv{segments} 1")));
                assert!(d.contains("Vinv inv 0 PULSE(4e-1 0e0"));
                assert!(d.contains("abs(i(vinv)) - i(vinv)"));
            } else {
                assert!(d.contains("let watts = -v(tx) * i(vtx)"));
            }
        }
    }
}

#[test]
fn optical_path_attenuates_power_and_accounts_for_receiver_bias() {
    let mut s = LinkSpec::nominal(LinkFabric::Wdm);
    let a = build_deck(&s).unwrap();
    s.length_mm *= 2.0;
    let b = build_deck(&s).unwrap();
    let gain = |d: &str| values(d, "Elaunch")[0];
    close(gain(&b) / gain(&a), 10f64.powf(-0.6 / 10.0));
    assert!(b.contains("TD=5.32e-11"));
    assert!(b.contains("Gphoto pd 0 light 0"));
    assert!(b.contains("Rfeedback rx pd"));
    assert!(b.contains(" - i(vbias)"));
    assert_eq!(values(&b, "Ctx0"), [s.modulator_f]);
    assert_eq!(values(&b, "Crx"), [s.load_f]);
}

#[test]
fn reject_invalid_physical_inputs() {
    let mut s = wire();
    for v in [
        f64::NAN,
        f64::NEG_INFINITY,
        f64::INFINITY,
        0.0,
        -1.0,
        f64::MAX,
        f64::MIN_POSITIVE,
    ] {
        macro_rules! reject {
            ($($field:ident),+) => {
                $({
                    s.$field = v;
                    assert_eq!(build_deck(&s), Err(LinkSignoffError::InvalidParameter(stringify!($field))));
                    s.$field = wire().$field;
                })+
            }
        }
        reject!(
            length_mm,
            r_ohm_per_mm,
            l_h_per_mm,
            c_f_per_mm,
            driver_ohm,
            load_f,
            termination_ohm,
            modulator_f,
            loss_db_per_mm,
            vdd_v,
            period_s,
            rise_time_s
        );
    }
    s.rise_time_s = s.period_s * 0.5;
    assert!(s.validate().is_err());
    let mut w = LinkSpec::nominal(LinkFabric::Wdm);
    w.length_mm = 10.0;
    assert!(w.validate().is_err());
}

#[test]
fn reject_unbounded_work_and_duplicate_cases() {
    for segments in [0, MAX_SEGMENTS + 1, usize::MAX] {
        assert!(build_deck(&LinkSpec { segments, ..wire() }).is_err());
    }
    for sim_cycles in [0, 2, MAX_CYCLES + 1, usize::MAX] {
        assert!(
            build_deck(&LinkSpec {
                sim_cycles,
                ..wire()
            })
            .is_err()
        );
    }
    assert!(evaluate_suite(&[], false).is_err());
    assert!(evaluate_suite(&[wire(), wire()], false).is_err());
    let mut sweep: Vec<_> = (0..MAX_SWEEP_CASES)
        .map(|i| LinkSpec {
            name: i.to_string(),
            ..wire()
        })
        .collect();
    assert_eq!(
        evaluate_suite(&sweep, false).unwrap().len(),
        MAX_SWEEP_CASES
    );
    sweep.push(wire());
    assert!(evaluate_suite(&sweep, false).is_err());
}

#[test]
fn replay_measured_windows_and_denominators() {
    for (s, (log, energy, delay, swing)) in
        LinkFabric::ALL.map(LinkSpec::nominal).into_iter().zip([
            (WIRE, 3.08135, 7.32, 0.7),
            (HYBRID_BOND, 0.1384055, 0.5064, 0.7),
            (SERDES, 73.272499393, 10.4579, 0.400159),
            (WDM, 42.137, 30.97962, 0.27099101),
        ])
    {
        let m = parse_log(&s, log).unwrap();
        close(m.energy_fj_per_bit, energy);
        close(m.delay_ps, delay);
        close(m.swing_v, swing);
        if matches!(s.fabric, LinkFabric::Wire | LinkFabric::HybridBond) {
            close(
                m.eta_recovery.unwrap(),
                1.0 - energy / s.reference_fj().unwrap(),
            );
        } else {
            assert_eq!(m.eta_recovery, None);
        }
    }
}

#[test]
fn reject_incomplete_or_ambiguous_transcripts() {
    for line in WIRE.lines() {
        assert!(
            parse_log(&wire(), &WIRE.replace(line, "")).is_err(),
            "{line}"
        );
        assert!(
            parse_log(&wire(), &WIRE.replace(line, &format!("{line}\n{line}"))).is_err(),
            "{line}"
        );
    }
    for (old, new) in [
        ("45.2", "45.1"),
        ("4.00000e-09", "3.00000e-09"),
        ("5.250000e-09", "0"),
        ("6.000000000000000e-09", "5e-9"),
        ("4.125000e-09", "NaN"),
        ("6.16270e-15", "NaN"),
        ("3.920000e-04", "inf"),
        ("2.73797e-04", "1e-1"),
        ("3.920000e-04", "0"),
        ("7.320000e-12", "0"),
        ("6.16270e-15", "0"),
        ("6.16270e-15", "1e308"),
        ("6.16270e-15", "-1"),
        ("7.000000e-01", "3.374079e-11"),
        ("sl_end =", "sl_end = invalid"),
        ("1.291318e-52", "-1e-25"),
    ] {
        assert!(
            parse_log(&wire(), &WIRE.replace(old, new)).is_err(),
            "{old} -> {new}"
        );
    }
    for suffix in [
        "Error: transient",
        "doAnalyses: TRAN: Timestep too small",
        "simulation aborted",
    ] {
        assert!(parse_log(&wire(), &format!("{WIRE}\n{suffix}")).is_err());
    }
    assert!(parse_log(&wire(), &" ".repeat(262145)).is_err());
    assert!(
        parse_log(
            &LinkSpec {
                length_mm: 2.0,
                ..wire()
            },
            WIRE
        )
        .is_err()
    );
}

#[test]
fn recovery_and_drift_are_fail_closed() {
    for e in ["1e-40", "2e-13"] {
        assert_eq!(
            parse_log(&wire(), &WIRE.replace("6.16270e-15", e)),
            Err(LinkSignoffError::InvalidMeasurement("eta_recovery"))
        );
    }
    for value in ["1.291318e-52", "1.291318495602559e-52"] {
        assert_eq!(
            parse_log(&wire(), &WIRE.replace(value, "7e-17")),
            Err(LinkSignoffError::InvalidMeasurement(
                "stored_energy_drift_ratio"
            ))
        );
    }
    let log = WIRE.replace("1.291318495602559e-52", "3e-17");
    let m = parse_log(&wire(), &log).unwrap();
    close(m.energy_fj_per_bit, 3.06635);
    close(m.stored_energy_drift_ratio, 3e-17 / 6.16270e-15);
}

#[test]
fn one_bit_nominal_budgets_track_distance() {
    let mut specs = LinkFabric::ALL.map(LinkSpec::nominal);
    let a = evaluate_suite(&specs, false).unwrap();
    for (name, energy, delay) in [
        ("wire", 10.0, 20.0),
        ("hybrid_bond", 5.06, 10.0005),
        ("serdes", 502.0, 222.0),
        ("wdm", 120.0, 220.0),
    ] {
        close(a[name].budget_fj_per_bit, energy);
        close(a[name].budget_ps, delay);
        assert_eq!(a[name].verdict(), LinkSignoffVerdict::NotRun);
    }
    for s in &mut specs {
        s.length_mm *= 2.0;
    }
    let b = evaluate_suite(&specs, false).unwrap();
    for (key, row) in &b {
        assert!(row.budget_ps > a[key].budget_ps);
        if key != "wdm" {
            assert!(row.budget_fj_per_bit > a[key].budget_fj_per_bit);
            assert!(row.spec.reference_fj().unwrap() > a[key].spec.reference_fj().unwrap());
        }
    }
}

#[test]
fn deterministic_reports_preserve_provenance_and_escape_cells() {
    let mut specs = LinkFabric::ALL.map(LinkSpec::nominal);
    specs[0].name = "x|y\\z\n\"<tag>".into();
    let a = evaluate_suite(&specs, false).unwrap();
    specs.reverse();
    let mut b = evaluate_suite(&specs, false).unwrap();
    assert_eq!(a, b);
    let json = suite_to_json(&a);
    let md = suite_to_markdown(&a);
    assert_eq!(json, suite_to_json(&b));
    assert_eq!(md, suite_to_markdown(&b));
    assert!(json.contains("recant.spice.spatial_links.v1"));
    assert!(json.contains("x|y\\\\z\\n\\\"<tag>"));
    assert!(md.contains("x\\|y\\\\z \"&lt;tag&gt;"));
    for report in [json, md] {
        assert!(report.contains("[I] UNCALIBRATED"));
        assert!(!report.contains("ngspice 45.2 transient"));
    }
    let r = b.get_mut("wdm").unwrap();
    r.transient = Some(parse_log(&r.spec, WDM).unwrap());
    r.budget_ps = f64::INFINITY;
    assert_eq!(r.verdict(), LinkSignoffVerdict::Fail);
    r.budget_fj_per_bit = f64::NAN;
    r.transient.as_mut().unwrap().peak_a = f64::INFINITY;
    for report in [suite_to_json(&b), suite_to_markdown(&b)] {
        assert!(report.contains("ngspice 45.2 transient"));
        assert!(!report.contains("NaN") && !report.contains("inf"));
    }
}

#[test]
fn measured_budgets_and_eye_can_fail() {
    let mut suite = evaluate_suite(&[wire()], false).unwrap();
    let r = suite.get_mut("wire").unwrap();
    r.transient = Some(parse_log(&r.spec, WIRE).unwrap());
    assert_eq!(r.verdict(), LinkSignoffVerdict::Pass);
    for (energy, delay) in [(1.0, 20.0), (10.0, 5.0)] {
        r.budget_fj_per_bit = energy;
        r.budget_ps = delay;
        assert_eq!(r.verdict(), LinkSignoffVerdict::Fail);
    }
    r.budget_ps = 20.0;
    r.transient.as_mut().unwrap().peak_a = f64::NAN;
    assert_eq!(r.verdict(), LinkSignoffVerdict::Fail);
    r.transient = Some(parse_log(&wire(), &WIRE.replace("7.000000e-01", "0.05")).unwrap());
    assert_eq!(r.verdict(), LinkSignoffVerdict::Fail);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn live_four_fabrics() {
    let suite = evaluate_suite(&LinkFabric::ALL.map(LinkSpec::nominal), true).unwrap();
    assert_eq!(suite.len(), 4);
    for r in suite.values() {
        assert_eq!(r.verdict(), LinkSignoffVerdict::Pass, "{r:?}");
        let m = r.transient.unwrap();
        assert!(m.energy_fj_per_bit > 0.0 && m.delay_ps > 0.0);
        assert!(m.peak_a >= m.rms_a && m.rms_a > 0.0);
        assert!(m.stored_energy_drift_ratio <= 0.01);
        assert!(m.swing_v > 0.2);
        match r.spec.fabric {
            LinkFabric::HybridBond | LinkFabric::Wire => {
                assert!((0.0..1.0).contains(&m.eta_recovery.unwrap()))
            }
            _ => assert!(m.eta_recovery.is_none()),
        }
    }
    assert!(suite_to_json(&suite).contains(SPICE_PROVENANCE));
    let w = &suite["wire"];
    let i =
        (w.spec.length_mm * w.spec.c_f_per_mm + w.spec.load_f) * w.spec.vdd_v / w.spec.rise_time_s;
    assert!((w.transient.unwrap().peak_a / i - 1.0).abs() < 0.01);
    let s = &suite["serdes"].spec;
    let expected = 2.0 * s.vdd_v * s.termination_ohm
        / (s.termination_ohm + 2.0 * (s.driver_ohm + s.length_mm * s.r_ohm_per_mm));
    assert!((suite["serdes"].transient.unwrap().swing_v / expected - 1.0).abs() < 0.02);
    recant_spice::ngspice::assert_budget_kept();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn live_geometry_and_loss_response() {
    for mut s in LinkFabric::ALL.map(LinkSpec::nominal) {
        let a = run_ngspice(&s).unwrap();
        s.length_mm *= 1.5;
        let b = run_ngspice(&s).unwrap();
        assert!(b.delay_ps > a.delay_ps);
        match s.fabric {
            LinkFabric::Wire | LinkFabric::HybridBond => {
                assert!(b.energy_fj_per_bit > a.energy_fj_per_bit)
            }
            _ => assert!(b.swing_v < a.swing_v),
        }
    }
    recant_spice::ngspice::assert_budget_kept();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn live_termination_and_attenuation_can_exceed_limits() {
    let mut serial = LinkSpec::nominal(LinkFabric::SerDes);
    serial.period_s = 2e-9;
    serial.rise_time_s = 100e-12;
    let mut optical = LinkSpec::nominal(LinkFabric::Wdm);
    optical.loss_db_per_mm = 5.0;
    let suite = evaluate_suite(&[serial, optical], true).unwrap();
    let s = &suite["serdes"];
    let w = &suite["wdm"];
    assert!(s.transient.unwrap().energy_fj_per_bit > s.budget_fj_per_bit);
    assert!(w.transient.unwrap().swing_v < 0.1 * w.spec.vdd_v);
    assert_eq!(s.verdict(), LinkSignoffVerdict::Fail);
    assert_eq!(w.verdict(), LinkSignoffVerdict::Fail);
    recant_spice::ngspice::assert_budget_kept();
}
