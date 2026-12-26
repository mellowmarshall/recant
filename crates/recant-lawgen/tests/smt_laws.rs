//! Standalone structural checks of the generated SMT barrel, park-retention,
//! and dual-issue hazard law cases before assembly or core execution.

use std::collections::BTreeSet;

use recant_lawgen::smt_laws::{HazardExpectation, SmtLawKind, generate_smt_law_cases};

#[test]
fn smt_law_cases_are_deterministic_unique_and_zero_burn() {
    let first = generate_smt_law_cases();
    let second = generate_smt_law_cases();
    assert_eq!(first, second);
    assert_eq!(first.len(), 15);

    let mut ids = BTreeSet::new();
    for case in &first {
        assert!(ids.insert(case.id.clone()), "duplicate id {}", case.id);
        assert_eq!(case.thread_programs.len(), case.thread_count);
        assert_eq!(case.launch_offsets.len(), case.thread_count);
        assert_eq!(case.expected_retired_per_thread.len(), case.thread_count);
        for prog in &case.thread_programs {
            assert!(!prog.contains("BURN"), "burn found in {}", case.id);
            assert!(prog.contains("HALT\n"), "missing HALT in {}", case.id);
            assert!(prog.contains(".expect run THalt"), "missing run expect");
            assert!(prog.contains(".expect back TPc"), "missing back expect");
        }
    }
}

#[test]
fn smt_law_cases_cover_2_4_8_threads_retention_and_hazards() {
    let cases = generate_smt_law_cases();

    let barrel_threads: BTreeSet<usize> = cases
        .iter()
        .filter(|c| c.kind == SmtLawKind::BarrelInterleaving)
        .map(|c| c.thread_count)
        .collect();
    assert_eq!(barrel_threads, BTreeSet::from([2, 4, 8]));

    let retention: Vec<_> = cases
        .iter()
        .filter(|c| c.kind == SmtLawKind::ParkRetention)
        .collect();
    assert_eq!(retention.len(), 3);
    assert!(retention.iter().any(|c| c.idle_cycles < 20));
    assert!(retention.iter().any(|c| c.idle_cycles >= 100));
    assert!(retention.iter().all(|c| {
        c.min_peak_parked_regs > 0
            && c.thread_programs
                .iter()
                .all(|p| p.contains("PARK ") && p.contains("WAKE "))
    }));

    let hazards: Vec<_> = cases
        .iter()
        .filter(|c| c.kind == SmtLawKind::DualIssueHazard)
        .collect();
    assert_eq!(hazards.len(), 7);
    assert!(hazards.iter().all(|c| c.dual_issue));
    assert!(
        hazards
            .iter()
            .any(|c| c.hazard_expectation == HazardExpectation::MustBlock)
    );
    assert!(
        hazards
            .iter()
            .any(|c| c.hazard_expectation == HazardExpectation::Mixed)
    );
}
