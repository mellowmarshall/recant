//! Integration tests for `recant_emu::checkpoint`: periodic immutable
//! checkpointing, bidirectional reversible seek (`ExactHit` / `Fwd` / `Bwd`),
//! fail-closed validation, DoS caps, horizon safety, and trapped end states.

use recant_emu::asm::assemble;
use recant_emu::checkpoint::{
    CheckpointConfig, CheckpointError, CheckpointIndex, HARD_MAX_CHECKPOINTS, SeekDirection,
};
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::step;

const LOOP_CALL_MEM_SRC: &str = "\
.mem 16
.data 1, 0x11112222, 0x33334444
.reg r1, 5
.reg r2, 7
.reg r3, 0
.reg r4, 6
.reg r5, 0
.reg r6, 1
.reg r7, 2
        ADDI   r30, 8
loop_c: CBNZ   r5, loop_b
        ADDI   r31, sub_entry - main_c0
main_c0: SWAPBR r31
        ADDI   r31, sub_exit - main_c0
        ADDI   r4, -1
        ADDI   r5, 1
loop_b: BNZ    r4, loop_c
        ADDI   r30, -8
        HALT
sub_entry: SWAPBR r31
        ADDI   r30, 1
        EXCH   r31, [r30]
        ADD    r1, r2
        XOR    r3, r1
        ROTL   r3, 5
        SWAP   r1, r2
        EXCH   r1, [r6]
        MXOR   r3, [r7]
        PARK   r7
        SUB    r2, r1
        WAKE   r7
        EXCH   r31, [r30]
        ADDI   r30, -1
        ADDI   r31, sub_exit - sub_entry
        NEG    r31
sub_exit: SWAPBR r31
";

fn linear_states(initial: &Machine, max_steps: u64) -> (Vec<Machine>, Option<Trap>) {
    let mut m = initial.clone();
    let mut states = vec![m.clone()];
    for _ in 0..max_steps {
        match step(&mut m) {
            Ok(()) => states.push(m.clone()),
            Err(t) => return (states, Some(t)),
        }
    }
    (states, None)
}

#[test]
fn checkpoint_bidirectional_seek_matches_linear_execution_bit_for_bit() {
    let prog = assemble(LOOP_CALL_MEM_SRC).expect("assembles");
    let (states, ref_trap) = linear_states(&prog.machine, 5_000);
    assert_eq!(ref_trap, Some(Trap::THalt));
    let total = (states.len() - 1) as u64;
    assert!(total > 100);

    for stride in [10u64, 17u64] {
        let index = CheckpointIndex::from_program(&prog, CheckpointConfig::new(stride, 5_000))
            .expect("index builds");
        assert_eq!(index.stride(), stride);
        assert_eq!(index.total_cycles(), total);
        assert_eq!(index.stop_trap(), Some(Trap::THalt));
        assert_eq!(index.checkpoint_count(), index.checkpoints().len());

        let mut exact_hits = 0usize;
        let mut fwd_seeks = 0usize;
        let mut bwd_seeks = 0usize;

        for (t_usize, expected) in states.iter().enumerate() {
            let t = t_usize as u64;
            let got = index.seek(t).expect("seek succeeds");
            assert_eq!(got.cycle, t);
            assert_eq!(got.machine, *expected, "stride={stride}, cycle={t}");
            assert_eq!(got.machine.dir, Dir::Forward);
            let want_trap = (t == total).then_some(Trap::THalt);
            assert_eq!(got.stop_trap, want_trap);

            match got.direction_used {
                SeekDirection::ExactHit => {
                    assert_eq!(got.steps_executed, 0);
                    assert_eq!(got.checkpoint_cycle, t);
                    exact_hits += 1;
                }
                SeekDirection::Fwd => {
                    assert_eq!(got.checkpoint_cycle + got.steps_executed, t);
                    fwd_seeks += 1;
                }
                SeekDirection::Bwd => {
                    assert_eq!(got.checkpoint_cycle - got.steps_executed, t);
                    assert!(got.steps_executed <= stride / 2);
                    bwd_seeks += 1;
                }
            }
        }
        assert!(exact_hits >= 4);
        assert!(fwd_seeks >= 10);
        assert!(bwd_seeks >= 10);
    }

    let capped_limit = 55u64;
    let capped_idx = CheckpointIndex::from_program(&prog, CheckpointConfig::new(10, capped_limit))
        .expect("capped index");
    assert_eq!(capped_idx.total_cycles(), capped_limit);
    assert_eq!(capped_idx.stop_trap(), None);
    let bwd_near_end = capped_idx.seek(54).expect("seek 54");
    assert_eq!(bwd_near_end.direction_used, SeekDirection::Bwd);
    assert_eq!(bwd_near_end.steps_executed, 1);
    assert_eq!(bwd_near_end.checkpoint_cycle, 55);
    assert_eq!(bwd_near_end.machine, states[54]);
}

#[test]
fn checkpoint_fail_closed_validation_horizons_and_traps() {
    let prog = assemble(LOOP_CALL_MEM_SRC).expect("assembles");

    assert_eq!(
        CheckpointIndex::from_program(&prog, CheckpointConfig::new(0, 100)).unwrap_err(),
        CheckpointError::InvalidStride
    );
    assert_eq!(
        CheckpointIndex::from_program(
            &prog,
            CheckpointConfig::new(10, 100).with_max_checkpoints(0)
        )
        .unwrap_err(),
        CheckpointError::InvalidMaxCheckpoints {
            requested: 0,
            limit: HARD_MAX_CHECKPOINTS
        }
    );
    assert_eq!(
        CheckpointIndex::from_program(
            &prog,
            CheckpointConfig::new(10, 100).with_max_checkpoints(HARD_MAX_CHECKPOINTS + 1)
        )
        .unwrap_err(),
        CheckpointError::InvalidMaxCheckpoints {
            requested: HARD_MAX_CHECKPOINTS + 1,
            limit: HARD_MAX_CHECKPOINTS
        }
    );
    assert!(matches!(
        CheckpointIndex::from_program(&prog, CheckpointConfig::new(5, 500).with_max_checkpoints(3)),
        Err(CheckpointError::CheckpointLimitExceeded { limit: 3, .. })
    ));

    let bwd_m = prog.machine.with_dir(Dir::Backward);
    assert_eq!(
        CheckpointIndex::from_machine(bwd_m, Some(prog.code()), CheckpointConfig::new(5, 50))
            .unwrap_err(),
        CheckpointError::UnsupportedDirection(Dir::Backward)
    );

    let idx = CheckpointIndex::from_program(&prog, CheckpointConfig::new(10, 500)).expect("ok");
    assert_eq!(
        idx.seek(idx.total_cycles() + 1).unwrap_err(),
        CheckpointError::OutOfRange {
            target: idx.total_cycles() + 1,
            max_cycle: idx.total_cycles()
        }
    );

    let horizon_src = "\
.input 42, 99
.reg r2, 11
.reg r3, 7
        ADD r2, r3
        XOR r3, r2
        IN_EXCH r1
        ADD r1, r2
        OUT_COMMIT r1
        BURN r2
        ADD r1, r3
        XOR r3, r1
        ADD r1, r3
        HALT
";
    let h_prog = assemble(horizon_src).expect("horizon assembles");
    let (h_states, h_trap) = linear_states(&h_prog.machine, 100);
    assert_eq!(h_trap, Some(Trap::THalt));
    let h_idx = CheckpointIndex::from_program(&h_prog, CheckpointConfig::new(4, 100))
        .expect("horizon index");
    for (t, want) in h_states.iter().enumerate() {
        let got = h_idx.seek(t as u64).expect("seek horizon");
        assert_eq!(got.machine, *want, "horizon cycle {t}");
    }

    let trap_src = "\
.mem 4
.reg r1, 10
.reg r2, 99
        ADDI r1, 1
        ADDI r1, 1
        EXCH r1, [r2]
        HALT
";
    let t_prog = assemble(trap_src).expect("trap assembles");
    let (t_states, t_trap) = linear_states(&t_prog.machine, 100);
    assert_eq!(t_trap, Some(Trap::TMem));
    let t_idx =
        CheckpointIndex::from_program(&t_prog, CheckpointConfig::new(2, 100)).expect("trap index");
    assert_eq!(t_idx.stop_trap(), Some(Trap::TMem));
    assert!(t_idx.checkpoints().last().expect("last").is_trapped);
    for (t, want) in t_states.iter().enumerate() {
        let got = t_idx.seek(t as u64).expect("seek trapped");
        assert_eq!(got.machine, *want);
        assert_eq!(
            got.stop_trap,
            (t + 1 == t_states.len()).then_some(Trap::TMem)
        );
    }

    let nested_src = "\
.mem 8
.data 0, 10, 20, 30, 40
.reg r1, 4
.reg r2, 0
.reg r3, 0
.reg r4, 1
outer_c: CBNZ r2, outer_b
        EXCH r3, [r2]
        ADD  r3, r4
        EXCH r3, [r2]
        ADDI r1, -1
        ADDI r2, 1
outer_b: BNZ r1, outer_c
        HALT
";
    let n_prog = assemble(nested_src).expect("nested");
    let (n_states, _) = linear_states(&n_prog.machine, 1_000);
    let n_idx = CheckpointIndex::from_program(&n_prog, CheckpointConfig::new(6, 1_000))
        .expect("nested idx");
    for (t, want) in n_states.iter().enumerate() {
        let got = n_idx.seek(t as u64).expect("seek nested");
        assert_eq!(got.machine, *want, "nested cycle {t}");
    }
}

#[test]
fn checkpoint_stepwise_charges_emu_meter_on_limit_exceeded() {
    let horizon_src = "\
.input 42
.reg r2, 11
.reg r3, 7
        ADD r2, r3
        XOR r3, r2
        IN_EXCH r1
        ADD r1, r2
        BURN r2
        ADD r1, r3
        XOR r3, r1
        HALT
";
    let h_prog = assemble(horizon_src).expect("horizon assembles");
    let (res, work) = recant_meter::measure(|| {
        CheckpointIndex::from_program(
            &h_prog,
            CheckpointConfig::new(2, 100).with_max_checkpoints(2),
        )
    });
    assert_eq!(
        res.unwrap_err(),
        CheckpointError::CheckpointLimitExceeded { limit: 2, cycle: 4 }
    );
    assert_eq!(work.get(recant_meter::Unit::Emu), 4);
}
