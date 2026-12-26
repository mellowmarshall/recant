//! Integration tests executing every case produced by
//! `recant_lawgen::smt_laws::generate_smt_law_cases` directly on
//! `recant_core_model::Core` forward and backward with lockstep parity,
//! zero unpriced burns, and exact attojoule tank conservation.

use crate::compiled_laws::smt_laws::{HazardExpectation, SmtLawKind, generate_smt_law_cases};
use crate::support::timing;
use recant_core_model::energy::Gating;
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::smt_sweep::{
    RetentionConfig, RetentionPolicy, SmtSweepConfig, analyze_retention_policies,
    run_smt_sweep_with,
};
use recant_core_model::trace::{TraceConfig, verify_forward_reverse_symmetry};
use recant_emu::asm::assemble;
use recant_emu::check::check;
use recant_emu::machine::Machine;

const LIMIT: u64 = 10_000;

fn checked_machine(source: &str) -> Machine {
    let program = assemble(source).expect("assemble generated SMT law");
    check(&program, LIMIT).expect("emulator expectation check");
    program.machine
}

#[test]
fn every_generated_smt_law_case_runs_forward_and_backward_with_lockstep_and_conservation() {
    let cases = generate_smt_law_cases();
    assert!(!cases.is_empty());

    let base_timing = timing();
    for case in cases {
        let machines: Vec<Machine> = case
            .thread_programs
            .iter()
            .map(|src| checked_machine(src))
            .collect();
        assert_eq!(machines.len(), case.thread_count, "{}", case.id);

        let mut t = base_timing;
        t.threads = base_timing.min_threads().max(case.thread_count);
        let mut core = Core::new(t, UnFetch::Carried, machines.clone())
            .with_launch_offsets(&case.launch_offsets);
        if case.dual_issue {
            core = core.with_dual_issue();
        }

        let lock = there_and_back_on(core.clone(), LIMIT)
            .unwrap_or_else(|e| panic!("{}: lockstep failed: {e}", case.id));
        assert_eq!(lock.tank[0].burns, 0, "{}: forward burn", case.id);
        assert_eq!(lock.tank[1].burns, 0, "{}: reverse burn", case.id);
        assert_eq!(
            lock.tank[1].dissipated_aj, lock.tank[1].zero_burn_aj,
            "{}: heat diverged from zero-burn trace",
            case.id
        );

        let sym = verify_forward_reverse_symmetry(core, LIMIT, TraceConfig::default())
            .unwrap_or_else(|e| panic!("{}: symmetry failed: {e}", case.id));
        assert_eq!(sym.forward.trace.closing, sym.reverse.trace.opening);
        assert_eq!(
            [sym.forward.trace.closing, sym.reverse.trace.closing],
            lock.tank
        );

        for (idx, &want_retired) in case.expected_retired_per_thread.iter().enumerate() {
            assert_eq!(
                sym.forward.threads[idx].retired, want_retired,
                "{}: thread {idx} forward retired",
                case.id
            );
            assert_eq!(
                sym.reverse.threads[idx].retired, want_retired,
                "{}: thread {idx} reverse retired",
                case.id
            );
            assert_eq!(lock.legs[idx][0].retired, want_retired);
            assert_eq!(lock.legs[idx][1].retired, want_retired);
        }

        let open = sym.forward.trace.opening;
        let close = sym.reverse.trace.closing;
        let inp = i128::try_from(close.input_aj - open.input_aj).unwrap();
        let rec = i128::try_from(close.recovered_aj - open.recovered_aj).unwrap();
        let dis = i128::try_from(close.dissipated_aj - open.dissipated_aj).unwrap();
        let stored = i128::from(close.stored_aj) - i128::from(open.stored_aj);
        assert_eq!(inp, rec + dis + stored, "{}: tank conservation", case.id);

        let peak_parked = sym
            .forward
            .trace
            .cycles
            .iter()
            .chain(&sym.reverse.trace.cycles)
            .map(|c| c.parked_peak)
            .max()
            .unwrap_or(0);
        assert!(
            peak_parked >= case.min_peak_parked_regs,
            "{}: peak_parked={peak_parked} < min {}",
            case.id,
            case.min_peak_parked_regs
        );

        let fwd_blocked = sym.forward.trace.cycles.iter().filter(|c| c.hazard).count();
        let rev_blocked = sym.reverse.trace.cycles.iter().filter(|c| c.hazard).count();
        match case.hazard_expectation {
            HazardExpectation::SingleIssue => {
                assert_eq!(sym.forward.events.bundles, 0, "{}", case.id);
                assert_eq!(sym.reverse.events.bundles, 0, "{}", case.id);
                assert_eq!(fwd_blocked, 0, "{}", case.id);
                assert_eq!(rev_blocked, 0, "{}", case.id);
            }
            HazardExpectation::MustBundle => {
                assert!(sym.forward.events.bundles > 0, "{}", case.id);
                assert!(sym.reverse.events.bundles > 0, "{}", case.id);
            }
            HazardExpectation::MustBlock => {
                assert_eq!(sym.forward.events.bundles, 0, "{}", case.id);
                assert_eq!(sym.reverse.events.bundles, 0, "{}", case.id);
                assert!(fwd_blocked > 0, "{}", case.id);
                assert!(rev_blocked > 0, "{}", case.id);
            }
            HazardExpectation::Mixed => {
                assert!(sym.forward.events.bundles > 0, "{}", case.id);
                assert!(sym.reverse.events.bundles > 0, "{}", case.id);
                assert!(fwd_blocked > 0, "{}", case.id);
                assert!(rev_blocked > 0, "{}", case.id);
            }
        }

        if case.kind == SmtLawKind::BarrelInterleaving {
            let sweep_cfg = SmtSweepConfig {
                thread_counts: vec![case.thread_count],
                dual_issue: case.dual_issue,
                limit_per_thread: LIMIT,
                ..SmtSweepConfig::default()
            };
            let rep = run_smt_sweep_with(&sweep_cfg, &case.id, |_| Ok(machines.clone()))
                .unwrap_or_else(|e| panic!("{}: sweep failed: {e}", case.id));
            assert_eq!(rep.points.len(), 1);
            assert!(rep.points[0].conservation_ok);
            assert!(rep.points[0].symmetry_ok);
            assert!(rep.points[0].peak_parked_regs >= case.min_peak_parked_regs);
        }

        if case.kind == SmtLawKind::ParkRetention {
            assert!(case.idle_cycles > 0, "{}", case.id);
            let ret_cfg = RetentionConfig {
                idle_windows: vec![case.idle_cycles],
                gatings: vec![Gating::Ideal, Gating::Clocked],
            };
            let ret = analyze_retention_policies(&ret_cfg)
                .unwrap_or_else(|e| panic!("{}: retention failed: {e}", case.id));
            assert!(ret.crossover_verified);
            for row in &ret.rows {
                let want = if (case.idle_cycles as f64) < ret.breakeven_cycles {
                    RetentionPolicy::Held
                } else {
                    RetentionPolicy::Stopped
                };
                assert_eq!(row.winner, want, "{}", case.id);
            }
        }
    }
}
