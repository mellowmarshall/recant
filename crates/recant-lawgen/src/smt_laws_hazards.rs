//! Dual-issue hazard law case generators for [`super::smt_laws::generate_smt_law_cases`].

use std::fmt::Write;

use super::smt_laws::{HazardExpectation, SmtLawCase, SmtLawKind};

fn raw_war_waw_cases() -> Vec<SmtLawCase> {
    let raw = {
        let mut progs = Vec::new();
        for t in 0..2u32 {
            let v = 3 + t;
            progs.push(format!(
                ".expect run THalt 4\n\
                 .expect back TPc 4\n\
                 .expect reg r1 {v}\n\
                 .expect reg r2 {v}\n\
                 .expect reg r3 {v}\n\
                 .expect reg r4 {v}\n\
                 ADDI r1, {v}\n\
                 ADD r2, r1\n\
                 ADD r3, r2\n\
                 ADD r4, r3\n\
                 HALT\n"
            ));
        }
        SmtLawCase {
            id: "dual_hazard_raw_2t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 2,
            thread_programs: progs,
            launch_offsets: vec![0, 0],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 0,
            hazard_expectation: HazardExpectation::MustBlock,
            expected_retired_per_thread: vec![4, 4],
        }
    };

    let war = {
        let mut progs = Vec::new();
        for t in 0..2u32 {
            let r1_init = 2 + t;
            progs.push(format!(
                ".reg r1, {r1_init}\n\
                 .reg r2, 5\n\
                 .reg r3, 7\n\
                 .expect run THalt 4\n\
                 .expect back TPc 4\n\
                 .expect reg r1 {}\n\
                 .expect reg r2 {}\n\
                 .expect reg r3 12\n\
                 .expect reg r4 7\n\
                 ADD r4, r3\n\
                 ADD r3, r2\n\
                 ADD r2, r1\n\
                 ADDI r1, 5\n\
                 HALT\n",
                r1_init + 5,
                5 + r1_init
            ));
        }
        SmtLawCase {
            id: "dual_hazard_war_2t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 2,
            thread_programs: progs,
            launch_offsets: vec![0, 0],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 0,
            hazard_expectation: HazardExpectation::MustBlock,
            expected_retired_per_thread: vec![4, 4],
        }
    };

    let waw = {
        let mut progs = Vec::new();
        for t in 0..2u32 {
            let a = 2 + t;
            let end = ((a + 4) ^ 3) + 7;
            progs.push(format!(
                ".expect run THalt 4\n\
                 .expect back TPc 4\n\
                 .expect reg r1 {end}\n\
                 ADDI r1, {a}\n\
                 ADDI r1, 4\n\
                 XORI r1, 3\n\
                 ADDI r1, 7\n\
                 HALT\n"
            ));
        }
        SmtLawCase {
            id: "dual_hazard_waw_2t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 2,
            thread_programs: progs,
            launch_offsets: vec![0, 0],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 0,
            hazard_expectation: HazardExpectation::MustBlock,
            expected_retired_per_thread: vec![4, 4],
        }
    };

    vec![raw, war, waw]
}

fn mem_branch_cases() -> Vec<SmtLawCase> {
    let mem = {
        let mut progs = Vec::new();
        for t in 0..4u32 {
            let m0 = 7 + t;
            let m1 = 11 + t;
            progs.push(format!(
                ".mem 2\n\
                 .data 0, {m0}, {m1}\n\
                 .reg r1, 3\n\
                 .reg r2, 5\n\
                 .reg r3, 1\n\
                 .reg r4, 0\n\
                 .expect run THalt 3\n\
                 .expect back TPc 3\n\
                 .expect reg r1 {m0}\n\
                 .expect reg r2 {}\n\
                 .expect reg r5 3\n\
                 .expect mem 0 0\n\
                 EXCH r1, [r4]\n\
                 MXOR r2, [r3]\n\
                 EXCH r5, [r4]\n\
                 HALT\n",
                5 ^ m1
            ));
        }
        SmtLawCase {
            id: "dual_hazard_mem_4t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 4,
            thread_programs: progs,
            launch_offsets: vec![0; 4],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 0,
            hazard_expectation: HazardExpectation::MustBlock,
            expected_retired_per_thread: vec![3; 4],
        }
    };

    let branch = {
        let mut progs = Vec::new();
        let mut retired = Vec::new();
        for t in 0..4u32 {
            let taken = t % 2 == 1;
            let r1 = u32::from(taken);
            let r2 = if taken { 0 } else { 9 };
            let steps = if taken { 2 } else { 3 };
            progs.push(format!(
                ".reg r1, {r1}\n\
                 .expect run THalt {steps}\n\
                 .expect back TPc {steps}\n\
                 .expect reg r2 {r2}\n\
                 .expect br 0\n\
                 from1: BNZ r1, to1\n\
                 ADDI r2, 9\n\
                 to1: CBNZ r1, from1\n\
                 HALT\n"
            ));
            retired.push(steps);
        }
        SmtLawCase {
            id: "dual_hazard_branch_4t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 4,
            thread_programs: progs,
            launch_offsets: vec![0; 4],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 0,
            hazard_expectation: HazardExpectation::MustBlock,
            expected_retired_per_thread: retired,
        }
    };

    vec![mem, branch]
}

fn park_and_mixed_cases() -> Vec<SmtLawCase> {
    let park_flag = {
        let mut progs = Vec::new();
        for t in 0..4u32 {
            let r1 = 9 + t;
            progs.push(format!(
                ".expect run THalt 8\n\
                 .expect back TPc 8\n\
                 .expect reg r1 {r1}\n\
                 .expect reg r2 5\n\
                 .expect reg r3 7\n\
                 .expect reg r4 5\n\
                 .expect park r1 0\n\
                 .expect park r3 0\n\
                 ADDI r1, {r1}\n\
                 ADDI r2, 5\n\
                 PARK r1\n\
                 ADD r4, r2\n\
                 ADDI r3, 7\n\
                 PARK r3\n\
                 WAKE r3\n\
                 WAKE r1\n\
                 HALT\n"
            ));
        }
        SmtLawCase {
            id: "dual_hazard_park_flag_4t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 4,
            thread_programs: progs,
            launch_offsets: vec![0; 4],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 4,
            hazard_expectation: HazardExpectation::Mixed,
            expected_retired_per_thread: vec![8; 4],
        }
    };

    let mixed_8t = {
        let mut progs = Vec::new();
        for t in 0..8u32 {
            let m0 = 13 + t;
            let m1 = 19 + t;
            let v1 = 3 + t;
            let mut s = String::new();
            let _ = write!(
                s,
                ".mem 2\n\
                 .data 0, {m0}, {m1}\n\
                 .reg r4, 0\n\
                 .reg r6, 1\n\
                 .expect run THalt 7\n\
                 .expect back TPc 7\n\
                 .expect reg r1 {v1}\n\
                 .expect reg r2 5\n\
                 .expect reg r3 {m0}\n\
                 .expect reg r5 {m1}\n\
                 .expect reg r7 11\n\
                 .expect reg r8 17\n\
                 .expect mem 0 {v1}\n\
                 ADDI r1, {v1}\n\
                 ADDI r2, 5\n\
                 ADD r3, r1\n\
                 EXCH r3, [r4]\n\
                 MXOR r5, [r6]\n\
                 ADDI r7, 11\n\
                 ADDI r8, 17\n\
                 HALT\n"
            );
            progs.push(s);
        }
        SmtLawCase {
            id: "dual_hazard_mixed_8t".into(),
            kind: SmtLawKind::DualIssueHazard,
            thread_count: 8,
            thread_programs: progs,
            launch_offsets: vec![0; 8],
            dual_issue: true,
            idle_cycles: 0,
            min_peak_parked_regs: 0,
            hazard_expectation: HazardExpectation::Mixed,
            expected_retired_per_thread: vec![7; 8],
        }
    };

    vec![park_flag, mixed_8t]
}

/// Generate the 7 dual-issue hazard law cases across 2, 4, and 8 barrel threads.
pub(super) fn dual_issue_hazard_cases() -> Vec<SmtLawCase> {
    let mut out = raw_war_waw_cases();
    out.extend(mem_branch_cases());
    out.extend(park_and_mixed_cases());
    out
}
