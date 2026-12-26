//! Exact integer reference evaluator for causal dilated TCN stream classifiers.

use super::{MAX_TCN_CLASSES, TcnError, TcnStreamSpec};
use crate::requant::{QMAX, QMIN};

/// Pure-Rust quantized integer reference output for one causal window evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcnReferenceOutput {
    /// Output activations after each dilated TCN stage (`[out_channels, window_len]`).
    pub layer_outputs: Vec<Vec<i32>>,
    /// Pooled feature vector (`[last_channels]`).
    pub pooled: Vec<i32>,
    /// Class logits produced by the linear classification head (`[num_classes]`).
    pub logits: Vec<i32>,
    /// Winning class index (`0..num_classes`, smallest index breaks ties).
    pub predicted_class: usize,
}

/// Minimum bit-width `ceil(log2(n))` for `n >= 2`.
pub fn ceil_log2(n: usize) -> u64 {
    if n <= 1 {
        return 0;
    }
    u64::from(usize::BITS - (n - 1).leading_zeros())
}

/// Deterministic argmax over signed 32-bit logits where the smallest index wins ties.
pub fn eval_tcn_argmax(logits: &[i32]) -> Result<usize, TcnError> {
    if logits.len() < 2 {
        return Err(TcnError::InvalidDimension {
            field: "num_classes",
            value: logits.len(),
            min: 2,
            max: MAX_TCN_CLASSES,
        });
    }
    let mut best_idx = 0usize;
    let mut best_val = logits[0];
    for (idx, &val) in logits.iter().enumerate().skip(1) {
        if val > best_val {
            best_val = val;
            best_idx = idx;
        }
    }
    Ok(best_idx)
}

/// Evaluate a validated TCN stream classifier in exact integer arithmetic on an NCL window
/// `[in_channels, window_len]` (where index `c * window_len + t` holds channel `c` at frame `t`,
/// with `t = 0` oldest and `t = window_len - 1` newest).
pub fn eval_tcn_reference(
    spec: &TcnStreamSpec,
    window_ncl: &[i8],
) -> Result<TcnReferenceOutput, TcnError> {
    spec.validate()?;
    let expected = spec.in_channels * spec.window_len;
    if window_ncl.len() != expected {
        return Err(TcnError::ShapeMismatch {
            context: "window_ncl",
            expected,
            actual: window_ncl.len(),
        });
    }
    let mut cur: Vec<i32> = window_ncl.iter().map(|&v| i32::from(v)).collect();
    let mut layer_outputs = Vec::with_capacity(spec.layers.len());
    for layer in &spec.layers {
        let za = i64::from(layer.requant.input_zero());
        let zw = i64::from(layer.requant.weight_zero());
        let zy = layer.requant.output_zero();
        let mut next = vec![0i32; layer.out_channels * spec.window_len];
        for oc in 0..layer.out_channels {
            for t in 0..spec.window_len {
                let mut acc = i64::from(layer.biases[oc]);
                layer.for_each_causal_tap(spec.window_len, oc, t, |xi, wi| {
                    acc += (i64::from(cur[xi]) - za) * (i64::from(layer.weights[wi]) - zw);
                });
                let q = layer.requant.apply(acc as i32, layer.relu);
                let out_idx = oc * spec.window_len + t;
                next[out_idx] = if layer.residual {
                    (q + cur[out_idx] - zy).clamp(QMIN, QMAX)
                } else {
                    q
                };
            }
        }
        cur = next.clone();
        layer_outputs.push(next);
    }
    let last_c = spec.head.in_channels;
    let mut pooled = Vec::with_capacity(last_c);
    for c in 0..last_c {
        let base = c * spec.window_len;
        let raw_sum: i32 = cur[base..base + spec.window_len].iter().sum();
        pooled.push(spec.pool.eval_raw_sum(raw_sum, spec.window_len));
    }
    let h_za = i64::from(spec.head.requant.input_zero());
    let h_zw = i64::from(spec.head.requant.weight_zero());
    let mut logits = Vec::with_capacity(spec.head.num_classes);
    for cls in 0..spec.head.num_classes {
        let mut acc = i64::from(spec.head.biases[cls]);
        let row = cls * spec.head.in_channels;
        for (i, &p) in pooled.iter().enumerate() {
            acc += (i64::from(p) - h_za) * (i64::from(spec.head.weights[row + i]) - h_zw);
        }
        logits.push(spec.head.requant.apply(acc as i32));
    }
    let predicted_class = eval_tcn_argmax(&logits)?;
    Ok(TcnReferenceOutput {
        layer_outputs,
        pooled,
        logits,
        predicted_class,
    })
}
