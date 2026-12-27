mod analysis;
mod bridges;

use recant_core_model::spatial_cluster::*;
use recant_emu::encoding::encode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Trap};
use recant_emu::step::{bstep, fstep};
use std::collections::{BTreeMap, VecDeque};

fn initial(i: &CoreIslandSpec) -> Machine {
    let mut program = Vec::new();
    for op in &i.program {
        if let IslandOp::RunPipeline { instructions } = op {
            program.extend(instructions.iter().copied().map(encode));
            if instructions.last() != Some(&Instr::Halt) {
                program.push(encode(Instr::Halt));
            }
        }
    }
    let mut m = Machine::new(program, 32, 0);
    m.mem.clone_from(&i.initial_mem);
    m.regs.copy_from_slice(&i.initial_regs);
    m
}

/// Replay the trace solely with the scalar emulator and distinct queues.
/// Compare every complete machine and the separately counted step totals.
fn scalar(t: &SpatialCoreTopology, run: &Execution<'_>, machines: &mut [Machine], back: bool) {
    use IslandOp::*;
    let mut queues = BTreeMap::<u32, VecDeque<u32>>::new();
    let mut retired = vec![0; machines.len()];
    for &(id, index) in run.order() {
        let i = t.islands.iter().position(|x| x.id == id).unwrap();
        let m = &mut machines[i];
        m.dir = if back { Dir::Backward } else { Dir::Forward };
        let op = &t.islands[i].program[index];
        match *op {
            RunPipeline { .. } => {
                if back {
                    m.pc -= 1;
                }
                loop {
                    match if back { bstep(m) } else { fstep(m) } {
                        Ok(()) => retired[i] += 1,
                        Err(Trap::THalt) => break,
                        Err(Trap::TPc) if back && m.pc == 0 => break,
                        e => panic!("scalar stop {e:?}"),
                    }
                }
                if !back {
                    m.pc += 1;
                }
            }
            Send { channel, reg } | Recv { channel, reg } => {
                let q = queues.entry(channel).or_default();
                if matches!(op, Send { .. }) != back {
                    q.push_back(std::mem::take(&mut m.regs[reg]));
                } else {
                    assert_eq!(m.regs[reg], 0);
                    m.regs[reg] = q.pop_front().unwrap();
                }
            }
            Commit { .. } => panic!(),
        }
    }
    assert!(queues.values().all(VecDeque::is_empty));
    for ((m, island), count) in machines.iter_mut().zip(run.islands()).zip(retired) {
        m.dir = Dir::Forward;
        assert_eq!(island.machine(), m);
        assert_eq!(island.events().retired, count);
        assert_eq!(island.events().unfetch_carried, count);
    }
}

#[test]
fn every_schedule_pair_restores_full_machine_and_drains_both_lanes() {
    for dual in [false, true] {
        for t in canonical_clusters(dual) {
            let checked = verify_schedule_invariance(&t, 100).unwrap();
            assert_eq!(checked.pairs, 16);
            let start: Vec<_> = t.islands.iter().map(initial).collect();
            let mut machines = start.clone();
            scalar(&t, &checked.forward, &mut machines, false);
            assert_eq!(machines[0].mem, [17]);
            assert_eq!(machines[0].regs[1], 0);
            assert_eq!(checked.forward.bridges()[&10].launches, [7]);
            scalar(&t, &checked.backward, &mut machines, true);
            assert_eq!(machines, start);
            let n = t.islands.len() - 2;
            let (forward, backward) = if dual {
                ([50, 65, 70], [45, 60, 65])
            } else {
                ([70, 90, 100], [65, 85, 95])
            };
            assert_eq!(checked.forward.cycles(), forward[n]);
            assert_eq!(checked.backward.cycles(), backward[n]);
            for run in [&checked.forward, &checked.backward] {
                assert!(run.bridges().values().all(|ch| ch.remaining() == 0));
                for (x, spec) in run.islands().iter().zip(&t.islands) {
                    assert!(x.is_drained());
                    let e = x.events();
                    assert_eq!(e.cycles, run.cycles());
                    assert_eq!(x.samples().len() as u64, e.cycles);
                    assert_eq!(e.resolves, 2);
                    assert!(e.mem_accesses >= 1);
                    assert_eq!(e.mem_ticks, 5 * e.mem_accesses);
                    assert_eq!(e.bundles != 0, dual);
                    assert_eq!(
                        e.retired,
                        x.samples().iter().map(|s| u64::from(s.wb_ops)).sum()
                    );
                    assert_eq!(e.ex_subcycles.iter().sum::<u64>(), e.retired * 2);
                    assert_eq!(
                        e.traps,
                        spec.program
                            .iter()
                            .filter(|op| matches!(op, IslandOp::RunPipeline { .. }))
                            .count() as u64
                    );
                }
            }
        }
    }
}

#[test]
fn mixed_issue_preserves_park_state_across_explicit_fences() {
    let [mut t, ..] = canonical_clusters(true);
    t.islands[1].dual_issue = false;
    let d = recant_emu::isa::Reg::new(6).unwrap();
    t.islands[0].program.insert(
        1,
        IslandOp::RunPipeline {
            instructions: vec![Instr::Park { d }, Instr::Halt],
        },
    );
    let result = verify_schedule_invariance(&t, 100).unwrap();
    assert_eq!(
        result.forward.islands()[0].machine().park[6],
        recant_emu::machine::PEAK
    );
    assert_eq!(
        result.backward.islands()[0].machine(),
        &initial(&t.islands[0])
    );
    assert!(result.forward.islands()[0].events().bundles > 0);
    assert_eq!(result.forward.islands()[1].events().bundles, 0);
    assert!(exec_forward(&t, SchedulePolicy::RoundRobin, 1).is_err());
}
