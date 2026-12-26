#![doc = "Cross-check the streaming tank against both legs of the materialized data-rail trace."]

use crate::support::{core, timing};
use recant_core_model::invariants::Invariant;
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::pipeline::{Core, CycleSnap};
use recant_core_model::tank::{Recovery, TankBalance, trace_core};
use recant_emu::machine::{Dir, Machine, Trap};

const LIMIT: u64 = 10_000;
const BURN: &str = include_str!("../../../../spec/lang/examples/memory/burn.rc");
const MEMORY: &str = include_str!("../../../../spec/lang/examples/memory/memory_xor.rc");

fn machine(src: &str, start: &[u32]) -> Machine {
    let parsed = recant_syntax::parse(src).unwrap();
    let module = recant_mir::lower::lower(&parsed).unwrap();
    let checked = recant_mir::wf::check(&module).unwrap();
    let compiled =
        recant_backend::compile_mem(&checked, (start.len() - module.vars.len()) as u32).unwrap();
    compiled.load(start, Dir::Forward)
}

fn snapshots(core: &mut Core) -> Vec<CycleSnap> {
    let mut snaps = Vec::new();
    core.run_observed(LIMIT, |_, _| {}, |s| snaps.push(s.clone()))
        .unwrap();
    snaps
}

#[test]
fn every_prefix_conserves_charge_across_the_direction_change() {
    let machines = vec![
        machine(MEMORY, &[0, 0, 0, 5, 6, 7]),
        machine(BURN, &[0, 0]),
        machine(
            "a b c d\nprocedure main a += b; c += d",
            &[u32::MAX, 2, 3, 4],
        ),
    ];
    let eta = recant_energy::parse(recant_energy::DEFAULT).unwrap().eta.0[0];
    for dual in [false, true] {
        let mut pipeline = core(timing(), machines.clone(), dual).with_launch_offsets(&[5, 0, 10]);
        let lock = there_and_back_on(pipeline.clone(), LIMIT).unwrap();
        let mut audit = Recovery::new(&pipeline).unwrap();
        assert_eq!(audit.balance(), TankBalance::default());
        assert!(lock.emu_mem > 0);
        if dual {
            assert!(lock.events.bundles > 0);
        }
        for (leg, expected) in lock.tank.into_iter().enumerate() {
            if leg == 1 {
                for t in 0..machines.len() {
                    pipeline.set_dir(t, Dir::Backward).unwrap();
                }
            }
            let trace = trace_core(&mut pipeline.clone(), LIMIT, true).unwrap();
            let snaps = snapshots(&mut pipeline);
            assert_eq!(snaps.len(), trace.rows.len());
            assert!(!snaps.is_empty());
            for (snap, row) in snaps.iter().zip(&trace.rows) {
                let before = audit.balance();
                audit.push(snap).unwrap();
                let after = audit.balance();
                let opening = u128::from(before.stored_aj);
                let stored = (row.data_f * trace.vdd * trace.vdd * 0.5e18).round() as u128;
                let recovered = after.recovered_aj - before.recovered_aj;
                let heat = after.dissipated_aj - before.dissipated_aj;
                assert_eq!(after.cycle, row.cycle);
                assert_eq!(after.input_aj - before.input_aj, stored);
                assert_eq!(u128::from(after.stored_aj), stored);
                assert!(recovered <= opening);
                assert!((recovered as f64 - eta * opening as f64).abs() < 1.0);
                assert_eq!(heat + recovered, opening);
                assert_eq!(
                    after.input_aj,
                    stored + after.dissipated_aj + after.recovered_aj
                );
                assert_eq!(after.dissipated_aj, after.zero_burn_aj);
                assert_eq!(after.burns, 0);
            }
            assert_eq!(audit.balance(), expected);
        }
        assert_eq!(pipeline.events, lock.events);
        assert_eq!(lock.tank[1].cycle, lock.events.cycles);
        assert!(lock.tank[1].recovered_aj > lock.tank[0].recovered_aj);
        assert!(lock.tank[0].recovered_aj > 0);
    }
}

#[test]
fn only_retired_burns_increase_heat_above_the_zero_burn_trace() {
    let mut pipeline = core(timing(), vec![machine(BURN, &[3, 0])], true);
    let lock = there_and_back_on(pipeline.clone(), LIMIT).unwrap();
    assert_eq!(
        lock.legs[0].map(|l| l.trap),
        [Some(Trap::THalt), Some(Trap::THorizon)]
    );
    let mut audit = Recovery::new(&pipeline).unwrap();
    let mut reversible = audit.clone();
    for (leg, expected) in lock.tank.into_iter().enumerate() {
        if leg == 1 {
            pipeline.set_dir(0, Dir::Backward).unwrap();
        }
        for mut snap in snapshots(&mut pipeline) {
            let prev = audit.balance();
            audit.push(&snap).unwrap();
            let next = audit.balance();
            let burned = u128::from(snap.wb_burns);
            snap.wb_burns = 0;
            reversible.push(&snap).unwrap();
            let reference = reversible.balance();
            assert_eq!(next.zero_burn_aj, reference.dissipated_aj);
            assert_eq!(next.recovered_aj, reference.recovered_aj);
            assert_eq!(next.stored_aj, reference.stored_aj);
            let delta = next.dissipated_aj - reference.dissipated_aj;
            assert_eq!(next.input_aj - reference.input_aj, delta);
            assert_eq!(
                delta - (prev.dissipated_aj - prev.zero_burn_aj),
                burned * 15_150_000
            );
        }
        assert_eq!(audit.balance(), expected);
        assert_eq!(expected.burns, 2);
        assert_eq!(expected.dissipated_aj - expected.zero_burn_aj, 30_300_000);
    }
}

#[test]
fn rejects_broken_balances_even_when_total_energy_still_matches() {
    let mut pipeline = core(timing(), vec![machine(BURN, &[3, 0])], false);
    let mut audit = Recovery::new(&pipeline).unwrap();
    let snaps = snapshots(&mut pipeline);
    let mut iter = snaps.iter();
    let burn = iter
        .find(|s| {
            if s.wb_burns != 0 {
                return true;
            }
            audit.push(s).unwrap();
            false
        })
        .unwrap();
    let prev = audit.balance();
    let mut valid = audit.clone();
    valid.push(burn).unwrap();
    let next = valid.balance();
    let rejects = |bad: TankBalance, invariant| {
        let err = audit.check_next(burn, &bad).unwrap_err();
        assert_eq!((err.invariant, err.cycle), (invariant, burn.cycle));
    };
    let mut bad = next;
    bad.input_aj += 1;
    rejects(bad, Invariant::TankConservation);
    let mut bad = next;
    bad.stored_aj += 1;
    bad.input_aj += 1;
    rejects(bad, Invariant::TankConservation);
    let mut bad = next;
    bad.recovered_aj += 1;
    bad.dissipated_aj -= 1;
    bad.zero_burn_aj -= 1;
    rejects(bad, Invariant::ChargeRecovery);
    let mut bad = next;
    bad.recovered_aj = prev.recovered_aj + u128::from(prev.stored_aj) + 1;
    bad.dissipated_aj = bad.input_aj - bad.recovered_aj - u128::from(bad.stored_aj);
    rejects(bad, Invariant::ChargeRecovery);
    let mut bad = next;
    bad.input_aj -= next.dissipated_aj - next.zero_burn_aj;
    bad.dissipated_aj = next.zero_burn_aj;
    rejects(bad, Invariant::BurnDissipation);
    let mut bad = next;
    bad.zero_burn_aj = prev.zero_burn_aj - 1;
    rejects(bad, Invariant::BurnDissipation);
    assert_eq!(
        audit.push(iter.next().unwrap()).unwrap_err().invariant,
        Invariant::ChargeRecovery
    );
    assert_eq!(audit.balance(), prev);
    audit.push(burn).unwrap();
    assert_eq!(audit.balance(), next);
}
