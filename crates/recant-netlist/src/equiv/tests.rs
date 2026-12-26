//! Inject faults after synthesis so each comparison must detect its own error.

use super::*;
use crate::adiabatic::{AdiabaticError, ClockPhase};
use crate::kernels::XOR4;

fn failure(change: impl FnOnce(&mut Targets<'_>)) -> EquivMismatch {
    let module = recant_mir::lower::lower(
        &recant_syntax::parse_checked("x y\n\nprocedure main\n  x ^= y\n").unwrap(),
    )
    .unwrap();
    let mut targets = Targets::lower(&module, 1, &[]).unwrap();
    change(&mut targets);
    let vectors = Vectors::automatic(&targets.circuit);
    targets.verify(vectors).unwrap_err()
}

#[test]
fn forward_failure_identifies_pipeline_and_vector() {
    for family in AdiabaticFamily::ALL {
        let err = failure(|t| {
            let net = match family {
                AdiabaticFamily::Lal2 => &mut t.lal2,
                AdiabaticFamily::S2lal => &mut t.s2lal,
            };
            net.outputs.swap(0, 1);
        });
        assert_eq!(
            err,
            EquivMismatch::Bits {
                target: Target::Adiabatic(family),
                direction: Dir::Forward,
                input: vec![1, 0],
                expected: vec![1, 0],
                observed: vec![0, 1],
            }
        );
    }
}

#[test]
fn reverse_failure_identifies_graph_and_lost_bit() {
    let err = failure(|t| t.graph.end[0][0] = !t.graph.end[0][0]);
    assert_eq!(
        err,
        EquivMismatch::Bits {
            target: Target::Verilog,
            direction: Dir::Backward,
            input: vec![0, 0],
            expected: vec![0, 0],
            observed: vec![1, 0],
        }
    );
}

#[test]
fn wrong_reversible_sequence_is_detected_independently() {
    let err = failure(|t| t.circuit.gates.clear());
    assert_eq!(
        err,
        EquivMismatch::Bits {
            target: Target::Gates,
            direction: Dir::Forward,
            input: vec![0, 1],
            expected: vec![1, 1],
            observed: vec![0, 1],
        }
    );
}

#[test]
fn timing_precedes_simulation_and_preserves_phase_details() {
    let err = failure(|t| {
        t.s2lal.stages[1].phase = ClockPhase::Phi3;
        t.graph.end[0][0] = !t.graph.end[0][0];
    });
    assert_eq!(
        err,
        EquivMismatch::Timing {
            family: AdiabaticFamily::S2lal,
            violation: AdiabaticError::StagePhaseMismatch {
                stage: 1,
                expected: ClockPhase::Phi1,
                found: ClockPhase::Phi3,
            },
        }
    );
}

#[test]
fn wrong_unitary_and_invalid_field_are_both_detected() {
    let change = |angle| {
        failure(|t| {
            let OpticalEligibility::Eligible(mesh) = &mut t.optical else {
                panic!("expected CNOT mesh")
            };
            mesh.columns[0].mzis[0].theta = angle;
        })
    };
    assert_eq!(
        change(0.0),
        EquivMismatch::Bits {
            target: Target::Optical,
            direction: Dir::Forward,
            input: vec![0, 1],
            expected: vec![1, 1],
            observed: vec![0, 1],
        }
    );
    for angle in [std::f64::consts::FRAC_PI_2, f64::NAN] {
        assert!(matches!(change(angle), EquivMismatch::Simulation {
            target: Target::Optical, input, ..
        } if input == [0, 1]));
    }
}

#[test]
fn enumeration_and_seeding_respect_free_bit_positions() {
    let m = XOR4.module().unwrap();
    let circuit = Targets::lower(&m, 2, &[1]).unwrap().circuit;
    let all = Vectors::automatic(&circuit);
    let stores = all.stores(&circuit).collect::<Vec<_>>();
    assert_eq!(stores.len(), 16);
    for (i, store) in stores.iter().enumerate() {
        assert_eq!(*store, [i as u32 % 4, 0, i as u32 / 4]);
    }
    let samples = |seed| {
        Vectors {
            coverage: Coverage::Seeded(seed),
            count: 12,
        }
        .stores(&circuit)
        .collect::<Vec<_>>()
    };
    assert_eq!(samples(0), samples(0));
    assert_ne!(samples(0), samples(1));
    assert!(samples(0).iter().all(|s| s[1] == 0 && s[0] < 4 && s[2] < 4));
}
