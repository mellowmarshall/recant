#![doc = "Read the real pre-uncompute R-MIR logits and compare the entire return store."]

use super::baby_jev_spec;
use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_mir::interp::{self, State};
use recant_mir::ir::{Dir, Module};
use recant_mir::{park, wf};
use recant_onnx::emit_tcn::lower_tcn;
use recant_onnx::parse_tcn::parse_tcn_onnx;
use recant_onnx::tcn::eval_tcn_reference;
use recant_onnx::tcn_parked::{ParkedWeightConfig, lower_tcn_parked};
use recant_onnx::tcn_proto::encode_tcn_onnx;
use recant_onnx::tcn_stream::{TCN_RMIR_FUEL, TcnStreamRunner};

pub(super) fn frames() -> Vec<Vec<i8>> {
    vec![
        vec![40, -30],
        vec![-60, 55],
        vec![90, 20],
        vec![-110, -80],
        vec![120, -40],
        vec![-25, 115],
        vec![75, 75],
        vec![-95, 10],
        vec![15, -120],
        vec![127, 127],
        vec![-128, -128],
        vec![5, -5],
    ]
}

pub(super) fn entering(module: &Module, name: &str) -> Module {
    let mut copy = module.clone();
    copy.main = module
        .procs
        .iter()
        .find(|p| p.name == name)
        .unwrap()
        .clone();
    copy
}

#[test]
fn parked_weight_lifecycle_is_sound() {
    let spec = baby_jev_spec();
    let parked = lower_tcn_parked(&spec, &ParkedWeightConfig::PerWeight).unwrap();
    let checked = wf::check(&parked.module).unwrap();
    park::check(&checked).unwrap();
    let report = audit(&parked.module);
    assert_eq!(report.classification, ChargeClassification::ZeroBurn);
    assert!(report.park_valid && report.involution.holds && report.involution.inverse_park_valid);
    assert_eq!(report.burn_sites().count(), 0);
    let stats = &parked.lifecycle;
    assert_eq!(stats.parked_weight_words, 108);
    assert_eq!(stats.active_weight_words, 1);
    assert_eq!(
        stats.park_ops,
        108 + 4 * parked.program.geometry.macs_per_step as u64
    );
    assert_eq!(stats.park_ops, stats.wake_ops);
    assert!((0.9..1.0).contains(&stats.park_duty_cycle_frac));
    let start = parked.program.layout.store(&[0; 16], &parked.program.rom);
    let loader = entering(&parked.module, "tcn_load");
    let state = State::flat(loader.vars.len(), &start).unwrap();
    let loaded =
        interp::run_state(&wf::check(&loader).unwrap(), Dir::Forward, 16, 0, state).unwrap();
    let weights = &loaded.vars[loaded.vars.len() - 108..];
    assert!(weights.iter().all(|cell| cell.park == Some(false)));
    assert!(weights.iter().any(|cell| cell.w != 0));
    let mut runner = TcnStreamRunner::from_program(parked.program, -4);
    let stream = runner.run_stream(&frames()).unwrap();
    assert!(stream.all_parity_verified && stream.all_reverse_roundtrip_verified);
}

#[test]
fn parked_and_plain_logits_and_roundtrips_match_reference() {
    let spec = baby_jev_spec();
    let bytes = encode_tcn_onnx(&spec).unwrap();
    let spec = parse_tcn_onnx(&bytes, spec.name, spec.class_labels).unwrap();
    let plain = lower_tcn(&spec).unwrap();
    let plain_module = plain.lowered_module().unwrap();
    let plain_forward = entering(&plain_module, "tcn_forward_logits");
    let parked = lower_tcn_parked(&spec, &ParkedWeightConfig::default()).unwrap();
    let loader = entering(&parked.module, "tcn_load");
    let forward = entering(&parked.module, "tcn_forward_logits");
    let loader = wf::check(&loader).unwrap();
    let forward = wf::check(&forward).unwrap();
    let plain_forward = wf::check(&plain_forward).unwrap();
    let fill = spec.layers[0].requant.input_zero() as i8;
    let mut plain_runner = TcnStreamRunner::from_program(plain, fill);
    let mut parked_runner = TcnStreamRunner::from_program(parked.program, fill);
    let stream = frames();
    let left = plain_runner.run_stream(&stream).unwrap();
    let right = parked_runner.run_stream(&stream).unwrap();
    let mut window = vec![fill; spec.in_channels * spec.window_len];
    for (a, b) in left.steps.iter().zip(&right.steps) {
        for (row, &sample) in window.chunks_mut(spec.window_len).zip(&a.input_frame) {
            row.rotate_left(1);
            *row.last_mut().unwrap() = sample;
        }
        let reference = eval_tcn_reference(&spec, &window).unwrap();
        let input: Vec<_> = window.iter().map(|&v| v as i32).collect();
        for (runner, checked, load, trace) in [
            (&plain_runner, &plain_forward, false, a),
            (&parked_runner, &forward, true, b),
        ] {
            let program = runner.program();
            let layout = &program.layout;
            let start = layout.store(&input, &program.rom);
            let mut state = State::flat(layout.vars.len(), &start).unwrap();
            if load {
                state = interp::run_state(&loader, Dir::Forward, TCN_RMIR_FUEL, 0, state).unwrap();
            }
            let result = interp::run_state(checked, Dir::Forward, TCN_RMIR_FUEL, 0, state).unwrap();
            let logits: Vec<_> = result.vars
                [layout.hidden.end - spec.head.num_classes..layout.hidden.end]
                .iter()
                .map(|v| v.w as i32)
                .collect();
            assert_eq!(logits, reference.logits);
            assert_eq!(trace.predicted_class_id, reference.predicted_class);
            assert!(trace.scratch_zero_verified && trace.reverse_roundtrip_verified);
        }
    }
    assert_eq!(left.steps.len(), stream.len());
    assert_eq!(right.steps.len(), stream.len());
}
