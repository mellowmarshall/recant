#![doc = "Canonical dilated classifier and its two-model priority watcher."]

use recant_onnx::graph::QParams;
use recant_onnx::tcn::{
    DEFAULT_BABY_JEV_LABELS, TcnHead, TcnHeadRequant, TcnLayer, TcnPool, TcnPoolKind,
    TcnPoolRequant, TcnRequant, TcnStreamSpec,
};
use recant_onnx::tcn_watcher::{WatcherAction::*, WatcherClassifier, WatcherSpec};

pub(crate) fn baby_jev_labels() -> Vec<String> {
    DEFAULT_BABY_JEV_LABELS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub(crate) fn qp(scale: f32, zero: i32) -> QParams {
    QParams { scale, zero }
}

pub(crate) fn baby_jev_spec() -> TcnStreamSpec {
    let q_in = qp(0.25, -4);
    let q_mid = qp(0.25, 2);
    let q_pool = qp(0.25, 0);
    let q_out = qp(0.5, 0);
    let q_w = qp(0.25, 0);
    let l0 = TcnLayer::causal(
        2,
        4,
        3,
        1,
        vec![
            2, -1, 3, 1, 0, -2, -1, 2, 1, 3, -1, 2, 1, 1, -2, 0, 2, -1, -2, 1, 2, -1, 3, 1,
        ],
        vec![4, -2, 3, 1],
        TcnRequant::StepTable {
            input: q_in,
            weight: q_w,
            output: q_mid,
        },
        true,
        false,
    );
    let l1 = TcnLayer::causal(
        4,
        4,
        2,
        2,
        vec![
            2, -1, 1, 0, 0, 1, -1, 2, -1, 2, 1, 1, 1, -1, 0, 1, 1, 0, -1, 2, 2, -1, 1, 0, 0, 1, 2,
            -1, -1, 1, 1, 2,
        ],
        vec![2, -3, 1, 0],
        TcnRequant::StepTable {
            input: q_mid,
            weight: q_w,
            output: q_mid,
        },
        false,
        true,
    );
    let l2 = TcnLayer::causal(
        4,
        4,
        2,
        4,
        vec![
            1, 2, -1, 0, 0, -1, 2, 1, 2, -1, 0, 1, -1, 2, 1, 0, -1, 1, 2, -1, 1, 0, -1, 2, 0, 2,
            -1, 1, 2, 1, 0, -1,
        ],
        vec![-1, 2, 0, 3],
        TcnRequant::StepTable {
            input: q_mid,
            weight: q_w,
            output: q_mid,
        },
        true,
        true,
    );
    let pool = TcnPool {
        kind: TcnPoolKind::GlobalAvg,
        requant: TcnPoolRequant::QParams {
            input: q_mid,
            output: q_pool,
        },
    };
    let head = TcnHead {
        in_channels: 4,
        num_classes: 5,
        weights: vec![
            3, -1, 1, -2, -2, 4, 0, 1, 1, -3, 3, -1, -1, 2, -2, 3, 2, 1, -3, 2,
        ],
        biases: vec![1, -2, 3, -1, 0],
        requant: TcnHeadRequant::StepTable {
            input: q_pool,
            weight: q_w,
            output: q_out,
        },
    };
    TcnStreamSpec {
        name: "baby_jev_dilated_tcn".to_string(),
        window_len: 8,
        in_channels: 2,
        layers: vec![l0, l1, l2],
        pool,
        head,
        class_labels: baby_jev_labels(),
    }
}

pub(crate) fn watcher() -> WatcherSpec {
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
