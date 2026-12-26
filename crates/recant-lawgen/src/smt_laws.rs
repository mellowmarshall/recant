//! Deterministic multi-thread barrel interleaving, park-at-peak retention, and
//! dual-issue hazard law case generator (issue #2492, Part of #36, #2).
//!
//! Every generated [`SmtLawCase`] contains self-contained, zero-burn PISA-T
//! assembly programs with exact emulator expectations so both standalone
//! `recant-lawgen` checks and `recant-core-model` integration suites can
//! execute every case forward and backward across `2`, `4`, and `8` barrel
//! threads with exact lockstep parity and resonant tank energy conservation.

use super::smt_laws_hazards::dual_issue_hazard_cases;

/// Law category covered by an [`SmtLawCase`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtLawKind {
    /// Multi-thread barrel interleaving across 2, 4, or 8 threads.
    BarrelInterleaving,
    /// Park-at-peak retention (`PARK`/`WAKE` + idle interval).
    ParkRetention,
    /// Dual-issue pairing and hazard (RAW, WAR, WAW, Memory, Branch, Park-flag).
    DualIssueHazard,
}

/// Dual-issue bundling and hazard expectation for a law case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HazardExpectation {
    /// No dual-issue constraint (single-issue cases).
    SingleIssue,
    /// At least one 2-wide bundle must issue in both directions.
    MustBundle,
    /// Zero bundles may issue and at least one pair must be blocked in both directions.
    MustBlock,
    /// Both 2-wide bundles and hazard-blocked pairs must occur in both directions.
    Mixed,
}

/// One deterministic multi-thread barrel, retention, or dual-issue law case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmtLawCase {
    /// Unique deterministic case identifier.
    pub id: String,
    /// Law category.
    pub kind: SmtLawKind,
    /// Number of barrel threads in this case (`2`, `4`, or `8`).
    pub thread_count: usize,
    /// Per-thread reversible PISA-T assembly programs (`len == thread_count`).
    pub thread_programs: Vec<String>,
    /// Per-thread launch delays in clock cycles (`len == thread_count`).
    pub launch_offsets: Vec<u64>,
    /// Whether Invariant-9 2-wide dual issue is enabled.
    pub dual_issue: bool,
    /// Idle window cycles exercised by park-retention scenarios (`0` if none).
    pub idle_cycles: u64,
    /// Minimum peak simultaneous peak-parked registers (`PEAK`, excluding NullZero).
    pub min_peak_parked_regs: usize,
    /// Expected dual-issue bundling / hazard behavior.
    pub hazard_expectation: HazardExpectation,
    /// Expected retired instruction count per thread in each direction.
    pub expected_retired_per_thread: Vec<u64>,
}

fn barrel_thread_program(seed: u32, mem_init: u32, extra_rounds: usize) -> (String, u64) {
    let mem1 = mem_init ^ 0x55;
    let r1_after_addi = seed.wrapping_add(5);
    let r2_after_addi = seed.wrapping_add(10);
    let r1_end = mem_init;
    let r2_end = r2_after_addi ^ mem1;
    let r5_end = r1_after_addi;
    let r6_end = seed.wrapping_add(13) ^ r1_after_addi;
    let r7_end = (extra_rounds as u32).wrapping_mul(11);
    let r8_end = (extra_rounds as u32).wrapping_mul(13);
    let retired = 10 + 2 * extra_rounds as u64;

    let mut out = format!(
        ".mem 2\n\
         .data 0, {mem_init}, {mem1}\n\
         .reg r1, {seed}\n\
         .reg r2, {}\n\
         .reg r3, 0\n\
         .reg r4, 1\n\
         .expect run THalt {retired}\n\
         .expect back TPc {retired}\n\
         .expect reg r1 {r1_end}\n\
         .expect reg r2 {r2_end}\n\
         .expect reg r5 {r5_end}\n\
         .expect reg r6 {r6_end}\n\
         .expect reg r7 {r7_end}\n\
         .expect reg r8 {r8_end}\n\
         .expect mem 0 {r1_after_addi}\n\
         .expect mem 1 {mem1}\n\
         ADDI r1, 5\n\
         ADDI r2, 7\n\
         XOR r5, r1\n\
         ADD r6, r2\n\
         PARK r5\n\
         EXCH r1, [r3]\n\
         ADDI r6, 3\n\
         MXOR r2, [r4]\n\
         WAKE r5\n\
         XOR r6, r5\n",
        seed.wrapping_add(3)
    );
    for _ in 0..extra_rounds {
        out.push_str("ADDI r7, 11\nADDI r8, 13\n");
    }
    out.push_str("HALT\n");
    (out, retired)
}

fn barrel_interleaving_cases() -> Vec<SmtLawCase> {
    let make_barrel = |id: &str,
                       threads: usize,
                       offsets: Vec<u64>,
                       dual_issue: bool,
                       expect: HazardExpectation| {
        let mut progs = Vec::with_capacity(threads);
        let mut retired = Vec::with_capacity(threads);
        for t in 0..threads {
            let seed = 11 + (t as u32) * 7;
            let mem_init = 0x20 + (t as u32) * 13;
            let extra = t % 2;
            let (src, n) = barrel_thread_program(seed, mem_init, extra);
            progs.push(src);
            retired.push(n);
        }
        SmtLawCase {
            id: id.into(),
            kind: SmtLawKind::BarrelInterleaving,
            thread_count: threads,
            thread_programs: progs,
            launch_offsets: offsets,
            dual_issue,
            idle_cycles: 0,
            min_peak_parked_regs: 1,
            hazard_expectation: expect,
            expected_retired_per_thread: retired,
        }
    };

    vec![
        make_barrel(
            "barrel_2t_single",
            2,
            vec![0, 0],
            false,
            HazardExpectation::SingleIssue,
        ),
        make_barrel(
            "barrel_2t_dual",
            2,
            vec![0, 0],
            true,
            HazardExpectation::MustBundle,
        ),
        make_barrel(
            "barrel_4t_staggered",
            4,
            vec![0, 5, 10, 15],
            true,
            HazardExpectation::MustBundle,
        ),
        make_barrel(
            "barrel_8t_dual",
            8,
            vec![0; 8],
            true,
            HazardExpectation::MustBundle,
        ),
        make_barrel(
            "barrel_8t_staggered",
            8,
            vec![0, 8, 16, 24, 0, 8, 16, 24],
            false,
            HazardExpectation::SingleIssue,
        ),
    ]
}

fn park_retention_short_case() -> SmtLawCase {
    let mut progs = Vec::with_capacity(2);
    let mut retired = Vec::with_capacity(2);
    for t in 0..2u32 {
        let seed = 17 + 6 * t;
        let src = format!(
            ".expect run THalt 6\n\
             .expect back TPc 6\n\
             .expect reg r1 {seed}\n\
             .expect reg r2 {}\n\
             .expect reg r3 5\n\
             .expect park r1 0\n\
             ADDI r1, {seed}\n\
             PARK r1\n\
             ADDI r2, 3\n\
             ADDI r3, 5\n\
             WAKE r1\n\
             ADD r2, r1\n\
             HALT\n",
            seed + 3
        );
        progs.push(src);
        retired.push(6);
    }
    SmtLawCase {
        id: "park_retention_short_12c".into(),
        kind: SmtLawKind::ParkRetention,
        thread_count: 2,
        thread_programs: progs,
        launch_offsets: vec![0, 0],
        dual_issue: false,
        idle_cycles: 12,
        min_peak_parked_regs: 2,
        hazard_expectation: HazardExpectation::SingleIssue,
        expected_retired_per_thread: retired,
    }
}

fn park_retention_long_case() -> SmtLawCase {
    let mut t0 = String::from(
        ".expect run THalt 23\n\
         .expect back TPc 23\n\
         .expect reg r1 29\n\
         .expect reg r2 0\n\
         .expect reg r3 0\n\
         .expect reg r4 8\n\
         .expect reg r5 16\n\
         .expect park r1 0\n\
         .expect park r2 0\n\
         .expect park r3 0\n\
         ADDI r1, 29\n\
         PARK r1\n\
         PARK r2\n\
         PARKZ r3\n",
    );
    for _ in 0..8 {
        t0.push_str("ADDI r4, 1\nADDI r5, 2\n");
    }
    t0.push_str("WAKEZ r3\nWAKE r2\nWAKE r1\nHALT\n");

    let mut progs = vec![t0];
    let mut retired = vec![23];
    for t in 1..4u32 {
        let seed = 11 + 4 * t;
        let mut s = format!(
            ".expect run THalt 15\n\
             .expect back TPc 15\n\
             .expect reg r1 {seed}\n\
             .expect reg r4 18\n\
             .expect reg r5 30\n\
             .expect park r1 0\n\
             ADDI r1, {seed}\n\
             PARK r1\n"
        );
        for _ in 0..6 {
            s.push_str("ADDI r4, 3\nADDI r5, 5\n");
        }
        s.push_str("WAKE r1\nHALT\n");
        progs.push(s);
        retired.push(15);
    }

    SmtLawCase {
        id: "park_retention_long_120c".into(),
        kind: SmtLawKind::ParkRetention,
        thread_count: 4,
        thread_programs: progs,
        launch_offsets: vec![0; 4],
        dual_issue: true,
        idle_cycles: 120,
        min_peak_parked_regs: 4,
        hazard_expectation: HazardExpectation::MustBundle,
        expected_retired_per_thread: retired,
    }
}

fn park_retention_8t_case() -> SmtLawCase {
    let mut progs = Vec::with_capacity(8);
    let mut retired = Vec::with_capacity(8);
    for t in 0..8u32 {
        if t % 2 == 0 {
            let src = String::from(
                ".expect run THalt 8\n\
                 .expect back TPc 8\n\
                 .expect reg r1 0\n\
                 .expect reg r2 0\n\
                 .expect reg r3 7\n\
                 .expect reg r4 9\n\
                 .expect reg r5 7\n\
                 .expect reg r6 9\n\
                 .expect park r1 0\n\
                 .expect park r2 0\n\
                 PARK r1\n\
                 PARKZ r2\n\
                 ADDI r3, 7\n\
                 ADDI r4, 9\n\
                 XOR r5, r3\n\
                 ADD r6, r4\n\
                 WAKEZ r2\n\
                 WAKE r1\n\
                 HALT\n",
            );
            progs.push(src);
            retired.push(8);
        } else {
            let seed = 19 + 2 * t;
            let src = format!(
                ".expect run THalt 7\n\
                 .expect back TPc 7\n\
                 .expect reg r1 {seed}\n\
                 .expect reg r3 7\n\
                 .expect reg r4 9\n\
                 .expect reg r5 7\n\
                 .expect reg r6 9\n\
                 .expect park r1 0\n\
                 ADDI r1, {seed}\n\
                 PARK r1\n\
                 ADDI r3, 7\n\
                 ADDI r4, 9\n\
                 XOR r5, r3\n\
                 ADD r6, r4\n\
                 WAKE r1\n\
                 HALT\n"
            );
            progs.push(src);
            retired.push(7);
        }
    }
    SmtLawCase {
        id: "park_retention_8t_peak_zero".into(),
        kind: SmtLawKind::ParkRetention,
        thread_count: 8,
        thread_programs: progs,
        launch_offsets: vec![0; 8],
        dual_issue: false,
        idle_cycles: 160,
        min_peak_parked_regs: 8,
        hazard_expectation: HazardExpectation::SingleIssue,
        expected_retired_per_thread: retired,
    }
}

/// Generate the full deterministic suite of multi-thread barrel interleaving
/// (`2`, `4`, `8` threads), park-at-peak retention (`PARK`/`WAKE` + idle
/// intervals), and dual-issue hazard law cases.
pub fn generate_smt_law_cases() -> Vec<SmtLawCase> {
    let mut cases = Vec::new();
    cases.extend(barrel_interleaving_cases());
    cases.push(park_retention_short_case());
    cases.push(park_retention_long_case());
    cases.push(park_retention_8t_case());
    cases.extend(dual_issue_hazard_cases());
    cases
}
