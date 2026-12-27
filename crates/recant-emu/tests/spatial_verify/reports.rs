use super::*;

#[test]
fn canonical_matrix_has_no_silent_loss_and_two_stable_renderings() {
    let a = run_suite(cases::canonical()).unwrap();
    let b = run_suite(cases::canonical().into_iter().rev()).unwrap();
    assert!(a.passed());
    let mut total = 0;
    for (name, expected) in [
        ("linear", 5),
        ("diamond", 12),
        ("heterogeneous", 52),
        ("multi-rate burst", 14),
        ("commit horizon", 6),
    ] {
        let case = &a.cases[name];
        assert_eq!(case.policies.len(), 4);
        for policy in SchedulePolicy::ALL {
            let row = &case.policies[&policy];
            assert!(row.comparison.equivalent());
            assert_eq!(row.faults.len(), expected);
            for fault in &row.faults {
                assert_ne!(fault.outcome, Outcome::Masked);
                assert!(!fault.affected.is_empty());
                total += 1;
            }
        }
    }
    assert_eq!(total, 356);
    let json = a.to_json();
    let md = a.to_markdown();
    assert_eq!(json, b.to_json());
    assert_eq!(md, b.to_markdown());
    assert!(
        json.starts_with(r#"{"schema":"recant.emu.spatial_verify.v1","passed":true,"cases":["#)
    );
    assert!(json.contains(r#""peak_delta":[[1,-2]],"stall_delta":3,"makespan_delta_ps":0"#));
    assert!(json.contains(r#""horizon":[2,1],"channels":[{"channel":1,"occupancy":0,"peak":1,"stalls":3,"receipts":[9]}"#));
    for link in ["wire", "hybrid_bond", "serdes", "wdm"] {
        assert!(json.contains(&format!(r#""link":"{link}""#)));
    }
    for (name, count) in [
        ("RegisterBitFlip", 52),
        ("ChannelWordFlip", 100),
        ("ChannelDrop", 100),
        ("ChannelDuplicate", 100),
        ("PostHorizonReverse", 4),
    ] {
        assert_eq!(json.matches(&format!(r#""kind":"{name}""#)).count(), count);
        assert_eq!(md.matches(name).count(), count);
    }
    assert!(md.contains(
        "| multi-rate burst | RoundRobin | 8 | 8 | 2 | 4 | 3 | 75 | 0 | 1=-2 | — | true |"
    ));
}

#[test]
fn control_text_cannot_split_cells_and_empty_work_is_finite() {
    let mut spec = image("HALT");
    spec.islands[0].actions.clear();
    let name = "x|<>&`\\\"\n\r\u{1}\t";
    let suite = run_suite([(name, spec.clone())]).unwrap();
    let json = suite.to_json();
    assert!(json.contains(r#"x|<>&`\\\"\n\r\u0001\t"#));
    assert_eq!(json.matches(r#""speedup":0.0000"#).count(), 4);
    assert!(!json.contains("NaN") && !json.contains("inf"));
    let md = suite.to_markdown();
    assert_eq!(md.matches("x&#124;&lt;&gt;&amp;&#96;&#92;").count(), 4);
    assert!(!md.contains("x|"));
    assert_eq!(
        run_suite([(name, spec.clone()), (name, spec)]),
        Err(VerifyError::DuplicateCase(name.into()))
    );
}
