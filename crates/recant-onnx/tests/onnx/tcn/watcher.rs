#![doc = "Priority arbitration, reversible dispatch, and atomic window updates."]

use super::{
    baby_jev_spec,
    parked::{entering, frames},
};
use recant_mir::{interp, ir::Dir, wf};
use recant_onnx::tcn::eval_tcn_reference;
use recant_onnx::tcn_watcher::{
    WatcherAction::*, WatcherClassifier, WatcherSpec, WatcherState, lower_watcher,
};

pub(super) fn watcher() -> WatcherSpec {
    let one = baby_jev_spec();
    let mut two = one.clone();
    two.name = "reversed".into();
    two.head.weights.reverse();
    two.head.biases.reverse();
    let handlers: Vec<_> = [Running, Succeeded, Failed, NeedsInput, StuckLoop]
        .into_iter()
        .enumerate()
        .collect();
    WatcherSpec {
        classifiers: vec![
            WatcherClassifier {
                model: one,
                handlers: handlers.clone(),
            },
            WatcherClassifier {
                model: two,
                handlers,
            },
        ],
        priority: vec![Failed, StuckLoop, NeedsInput, Succeeded, Running],
    }
}

#[test]
fn watcher_single_fire_dispatch_is_exhaustive_and_reversible() {
    let spec = watcher();
    let program = lower_watcher(&spec, &Default::default()).unwrap();
    let dispatch = entering(&program.module, "watch_dispatch");
    let checked = wf::check(&dispatch).unwrap();
    let slot = |name| dispatch.vars.iter().position(|v| v == name).unwrap();
    let mut winners = std::collections::BTreeSet::new();
    for a in 0..5 {
        for b in 0..5 {
            let mut start = program.initial_store.clone();
            start[slot("c0_out_class")] = a;
            start[slot("c1_out_class")] = b;
            let expected = [4, 3, 0, 2, 1][a as usize].min([4, 3, 0, 2, 1][b as usize]);
            let result = interp::run(&checked, Dir::Forward, 16, 0, &start).unwrap();
            let mut want = start.clone();
            want[program.output] = expected;
            assert_eq!(result, want);
            winners.insert(result[program.output]);
            assert_eq!(
                interp::run(&checked, Dir::Backward, 16, 0, &result).unwrap(),
                start
            );
        }
    }
    assert_eq!(winners.len(), 5);
    let mut invalid = program.initial_store;
    invalid[slot("c1_out_class")] = 5;
    assert_eq!(
        interp::run(&checked, Dir::Forward, 16, 0, &invalid),
        Err(interp::Stop::Assert)
    );
}

#[test]
fn watcher_steps_and_batches_commit_only_after_roundtrip() {
    let spec = watcher();
    let mut state = WatcherState::new(&spec).unwrap();
    let stream = frames();
    let mut expected = Vec::new();
    let mut window = vec![-4; 16];
    for frame in &stream {
        for (row, &sample) in window.chunks_mut(8).zip(frame) {
            row.rotate_left(1);
            row[7] = sample;
        }
        let rank = spec
            .classifiers
            .iter()
            .map(|c| {
                let class = eval_tcn_reference(&c.model, &window)
                    .unwrap()
                    .predicted_class;
                [4, 3, 0, 2, 1][class]
            })
            .min()
            .unwrap();
        expected.push(spec.priority[rank]);
    }
    assert_eq!(state.step(&stream[0]).unwrap(), expected[0]);
    let before = [state.window(0), state.window(1)];
    assert!(state.step_batch(&[stream[1].clone(), vec![0]]).is_err());
    assert!(state.step(&[]).is_err());
    assert_eq!(state.steps(), 1);
    assert_eq!([state.window(0), state.window(1)], before);
    assert_eq!(state.step_batch(&stream[1..]).unwrap(), expected[1..]);
    assert_eq!(state.steps(), stream.len());
    assert_eq!(state.window(0).unwrap(), window);
    assert_eq!(state.window(1).unwrap(), window);
}

#[test]
fn watcher_rejects_missing_handler() {
    let mut spec = watcher();
    spec.classifiers[0].handlers.remove(1);
    assert!(spec.validate().is_err());
}

#[test]
fn watcher_refuses_ambiguous_or_unreachable_tables() {
    let reject = |mutate: fn(&mut WatcherSpec)| {
        let mut spec = watcher();
        mutate(&mut spec);
        assert!(spec.validate().is_err());
        assert!(WatcherState::new(&spec).is_err());
    };
    reject(|s| s.classifiers.clear());
    reject(|s| s.priority.clear());
    reject(|s| s.priority.push(Failed));
    reject(|s| s.classifiers[1].model.name = s.classifiers[0].model.name.clone());
    reject(|s| s.classifiers[1].model.window_len -= 1);
    reject(|s| {
        let m = &mut s.classifiers[1].model;
        m.in_channels = 1;
        m.layers[0].in_channels = 1;
        m.layers[0].weights.truncate(12);
        m.validate().unwrap();
    });
    reject(|s| s.classifiers[0].handlers.push((0, Failed)));
    reject(|s| s.classifiers[0].handlers[2].0 = usize::MAX);
    reject(|s| {
        s.priority.remove(1);
    });
    reject(|s| s.classifiers[0].handlers[0].1 = Succeeded);
    reject(|s| {
        for c in &mut s.classifiers {
            c.handlers[2].1 = Running;
        }
    });
}

#[test]
fn one_classifier_and_custom_priority_use_dense_action_ids() {
    let mut spec = watcher();
    spec.classifiers.truncate(1);
    spec.classifiers[0].handlers.reverse();
    spec.priority.rotate_left(2);
    let config = recant_onnx::tcn_parked::ParkedWeightConfig::PerWeight;
    let mut state = WatcherState::with_config(&spec, &config).unwrap();
    assert_eq!(state.program().lifecycle.parked_weight_words, 108);
    for frame in frames() {
        let actual = state.step(&frame).unwrap();
        let model = &spec.classifiers[0].model;
        let class = eval_tcn_reference(model, &state.window(0).unwrap())
            .unwrap()
            .predicted_class;
        assert_eq!(
            actual,
            [Running, Succeeded, Failed, NeedsInput, StuckLoop][class]
        );
    }
}

#[test]
fn watcher_compute_keeps_each_models_logits_and_padding() {
    use recant_onnx::tcn::{TcnHeadRequant, TcnRequant};
    let mut spec = watcher();
    let second = &mut spec.classifiers[1].model;
    second.layers[0].requant = TcnRequant::Shift {
        input_zero: 7,
        weight_zero: 127,
        output_zero: 2,
        shift: 8,
    };
    second.layers[0].weights[2] = -128;
    second.head.requant = TcnHeadRequant::Exact {
        input_zero: 0,
        weight_zero: -128,
    };
    second.head.weights[0] = 127;
    let mut state = WatcherState::new(&spec).unwrap();
    assert_eq!(state.window(0).unwrap(), vec![-4; 16]);
    assert_eq!(state.window(1).unwrap(), vec![7; 16]);
    let compute = entering(&state.program().module, "watch_compute");
    let checked = wf::check(&compute).unwrap();
    let slot = |name: String| compute.vars.iter().position(|v| *v == name).unwrap();
    for frame in frames() {
        state.step(&frame).unwrap();
        let program = state.program();
        let mut words = program.initial_store.clone();
        for (i, input) in program.inputs.iter().enumerate() {
            for (v, x) in words[input.clone()]
                .iter_mut()
                .zip(state.window(i).unwrap())
            {
                *v = x as i32 as u32;
            }
        }
        let start = interp::State::flat(compute.vars.len(), &words).unwrap();
        let end = interp::run_state(&checked, Dir::Forward, 16, 0, start.clone()).unwrap();
        for (i, classifier) in spec.classifiers.iter().enumerate() {
            let reference =
                eval_tcn_reference(&classifier.model, &state.window(i).unwrap()).unwrap();
            for (k, logit) in reference.logits.iter().enumerate() {
                assert_eq!(end.vars[slot(format!("c{i}_lg{k}"))].w, *logit as u32);
            }
            assert_eq!(
                end.vars[slot(format!("c{i}_out_class"))].w as usize,
                reference.predicted_class
            );
        }
        assert_eq!(
            interp::run_state(&checked, Dir::Backward, 16, 0, end).unwrap(),
            start
        );
    }
}
