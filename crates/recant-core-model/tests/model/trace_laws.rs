//! Run the generated witnesses through the real machine and pipeline.

use crate::compiled_laws::pipeline::{Pair, bundles, restarts, symmetry};
use crate::support::{core, timing};
use recant_core_model::bundle::pairs;
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::trace::{Family, TraceConfig, trace_core, verify_forward_reverse_symmetry};
use recant_core_model::uop::Stage;
use recant_emu::asm::assemble;
use recant_emu::check::check;
use recant_emu::encoding::decode;
use recant_emu::machine::{Dir, Machine, Trap};

const LIMIT: u64 = 10_000;

fn compile(source: &str, memory_words: u32) -> recant_backend::Compiled {
    let parsed = recant_syntax::parse(source).unwrap();
    let module = recant_mir::lower::lower(&parsed).unwrap();
    let checked = recant_mir::wf::check(&module).unwrap();
    recant_backend::compile_mem(&checked, memory_words).unwrap()
}

fn checked(source: &str) -> Machine {
    let program = assemble(source).unwrap();
    check(&program, LIMIT).unwrap();
    program.machine
}

#[test]
fn generated_bundles_issue_only_disjoint_pairs_in_both_directions() {
    for (class, source) in bundles() {
        let m = checked(&source);
        let pair = class == Pair::Independent;
        let (a, b) = (decode(m.prog[0]), decode(m.prog[1]));
        assert_eq!(pairs(a, b), pair);
        assert_eq!(pairs(b, a), pair);
        let pipeline = core(timing(), vec![m], true);
        let result =
            verify_forward_reverse_symmetry(pipeline, LIMIT, TraceConfig::default()).unwrap();
        for leg in [result.forward, result.reverse] {
            assert_eq!(leg.events.bundles, u64::from(pair));
            assert_eq!(leg.events.retired, 2);
            let cycles = &leg.trace.cycles;
            let first = cycles
                .iter()
                .find(|c| c.stages[1].lane_count() > 0)
                .unwrap();
            assert_eq!(first.hazard, !pair);
            let widths = cycles
                .iter()
                .flat_map(|c| &c.stages)
                .filter(|s| s.stage == Stage::Wb && s.lane_count() != 0)
                .map(|s| s.lane_count())
                .collect::<Vec<_>>();
            assert_eq!(widths, if pair { vec![2] } else { vec![1, 1] });
        }
    }
}

#[test]
fn generated_idle_contexts_retain_peak_and_restart_only_after_release() {
    for case in restarts() {
        let compiled = compile(case.parked, 0);
        let start = compiled.load(&[case.value, 0], Dir::Forward);
        let worker = checked(&case.worker);
        let mut c = core(timing(), vec![start.clone(), checked("HALT")], true);
        let config = TraceConfig::default();
        let first = trace_core(&mut c, LIMIT, config).unwrap();
        assert_eq!(first.cycles.last().unwrap().parked_peak, 1);
        let parked = c.threads[0].m.clone();
        assert_eq!(c.threads[0].stop, Some(Trap::THalt));
        assert_eq!(compiled.store(&parked), [case.value, 0]);
        assert_eq!(compiled.parks(&parked), [Some(false), Some(true)]);
        if case.release {
            assert_eq!(c.take(0).machine(), &parked);
        }
        c.load(1, worker).unwrap();
        let idle = trace_core(&mut c, LIMIT, config).unwrap();
        assert_eq!(c.threads[0].m, parked);
        let empty = c.timing.threads - 2;
        for row in &idle.cycles {
            assert_eq!(row.parked_peak, 1);
            assert_eq!(row.stopped_contexts, empty + usize::from(case.release));
        }
        assert_eq!(
            c.events.released_open[0],
            if case.release { idle.total_cycles() } else { 0 }
        );
        c.set_dir(0, Dir::Backward).unwrap();
        let wake = trace_core(&mut c, LIMIT, config).unwrap();
        assert_eq!(wake.cycles.last().unwrap().parked_peak, 0);
        assert!(wake.cycles.iter().all(|row| row.stopped_contexts == empty));
        assert_eq!(
            c.events.released_ended.contains(&idle.total_cycles()),
            case.release
        );
        assert_eq!(c.threads[0].stop, Some(Trap::TPc));
        assert_eq!(
            c.threads[0].m,
            Machine {
                dir: Dir::Backward,
                ..start
            }
        );
    }
}

#[test]
fn compiled_symmetry_matches_lockstep_and_continuous_recovery() {
    for kernel in symmetry() {
        let compiled = compile(&kernel.source, kernel.memory_words);
        let machines: Vec<_> = kernel
            .cases
            .iter()
            .map(|case| compiled.load(&case.start, Dir::Forward))
            .collect();
        for dual in [false, true] {
            let c = core(timing(), machines.clone(), dual).with_launch_offsets(&[0, 5, 0]);
            let lock = there_and_back_on(c.clone(), LIMIT).unwrap();
            let mut full = c.clone();
            let trace = trace_core(&mut full, LIMIT, TraceConfig::default()).unwrap();
            assert!(!trace.truncated);
            assert!(trace.cycles.iter().any(|row| row.parked_peak > 0));
            assert!(trace.cycles.iter().any(|row| row.stall));
            for (t, case) in full.threads.iter().zip(&kernel.cases) {
                assert_eq!(compiled.store(&t.m), *case.expected.as_ref().unwrap());
            }
            for family in Family::ALL {
                let config = TraceConfig {
                    family,
                    max_cycles: 3,
                };
                let result = verify_forward_reverse_symmetry(c.clone(), LIMIT, config).unwrap();
                assert_eq!(
                    result,
                    verify_forward_reverse_symmetry(c.clone(), LIMIT, config).unwrap()
                );
                let (f, b) = (&result.forward, &result.reverse);
                assert_eq!(f.trace.closing, b.trace.opening);
                assert_eq!([f.trace.closing, b.trace.closing], lock.tank);
                assert_eq!(f.trace.closing, trace.closing);
                assert_eq!(f.events, full.events);
                assert_eq!(f.events.bundles > 0, dual);
                assert!(f.events.mem_accesses > 0);
                assert!(f.trace.truncated && b.trace.truncated);
                assert_eq!(f.events.retired, b.events.retired);
                assert_eq!(f.ledger.datapath, b.ledger.datapath);
                assert_eq!(f.ledger.memory, b.ledger.memory);
                assert_eq!(
                    result.difference.recovered_aj,
                    lock.tank[1].recovered_aj as i128 - 2 * lock.tank[0].recovered_aj as i128
                );
                for (t, legs) in lock.legs.iter().enumerate() {
                    assert_eq!([f.threads[t], b.threads[t]], *legs);
                    assert_eq!(legs[0].retired, legs[1].retired);
                }
            }
        }
    }
}

#[test]
fn symmetry_rejects_irreversible_prefixes_limits_and_false_pairing() {
    let config = TraceConfig {
        max_cycles: 0,
        ..TraceConfig::default()
    };
    let m = assemble(".reg r1, 3\nBURN r1\nHALT").unwrap().machine;
    let err =
        verify_forward_reverse_symmetry(core(timing(), vec![m], false), LIMIT, config).unwrap_err();
    assert!(err.contains("retired 1 forward and 0 backward"), "{err}");
    let m = checked("ADDI r1, 1\nADD r2, r1\nHALT");
    let c = core(timing(), vec![m], false);
    let err = verify_forward_reverse_symmetry(c.clone(), 1, config).unwrap_err();
    assert!(err.contains("no stop"), "{err}");
    let bad = c.with_pairing(|_, _| true);
    let err = verify_forward_reverse_symmetry(bad, LIMIT, config).unwrap_err();
    assert!(err.contains("invariant 9 (Bundle)"), "{err}");
}
