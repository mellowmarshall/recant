//! Integration tests for the 4-link comparison suite, 160-configuration Kahn
//! stall-invariance torture suite, strict RFC 8259 JSON, and escaped Markdown.

use std::io::Write;
use std::process::{Command, Stdio};

use recant_engine::gals_exec::Dir;
use recant_engine::spatial_fabric::{SpatialLinkKind, TORTURE_DEPTHS, build_spatial_fabric_report};

#[test]
fn four_link_report_and_160_config_torture_suite_with_strict_json_and_md() {
    let mut report = build_spatial_fabric_report(500_000).unwrap();
    let again = build_spatial_fabric_report(500_000).unwrap();
    assert_eq!(report.to_json(), again.to_json());
    assert_eq!(report.to_markdown(), again.to_markdown());

    assert_eq!(report.comparison_rows.len(), 16);
    assert!(report.torture_summary.total_configs >= 100);
    assert_eq!(report.torture_summary.total_configs, 160);
    assert_eq!(
        report.torture_summary.passed_configs,
        report.torture_summary.total_configs
    );
    assert_eq!(report.torture_summary.fifo_depths, TORTURE_DEPTHS);
    assert_eq!(report.torture_summary.total_internal_burn, 0);
    assert!(report.torture_summary.total_forward_stalls > 0);
    assert!(report.torture_summary.max_forward_stalls > 0);
    assert!(
        report
            .torture_cases
            .iter()
            .any(|c| c.clock_profile == "prime_100_137")
    );
    assert!(
        report
            .torture_cases
            .iter()
            .any(|c| c.clock_profile == "prime_173_211")
    );
    for kind in SpatialLinkKind::ALL {
        let count = report
            .torture_cases
            .iter()
            .filter(|c| c.link_kind == kind)
            .count();
        assert_eq!(count, 40);
    }
    let mut total_send = 0u64;
    let mut total_recv = 0u64;
    for row in &report.comparison_rows {
        assert!(row.horizon_reject_verified);
        assert!(row.backward_restored);
        assert_eq!(row.forward.direction, Dir::Forward);
        assert_eq!(row.backward.direction, Dir::Backward);
        assert_eq!(row.forward.internal_burn, 0);
        assert_eq!(row.backward.internal_burn, 0);
        assert_eq!(row.committed_words, row.output.len() as u64);
        assert_eq!(row.forward.eo_events, row.backward.oe_events);
        assert_eq!(row.forward.oe_events, row.backward.eo_events);
        assert!(row.forward.throughput_words_per_ns > 0.0);
        let island_send: u64 = row
            .forward
            .islands
            .iter()
            .map(|i| i.ticks.send_stalls)
            .sum();
        let island_recv: u64 = row
            .forward
            .islands
            .iter()
            .map(|i| i.ticks.recv_stalls)
            .sum();
        assert_eq!(row.forward.total_send_stalls, island_send);
        assert_eq!(row.forward.total_recv_stalls, island_recv);
        total_send += row.forward.total_send_stalls;
        total_recv += row.forward.total_recv_stalls;
        if row.link_kind != SpatialLinkKind::OpticalWdm {
            assert_eq!(row.forward.eoe_events(), 0);
            assert_eq!(row.backward.eoe_events(), 0);
        } else {
            assert!(row.forward.eoe_events() > 0);
            if row.workload != "arx_feistel" {
                assert!(
                    row.forward
                        .links
                        .iter()
                        .any(|l| l.eo_events == 0 && l.oe_events == 0)
                );
            }
        }
    }
    assert!(total_send > 0);
    assert!(total_recv > 0);

    report.comparison_rows[0].workload = "bad&<>|`\\\x07\u{2028}row".into();
    report.comparison_rows[0].forward.conversion_pj = -0.0;
    report.comparison_rows[0].forward.transport_pj = -1e-12;
    report.comparison_rows[1].forward.total_pj = f64::NAN;
    let mutated_json = report.to_json();
    let mutated_md = report.to_markdown();
    assert!(mutated_md.contains("[I] UNCALIBRATED"));
    assert!(mutated_md.contains("bad&amp;&lt;&gt;&#124;&#96;&#92;"));
    assert!(!mutated_md.contains("-0.0"));
    assert!(!mutated_json.contains("-0.0"));

    let clean_json = again.to_json();
    let clean_md = again.to_markdown();
    assert!(!clean_json.contains("-0.0"));
    assert!(!clean_md.contains("-0.0"));
    assert!(clean_md.contains("[I] UNCALIBRATED"));

    let script = r#"
import json, sys
def reject(v):
    raise ValueError(v)
def unique(pairs):
    assert len(pairs) == len(dict(pairs)), "duplicate json key"
    return dict(pairs)
lines = [line for line in sys.stdin if line.strip()]
clean = json.loads(lines[0], parse_constant=reject, object_pairs_hook=unique)
mutated = json.loads(lines[1], parse_constant=reject, object_pairs_hook=unique)
assert "[I] UNCALIBRATED" in clean["provenance"]
assert clean["calibration_tag"] == "[I] UNCALIBRATED"
assert len(clean["comparison_rows"]) == 16
assert clean["torture_summary"]["total_configs"] == 160
assert clean["torture_summary"]["passed_configs"] == 160
assert clean["torture_summary"]["total_internal_burn"] == 0
assert len(clean["torture_cases"]) == 160
assert mutated["comparison_rows"][0]["forward"]["conversion_pj"] == 0.0
assert mutated["comparison_rows"][1]["forward"]["total_pj"] is None
"#;
    let mut child = Command::new("python3")
        .args(["-I", "-B", "-c", script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(clean_json.as_bytes()).unwrap();
    stdin.write_all(mutated_json.as_bytes()).unwrap();
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
