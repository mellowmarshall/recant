#![doc = "Live Recant-Core tank charges, schedule equivalence and phase search."]

#[path = "spatial_cluster_energy/scorecards.rs"]
mod scorecards;

use SchedulePolicy::*;
use recant_core_model::energy::{Prices, Tables};
use recant_core_model::front::READ_SE;
use recant_core_model::front_measured::FrontPrices;
use recant_core_model::spatial_cluster::{
    CoreIslandSpec, Execution, IslandOp, SchedulePolicy, SpatialCoreTopology, SpatialError,
    exec_backward, exec_forward, verify_schedule_invariance,
};
use recant_core_model::spatial_cluster_energy::*;
use recant_core_model::tank::class_profile;
use recant_emu::encoding::encode;
use recant_emu::isa::Instr;
use recant_emu::machine::Machine;

fn initial(spec: &CoreIslandSpec) -> Machine {
    let mut image = Vec::new();
    for op in &spec.program {
        if let IslandOp::RunPipeline { instructions } = op {
            image.extend(instructions.iter().copied().map(encode));
            if instructions.last() != Some(&Instr::Halt) {
                image.push(encode(Instr::Halt));
            }
        }
    }
    let mut m = Machine::new(image, 32, 0);
    m.regs.copy_from_slice(&spec.initial_regs);
    m.mem.clone_from(&spec.initial_mem);
    m
}

fn check_states(t: &SpatialCoreTopology, run: &Execution<'_>, score: &LegScore, count: usize) {
    let mut shifted = t.clone();
    for (i, &offset) in shifted.islands.iter_mut().zip(&score.optimized.offsets) {
        i.phase_offset_ticks = (offset * (8 / count)) as u8;
    }
    let f = exec_forward(&shifted, ReverseRoundRobin, 100).unwrap();
    check_lockstep(run, &f).unwrap();
    assert_eq!(run.bridges(), f.bridges());
    for (a, b) in run.islands().iter().zip(f.islands()) {
        assert_eq!(a.machine(), b.machine());
        assert_eq!(a.samples(), b.samples());
        assert!(a.is_drained() && b.is_drained());
    }
    if score.leg == "committed forward" {
        assert_eq!(f.bridges()[&12].committed, [11]);
        assert_eq!(
            exec_backward(&f, ConsumerFirst).unwrap_err(),
            SpatialError::IrreversibleCommit(12)
        );
        return;
    }
    let back = exec_backward(&f, ConsumerFirst).unwrap();
    let reference = exec_backward(run, RoundRobin).unwrap();
    check_lockstep(&reference, &back).unwrap();
    for (island, spec) in back.islands().iter().zip(&t.islands) {
        assert_eq!(island.machine(), &initial(spec));
        assert!(island.is_drained());
    }
    for (id, link) in f.bridges() {
        assert_eq!(link.remaining(), 0);
        assert_eq!(back.bridges()[id].remaining(), 0);
        assert!(
            back.bridges()[id]
                .received
                .iter()
                .eq(link.launches.iter().rev())
        );
    }
}

#[test]
fn both_families_preserve_outputs_and_restore_exactly_up_to_commit() {
    for (name, mut t) in canonical_cases() {
        for island in &mut t.islands {
            island.phase_offset_ticks = 0;
        }
        for count in [4, 8] {
            let comparison = Comparison::run(name, &t, count, 100).unwrap();
            let legs = comparison.legs();
            let mut reversible = t.clone();
            if name == "commit-horizon" {
                reversible.islands[1].program.pop();
                reversible.islands[2].program.pop();
                assert_eq!(legs.len(), 3);
                assert_eq!(legs[2].bridge_aj - legs[0].bridge_aj, 10_000_000);
            } else {
                assert_eq!(legs.len(), 2);
            }
            assert_eq!(legs[0].retired, legs[1].retired);
            for leg in legs {
                let topology = if leg.leg == "committed forward" {
                    &t
                } else {
                    &reversible
                };
                let f = exec_forward(topology, RoundRobin, 100).unwrap();
                check_states(topology, &f, leg, count);
                let run = if leg.leg.ends_with("backward") {
                    exec_backward(&f, ConsumerFirst).unwrap()
                } else {
                    f
                };
                let profile = Profile::capture(&run).unwrap();
                let loads = profile.loads(count).unwrap();
                assert_eq!(
                    leg.synchronous,
                    loads.evaluate(&vec![0; t.islands.len()]).unwrap()
                );
                assert_eq!(leg.optimized, loads.optimize().unwrap());
                assert_eq!(leg.total_aj, profile.total_aj);
                assert_eq!(leg.cycles, run.cycles());
                assert_eq!(leg.optimized.offsets[0], 0);
                assert!(leg.optimized.papr < leg.synchronous.papr);
                assert!(leg.optimized.cv < leg.synchronous.cv);
                for a in [&leg.synchronous, &leg.optimized] {
                    assert_eq!(a.phase_aj.len(), count);
                    assert_eq!(a.phase_aj.iter().sum::<u64>(), leg.total_aj);
                    let mean = leg.total_aj as f64 / count as f64;
                    assert_eq!(a.papr, *a.phase_aj.iter().max().unwrap() as f64 / mean);
                    let cv2 = a
                        .phase_aj
                        .iter()
                        .map(|&v| (v as f64 / mean - 1.0).powi(2))
                        .sum::<f64>()
                        / count as f64;
                    assert!((cv2.sqrt() - a.cv).abs() < 1e-15);
                }
                exhaustive(&profile, count);
            }
        }
    }
}

fn exhaustive(profile: &Profile<'_>, count: usize) {
    let mut rows = Vec::new();
    for island in &profile.islands {
        let mut row = vec![0; count];
        for cycle in &island.cycles {
            for (tick, &value) in cycle.ticks_aj.iter().enumerate() {
                row[tick * count / 8] += value;
            }
        }
        rows.push(row);
    }
    let brute = (0..count.pow(rows.len() as u32 - 1))
        .map(|mut code| {
            let mut offsets = vec![0; rows.len()];
            let mut sums = rows[0].clone();
            for (i, row) in rows.iter().enumerate().skip(1) {
                offsets[i] = code % count;
                code /= count;
                let mut shifted = row.clone();
                shifted.rotate_right(offsets[i]);
                for (x, y) in sums.iter_mut().zip(shifted) {
                    *x += y;
                }
            }
            let peak = *sums.iter().max().unwrap();
            let variance = sums
                .iter()
                .map(|&x| (count as i128 * i128::from(x) - i128::from(profile.total_aj)).pow(2))
                .sum::<i128>();
            (peak, variance, offsets, sums)
        })
        .min()
        .unwrap();
    let a = profile.loads(count).unwrap().optimize().unwrap();
    assert_eq!((a.offsets, a.phase_aj), (brute.2, brute.3));
}

#[test]
fn five_island_ties_and_large_cluster_coordinate_minima() {
    let [(_, mut t), ..] = canonical_cases();
    let mut unit = t.islands[0].clone();
    unit.program.truncate(1);
    for id in 2..8 {
        unit.id = 10 * id;
        unit.name = format!("extra-{id}");
        t.islands.push(unit.clone());
        if ![5, 6, 8].contains(&t.islands.len()) {
            continue;
        }
        let runs = verify_schedule_invariance(&t, 100).unwrap();
        for run in [&runs.forward, &runs.backward] {
            let profile = Profile::capture(run).unwrap();
            for n in [4, 8] {
                if t.islands.len() == 5 {
                    exhaustive(&profile, n);
                    continue;
                }
                let loads = profile.loads(n).unwrap();
                let best = loads.optimize().unwrap();
                assert_eq!(loads.optimize().unwrap(), best);
                assert_eq!(best.offsets[0], 0);
                assert!(best.papr < loads.synchronous().unwrap().papr);
                let key = |a: &Alignment| {
                    (
                        *a.phase_aj.iter().max().unwrap(),
                        a.phase_aj
                            .iter()
                            .map(|&v| u128::from(v).pow(2))
                            .sum::<u128>(),
                        a.offsets.clone(),
                    )
                };
                for i in 1..t.islands.len() {
                    for p in 0..n {
                        let mut offsets = best.offsets.clone();
                        offsets[i] = p;
                        assert!(key(&best) <= key(&loads.evaluate(&offsets).unwrap()));
                    }
                }
            }
        }
    }
}

#[test]
fn tank_pulses_follow_real_stage_events_and_link_edges() {
    let tables = Tables::committed().unwrap();
    let p = Prices::all(&tables)
        .unwrap()
        .into_iter()
        .find(|x| x.hz == 10e6)
        .unwrap();
    let fp = FrontPrices::at(&tables, &p).unwrap();
    let eta = p.etas()[0];
    let aj = |j: f64| (j * 1e18).round() as u64;
    let memory = aj(p.memory_class().0);
    let select = fp.ts_sel.0.price(eta, p.r.0) - fp.ts_unsel.0.price(eta, p.r.0);
    let read = aj(select + fp.bl_read.0.price(eta, p.r.0) * READ_SE as f64);
    for (name, t) in canonical_cases() {
        let f = exec_forward(&t, HighestChannelFirst, 100).unwrap();
        let mut runs = vec![f];
        if name != "commit-horizon" {
            runs.push(exec_backward(&runs[0], ConsumerFirst).unwrap());
        }
        for (back, run) in runs.iter().enumerate() {
            let profile = Profile::capture(run).unwrap();
            let ledger = run.energy().unwrap();
            let mut total = 0;
            let mut links = 0;
            for (i, island) in profile.islands.iter().enumerate() {
                let input = &run.islands()[i];
                let events = input.events();
                let samples = input.samples();
                assert_eq!(
                    events.decodes,
                    samples.iter().map(|s| u64::from(s.id_decodes)).sum()
                );
                assert_eq!(
                    events.rf_writes,
                    samples.iter().map(|s| u64::from(s.wb_writes)).sum()
                );
                let point = ledger.islands[i];
                let front = point.ledger.front;
                let decode = aj(
                    (front.id.0 + front.eq.0 + front.pc_add.0 + front.decoders.0)
                        / events.cycles as f64,
                );
                assert_eq!(island.cycles.len() as u64, events.cycles);
                let mut compute = 0;
                let mut passes = 0;
                let mut transfers = 0;
                for (cycle, row) in island.cycles.iter().enumerate() {
                    let s = row.sample;
                    assert_eq!(s, &input.samples()[cycle]);
                    let [fetch, id, ex, mem, wb] = row.stages_aj;
                    assert_eq!(fetch, memory * u64::from(s.if_fetches));
                    assert_eq!(
                        id,
                        decode * u64::from(s.id_decodes > 0) + read * u64::from(s.id_reads)
                    );
                    assert_eq!(mem, memory * u64::from(s.mem_ticks > 0));
                    assert_eq!(
                        wb,
                        aj(select) * u64::from(s.wb_writes) + read * u64::from(s.wb_uncomputes)
                    );
                    passes += ex;
                    let mut pulses = [0u64; 8];
                    pulses[0] += fetch;
                    pulses[4] += id;
                    pulses[7] += wb;
                    for (k, lanes) in s.ex_ops.iter().enumerate() {
                        for &op in lanes.iter().flatten() {
                            let duration = class_profile(op).1 as usize;
                            spread(&mut pulses, aj(p.pass_at(eta).0), duration, k * 8);
                        }
                    }
                    spread(&mut pulses, mem, s.mem_ticks as usize, 0);
                    if let Some(edge) = row.transfer {
                        let bridge = t.bridges.iter().find(|b| b.id == edge.channel).unwrap();
                        let cost = ledger
                            .bridges
                            .iter()
                            .find(|c| c.id == edge.channel)
                            .unwrap();
                        assert_eq!(edge.launch, (bridge.src == t.islands[i].id) != (back == 1));
                        assert_eq!(
                            edge.energy_aj as u128 * 2 * cost.words as u128,
                            cost.total_fj() * 1000
                        );
                        assert_eq!(row.stages_aj, [0; 5]);
                        pulses[if edge.launch { 7 } else { 0 }] += edge.energy_aj;
                        transfers += 1;
                        links += edge.energy_aj;
                    }
                    compute += row.floor_aj + row.stages_aj.iter().sum::<u64>();
                    for (observed, pulse) in row.ticks_aj.iter().zip(pulses) {
                        assert!((observed - pulse).abs_diff(row.floor_aj / 8) <= 1);
                    }
                    assert_eq!(
                        row.ticks_aj.iter().sum::<u64>(),
                        pulses.iter().sum::<u64>() + row.floor_aj
                    );
                    assert!(
                        row.phases(4)
                            .unwrap()
                            .eq(row.ticks_aj.chunks(2).map(|pair| pair[0] + pair[1]))
                    );
                }
                assert_eq!(passes, events.data_passes() * aj(p.pass_at(eta).0));
                assert_eq!(transfers, input.transfers());
                assert_eq!(compute, aj(point.measured.total_j.0));
                assert_eq!(compute, island.compute_aj);
                total += compute;
            }
            assert_eq!(u128::from(links), ledger.interconnect_fj * 1000);
            assert_eq!(profile.total_aj, total + links);
        }
    }
}

fn spread(ticks: &mut [u64; 8], charge: u64, duration: usize, start: usize) {
    for t in start..duration.min(start + 8) {
        ticks[t - start] +=
            charge / duration as u64 + u64::from((t as u64) < charge % duration as u64);
    }
}

#[test]
fn malformed_inputs_and_real_lockstep_disagreements_are_refused() {
    assert!(Scorecard::new(vec![]).is_err());
    let compare = |t: &SpatialCoreTopology| Comparison::run("bad", t, 4, 100);
    assert_eq!(
        compare(&SpatialCoreTopology::default()).unwrap_err(),
        SpatialError::EmptyTopology
    );
    let [(_, t), _, _, _, (_, mut horizon)] = canonical_cases();
    let f = exec_forward(&t, RoundRobin, 100).unwrap();
    let mut profile = Profile::capture(&f).unwrap();
    for n in [0, 1, 2, 3, 5, 6, 7, 9, 16, usize::MAX] {
        assert!(profile.loads(n).is_err());
        assert!(profile.islands[0].cycles[0].phases(n).is_err());
        assert!(Comparison::run("bad", &t, n, 100).is_err());
    }
    for n in [4, 8] {
        let loads = profile.loads(n).unwrap();
        for offsets in [
            &[][..],
            &[0],
            &[0, 0, 0],
            &[1, 0],
            &[0, n],
            &[0, usize::MAX],
        ] {
            assert!(loads.evaluate(offsets).is_err());
        }
    }
    profile.total_aj += 1;
    assert!(profile.loads(8).is_err());
    profile.total_aj = 0;
    assert!(profile.loads(4).is_err());
    profile.islands[0].cycles[0].ticks_aj = [u64::MAX; 8];
    assert!(profile.loads(8).is_err());
    profile.islands[0].cycles[0].ticks_aj = [u64::MAX, 0, 0, 0, 0, 0, 0, 0];
    assert!(profile.loads(4).is_err());
    profile.islands.clear();
    assert!(matches!(profile.loads(4), Err(SpatialError::EmptyTopology)));
    for input in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1e-30,
        f64::MAX,
        19.0,
    ] {
        assert!(attojoules(input).is_err());
    }
    assert_eq!(attojoules(0.0), Ok(0));
    assert_eq!(attojoules(1.6e-18), Ok(2));
    let mut other = t.clone();
    other.islands[1].initial_regs[31] = 1;
    let different = exec_forward(&other, RoundRobin, 100).unwrap();
    assert!(check_lockstep(&f, &different).is_err());
    assert!(check_lockstep(&f, &exec_backward(&f, RoundRobin).unwrap()).is_err());
    other.islands[1].phase_offset_ticks = 8;
    assert_eq!(compare(&other).unwrap_err(), SpatialError::InvalidPhase(1));
    assert!(Comparison::run("short", &t, 4, 1).is_err());
    horizon.islands[2].allows_horizon = false;
    assert_eq!(
        compare(&horizon).unwrap_err(),
        SpatialError::HorizonRequired(12)
    );
    horizon.islands[2].allows_horizon = true;
    horizon.islands[1]
        .program
        .push(t.islands[0].program[0].clone());
    assert_eq!(
        compare(&horizon).unwrap_err(),
        SpatialError::IrreversibleCommit(12)
    );
}

#[test]
fn burst_pulses_wait_for_tokens_and_credits_even_for_a_zero_word() {
    let (_, t) = &canonical_cases()[2];
    let f = exec_forward(t, ConsumerFirst, 100).unwrap();
    assert_eq!(f.bridges()[&10].launches, [7, 31, 11, 11, 0]);
    let p = Profile::capture(&f).unwrap();
    let times = |i: usize| {
        p.islands[i]
            .cycles
            .iter()
            .filter_map(|c| c.transfer.map(|_| c.sample.cycle))
            .collect::<Vec<_>>()
    };
    let (push, pop) = (times(0), times(1));
    assert_eq!((push.len(), pop.len()), (5, 5));
    assert!(f.islands()[0].waits() > 0);
    assert!(pop[1] > pop[0] + 1);
    let depth = t.bridges[0].capacity;
    for i in 1..push.len() {
        let credit = if i >= depth { pop[i - depth] } else { 0 };
        assert_eq!(push[i], push[i - 1].max(credit) + 1);
        if i > 1 {
            assert_eq!(pop[i], pop[i - 1].max(push[i]) + 1);
        }
    }
}

#[test]
fn a_single_live_island_has_only_the_pinned_assignment() {
    let [(_, mut t), ..] = canonical_cases();
    t.islands.truncate(1);
    t.islands[0].program.truncate(1);
    t.bridges.clear();
    for n in [4, 8] {
        let score = Comparison::run("one", &t, n, 100).unwrap();
        for leg in score.legs() {
            assert_eq!(leg.optimized, leg.synchronous);
            assert_eq!(leg.optimized.offsets, [0]);
            assert_eq!(leg.bridge_aj, 0);
        }
    }
}
