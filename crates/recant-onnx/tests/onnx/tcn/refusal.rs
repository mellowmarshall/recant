//! Fail-closed structural, dilation, causal padding, quantization, label,
//! accumulator-overflow, and DoS cap validation tests for TCN specifications.

use super::{baby_jev_spec, qp};
use recant_onnx::tcn::{
    MAX_TCN_RECEPTIVE_FIELD, TcnError, TcnHeadRequant, TcnLayer, TcnPoolRequant, TcnRequant,
    eval_tcn_argmax, eval_tcn_reference,
};

#[test]
fn tcn_validation_rejects_dimensions_dilations_padding_and_rf_overflow() {
    let base = baby_jev_spec();

    let mut s = base.clone();
    s.window_len = 0;
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "window_len",
            ..
        })
    ));

    let mut s = base.clone();
    s.window_len = 65;
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "window_len",
            ..
        })
    ));

    let mut s = base.clone();
    s.in_channels = 0;
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "in_channels",
            ..
        })
    ));

    let mut s = base.clone();
    s.in_channels = 17;
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "in_channels",
            ..
        })
    ));

    let mut s = base.clone();
    s.layers.clear();
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "layers",
            ..
        })
    ));

    let mut s = base.clone();
    s.layers[0].kernel_size = 6;
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "kernel_size",
            ..
        })
    ));

    for bad_d in [0usize, 3, 6, 64] {
        let mut s = base.clone();
        s.layers[1].dilation = bad_d;
        assert!(matches!(
            s.validate(),
            Err(TcnError::InvalidDilation { layer: 1, .. })
        ));
    }

    let mut s = base.clone();
    s.layers[1].pad_right = 1;
    assert!(matches!(
        s.validate(),
        Err(TcnError::NonCausalPadding { layer: 1, .. })
    ));

    let mut s = base.clone();
    s.layers[1].pad_left = 0;
    assert!(matches!(
        s.validate(),
        Err(TcnError::NonCausalPadding { layer: 1, .. })
    ));

    let q = qp(0.25, 0);
    let wide_layer = TcnLayer::causal(
        1,
        1,
        5,
        32,
        vec![1; 5],
        vec![0],
        TcnRequant::StepTable {
            input: q,
            weight: q,
            output: q,
        },
        false,
        false,
    );
    let mut rf_spec = base.clone();
    rf_spec.in_channels = 1;
    rf_spec.window_len = 8;
    rf_spec.layers = vec![wide_layer.clone(), wide_layer];
    rf_spec.pool.requant = TcnPoolRequant::QParams {
        input: q,
        output: q,
    };
    rf_spec.head.in_channels = 1;
    rf_spec.head.weights = vec![1; 5];
    rf_spec.head.requant = TcnHeadRequant::Exact {
        input_zero: 0,
        weight_zero: 0,
    };
    assert!(matches!(
        rf_spec.validate(),
        Err(TcnError::ReceptiveFieldOverflow {
            receptive_field: 257,
            limit: MAX_TCN_RECEPTIVE_FIELD
        })
    ));
}

#[test]
fn tcn_validation_rejects_qparams_labels_residual_overflow_and_dos_caps() {
    let base = baby_jev_spec();

    let mut s = base.clone();
    s.layers[0].weights.pop();
    assert!(matches!(
        s.validate(),
        Err(TcnError::ShapeMismatch {
            context: "layer weights",
            ..
        })
    ));

    let mut s = base.clone();
    s.layers[0].biases.pop();
    assert!(matches!(
        s.validate(),
        Err(TcnError::ShapeMismatch {
            context: "layer biases",
            ..
        })
    ));

    for bad_scale in [0.0f32, -0.25, f32::NAN, f32::INFINITY] {
        let mut s = base.clone();
        s.layers[0].requant = TcnRequant::StepTable {
            input: qp(bad_scale, 0),
            weight: qp(0.25, 0),
            output: qp(0.25, 2),
        };
        assert!(matches!(s.validate(), Err(TcnError::InvalidQParams { .. })));
    }

    let mut s = base.clone();
    s.layers[0].requant = TcnRequant::Shift {
        input_zero: 0,
        weight_zero: 0,
        output_zero: 2,
        shift: 31,
    };
    assert!(matches!(s.validate(), Err(TcnError::InvalidQParams { .. })));

    let mut s = base.clone();
    s.layers[0].residual = true;
    assert!(matches!(
        s.validate(),
        Err(TcnError::IncompatibleResidual { layer: 0, .. })
    ));

    let mut s = base.clone();
    s.class_labels[2] = "   ".to_string();
    assert!(matches!(s.validate(), Err(TcnError::InvalidLabels { .. })));

    let mut s = base.clone();
    s.class_labels[3] = s.class_labels[0].clone();
    assert!(matches!(s.validate(), Err(TcnError::InvalidLabels { .. })));

    let mut s = base.clone();
    s.class_labels = vec!["ONLY_ONE".into()];
    assert!(matches!(
        s.validate(),
        Err(TcnError::InvalidDimension {
            field: "num_classes",
            ..
        })
    ));

    let mut s = base.clone();
    s.layers[0].biases[0] = i32::MAX;
    assert!(matches!(
        s.validate(),
        Err(TcnError::AccumulatorOverflow { .. })
    ));

    let mut s = base.clone();
    s.head.biases[0] = i32::MAX;
    assert!(matches!(
        s.validate(),
        Err(TcnError::AccumulatorOverflow { .. })
    ));

    let q = qp(0.25, 0);
    let mut big = base.clone();
    big.window_len = 64;
    big.in_channels = 16;
    big.layers = vec![TcnLayer::causal(
        16,
        16,
        5,
        1,
        vec![1; 16 * 16 * 5],
        vec![0; 16],
        TcnRequant::StepTable {
            input: q,
            weight: q,
            output: q,
        },
        false,
        false,
    )];
    big.pool.requant = TcnPoolRequant::QParams {
        input: q,
        output: q,
    };
    big.head.in_channels = 16;
    big.head.weights = vec![1; 5 * 16];
    big.head.requant = TcnHeadRequant::Exact {
        input_zero: 0,
        weight_zero: 0,
    };
    assert!(matches!(
        big.validate(),
        Err(TcnError::LimitExceeded {
            what: "total MACs",
            ..
        })
    ));

    assert!(matches!(
        eval_tcn_argmax(&[42]),
        Err(TcnError::InvalidDimension {
            field: "num_classes",
            ..
        })
    ));
    assert!(matches!(
        eval_tcn_reference(&base, &[0i8; 3]),
        Err(TcnError::ShapeMismatch {
            context: "window_ncl",
            ..
        })
    ));
}
