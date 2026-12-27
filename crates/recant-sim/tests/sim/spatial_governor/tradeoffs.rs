use super::*;
use pareto::{frontier, sweep};
use report::comparison_report;

#[test]
fn measured_sweeps_retain_all_and_only_non_dominated_objectives() {
    let p = GovernorPolicy::default();
    let targets = [80.0, 40.0, 30.0, 55.0, 70.0, 35.0, 40.0];
    for (name, t, c) in canonical() {
        let points = sweep(&t, &c, &p, &targets).unwrap();
        assert_eq!(points.len(), targets.len());
        for pair in points.windows(2) {
            assert!(pair[0].target_c <= pair[1].target_c);
            assert!(pair[0].peak_temp_c <= pair[1].peak_temp_c);
            if pair[1].target_c <= 70.0 {
                assert!(pair[0].delivered_work_fraction <= pair[1].delivered_work_fraction);
            }
        }
        let best = frontier(&points);
        assert!(best.len() >= 3 && best.len() < points.len(), "{name}");
        for pair in best.windows(2) {
            assert!(pair[0].peak_temp_c < pair[1].peak_temp_c);
            assert!(pair[0].delivered_work_fraction < pair[1].delivered_work_fraction);
        }
        for candidate in &points {
            let dominated = points.iter().any(|other| {
                other.peak_temp_c <= candidate.peak_temp_c
                    && other.delivered_work_fraction >= candidate.delivered_work_fraction
                    && (other.peak_temp_c < candidate.peak_temp_c
                        || other.delivered_work_fraction > candidate.delivered_work_fraction
                        || other.target_c < candidate.target_c)
            });
            assert_eq!(best.contains(candidate), !dominated, "{name} {candidate:?}");
        }
        let mut reversed = points;
        reversed.reverse();
        assert_eq!(frontier(&reversed), best);
        if name == "supercritical_runaway_onset" {
            assert_eq!(best.last().unwrap().target_c, 70.0);
        }
    }
}

#[test]
fn invalid_sweeps_cannot_emit_partial_results() {
    let (t, c) = planar_2lal_step();
    let p = GovernorPolicy::default();
    assert!(sweep(&t, &c, &p, &[]).is_err());
    for x in [f64::NAN, f64::INFINITY, 25.0, 125.0] {
        assert!(sweep(&t, &c, &p, &[55.0, x]).is_err());
    }
    let bad = GovernorPolicy {
        target_c: 130.0,
        ..p
    };
    assert!(sweep(&t, &c, &bad, &[55.0]).is_err());
    assert!(comparison_report(&[], &p, &[55.0]).is_err());
}

#[test]
fn reports_escape_hostile_names_and_repeat_byte_for_byte() {
    let (t, mut c) = photonic_wdm_burst();
    c.steps = 40;
    let cases = [("a\"\\|\n\0<>&`λ", t, c)];
    let report = || comparison_report(&cases, &GovernorPolicy::default(), &[30.0, 55.0]).unwrap();
    let a = report();
    assert_eq!(a, report());
    assert!(a.json.contains(r#""name":"a\"\\|\u000a\u0000<>&`λ""#));
    assert!(
        a.markdown
            .contains(r#"a&#34;&#92;&#124;\u{a}\u{0}&#60;&#62;&#38;&#96;λ"#)
    );
    for s in [&a.json, &a.markdown] {
        assert!(s.contains("[I] UNCALIBRATED"));
        assert!(s.contains("open_loop") && s.contains("governed"));
        assert!(!s.contains("NaN") && !s.contains("inf"));
    }
    assert!(a.json.contains(r#""edition":"2028""#));
    assert!(a.json.contains(r#""min_phase_deg":null"#));
    assert!(a.json.contains(r#""frontier":[{"target_c":30.0"#));
    assert!(
        a.markdown
            .contains("| Target °C | Peak °C | Work fraction |")
    );
}
