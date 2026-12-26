//! Fail-closed structural, causal, quantization, DoS, and accumulator-range
//! validation for [`TcnStreamSpec`].

use super::{
    MAX_TCN_CHANNELS, MAX_TCN_CLASSES, MAX_TCN_DILATION, MAX_TCN_KERNEL, MAX_TCN_LAYERS,
    MAX_TCN_RECEPTIVE_FIELD, MAX_TCN_STORE_WORDS, MAX_TCN_TOTAL_MACS, MAX_TCN_WINDOW, TcnError,
    TcnGeometry, TcnHead, TcnLayer, TcnRequant, TcnStreamSpec, ceil_log2,
};
use crate::graph::QParams;
use crate::requant::{QMAX, QMIN};
use std::collections::HashSet;

impl TcnLayer {
    /// Compute exact reachable `i32` accumulator bounds and verify folded bias range.
    pub(crate) fn acc_range(
        &self,
        window_len: usize,
        layer_idx: usize,
    ) -> Result<(i32, i32), TcnError> {
        let stage = format!("tcn layer {layer_idx}");
        let overflow = || TcnError::AccumulatorOverflow {
            stage: stage.clone(),
            lo: i64::MIN,
            hi: i64::MAX,
        };
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        let za = i64::from(self.requant.input_zero());
        let zw = i64::from(self.requant.weight_zero());
        let qmin_za = i64::from(QMIN) - za;
        let qmax_za = i64::from(QMAX) - za;
        for oc in 0..self.out_channels {
            for t in 0..window_len {
                let mut a = i64::from(self.biases[oc]);
                let mut b = a;
                let mut fold = a;
                let mut failed = false;
                self.for_each_causal_tap(window_len, oc, t, |_, wi| {
                    if failed {
                        return;
                    }
                    let w = i64::from(self.weights[wi]) - zw;
                    let (p, q) = (qmin_za * w, qmax_za * w);
                    match (
                        a.checked_add(p.min(q)),
                        b.checked_add(p.max(q)),
                        za.checked_mul(w).and_then(|z| fold.checked_sub(z)),
                    ) {
                        (Some(na), Some(nb), Some(nf)) => {
                            a = na;
                            b = nb;
                            fold = nf;
                        }
                        _ => failed = true,
                    }
                });
                if failed {
                    return Err(overflow());
                }
                if i32::try_from(fold).is_err() {
                    return Err(TcnError::AccumulatorOverflow {
                        stage,
                        lo: fold,
                        hi: fold,
                    });
                }
                lo = lo.min(a);
                hi = hi.max(b);
            }
        }
        match (i32::try_from(lo), i32::try_from(hi)) {
            (Ok(lo), Ok(hi)) if hi < i32::MAX => Ok((lo, hi)),
            _ => Err(TcnError::AccumulatorOverflow { stage, lo, hi }),
        }
    }
}

impl TcnHead {
    /// Compute exact reachable `i32` accumulator bounds and verify folded bias range.
    pub(crate) fn acc_range(&self) -> Result<(i32, i32), TcnError> {
        let stage = "tcn head".to_string();
        let overflow = || TcnError::AccumulatorOverflow {
            stage: stage.clone(),
            lo: i64::MIN,
            hi: i64::MAX,
        };
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        let za = i64::from(self.requant.input_zero());
        let zw = i64::from(self.requant.weight_zero());
        let qmin_za = i64::from(QMIN) - za;
        let qmax_za = i64::from(QMAX) - za;
        for c in 0..self.num_classes {
            let mut a = i64::from(self.biases[c]);
            let mut b = a;
            let mut fold = a;
            let row = c * self.in_channels;
            for i in 0..self.in_channels {
                let w = i64::from(self.weights[row + i]) - zw;
                let (p, q) = (qmin_za * w, qmax_za * w);
                a = a.checked_add(p.min(q)).ok_or_else(overflow)?;
                b = b.checked_add(p.max(q)).ok_or_else(overflow)?;
                let z_term = za.checked_mul(w).ok_or_else(overflow)?;
                fold = fold.checked_sub(z_term).ok_or_else(overflow)?;
            }
            if i32::try_from(fold).is_err() {
                return Err(TcnError::AccumulatorOverflow {
                    stage,
                    lo: fold,
                    hi: fold,
                });
            }
            lo = lo.min(a);
            hi = hi.max(b);
        }
        match (i32::try_from(lo), i32::try_from(hi)) {
            (Ok(lo), Ok(hi)) if hi < i32::MAX => Ok((lo, hi)),
            _ => Err(TcnError::AccumulatorOverflow { stage, lo, hi }),
        }
    }
}

fn check_dim(field: &'static str, value: usize, min: usize, max: usize) -> Result<(), TcnError> {
    if !(min..=max).contains(&value) {
        return Err(TcnError::InvalidDimension {
            field,
            value,
            min,
            max,
        });
    }
    Ok(())
}

fn check_stage_link(
    prev_qp: Option<QParams>,
    prev_zero: Option<i32>,
    next_qp: Option<QParams>,
    next_zero: i32,
    context: &str,
) -> Result<(), TcnError> {
    if let (Some(p), Some(n)) = (prev_qp, next_qp) {
        if p != n {
            return Err(TcnError::InvalidQParams {
                context: context.to_string(),
                why: "input quantization parameters differ from previous stage",
            });
        }
    } else if let Some(pz) = prev_zero
        && pz != next_zero
    {
        return Err(TcnError::InvalidQParams {
            context: context.to_string(),
            why: "input zero point differs from previous stage",
        });
    }
    Ok(())
}

fn validate_layer(
    layer: &TcnLayer,
    idx: usize,
    window_len: usize,
    cur_channels: usize,
    prev_qp: Option<QParams>,
    prev_zero: Option<i32>,
) -> Result<(usize, usize), TcnError> {
    if layer.in_channels != cur_channels {
        return Err(TcnError::ShapeMismatch {
            context: "layer in_channels",
            expected: cur_channels,
            actual: layer.in_channels,
        });
    }
    check_dim("out_channels", layer.out_channels, 1, MAX_TCN_CHANNELS)?;
    check_dim("kernel_size", layer.kernel_size, 1, MAX_TCN_KERNEL)?;
    if layer.dilation == 0 {
        return Err(TcnError::InvalidDilation {
            layer: idx,
            dilation: layer.dilation,
            why: "dilation must be positive",
        });
    }
    if !layer.dilation.is_power_of_two() {
        return Err(TcnError::InvalidDilation {
            layer: idx,
            dilation: layer.dilation,
            why: "dilation must be a power of two",
        });
    }
    if layer.dilation > MAX_TCN_DILATION {
        return Err(TcnError::InvalidDilation {
            layer: idx,
            dilation: layer.dilation,
            why: "dilation exceeds maximum cap",
        });
    }
    let expected_left = (layer.kernel_size - 1).checked_mul(layer.dilation).ok_or(
        TcnError::ReceptiveFieldOverflow {
            receptive_field: usize::MAX,
            limit: MAX_TCN_RECEPTIVE_FIELD,
        },
    )?;
    if layer.pad_left != expected_left || layer.pad_right != 0 {
        return Err(TcnError::NonCausalPadding {
            layer: idx,
            pad_left: layer.pad_left,
            pad_right: layer.pad_right,
            expected_left,
        });
    }
    let expected_w = layer
        .out_channels
        .checked_mul(layer.in_channels)
        .and_then(|v| v.checked_mul(layer.kernel_size))
        .ok_or(TcnError::LimitExceeded {
            what: "layer weights",
            actual: usize::MAX,
            limit: MAX_TCN_TOTAL_MACS,
        })?;
    if layer.weights.len() != expected_w {
        return Err(TcnError::ShapeMismatch {
            context: "layer weights",
            expected: expected_w,
            actual: layer.weights.len(),
        });
    }
    if layer.biases.len() != layer.out_channels {
        return Err(TcnError::ShapeMismatch {
            context: "layer biases",
            expected: layer.out_channels,
            actual: layer.biases.len(),
        });
    }
    let ctx = format!("layer {idx}");
    layer.requant.validate(&ctx)?;
    check_stage_link(
        prev_qp,
        prev_zero,
        layer.requant.input_qparams(),
        layer.requant.input_zero(),
        &ctx,
    )?;
    if layer.residual {
        if layer.in_channels != layer.out_channels {
            return Err(TcnError::IncompatibleResidual {
                layer: idx,
                why: "residual skip requires in_channels == out_channels",
            });
        }
        match layer.requant {
            TcnRequant::StepTable { input, output, .. } if input != output => {
                return Err(TcnError::IncompatibleResidual {
                    layer: idx,
                    why: "residual skip requires matching input and output QParams",
                });
            }
            TcnRequant::Shift {
                input_zero,
                output_zero,
                ..
            } if input_zero != output_zero => {
                return Err(TcnError::IncompatibleResidual {
                    layer: idx,
                    why: "residual skip requires matching input and output zero points",
                });
            }
            _ => {}
        }
    }
    layer.acc_range(window_len, idx)?;
    let mut layer_macs = 0usize;
    for oc in 0..layer.out_channels {
        for t in 0..window_len {
            layer.for_each_causal_tap(window_len, oc, t, |_, _| {
                layer_macs += 1;
            });
        }
    }
    Ok((expected_left, layer_macs))
}

impl TcnStreamSpec {
    /// Fail-closed validation of dimensions, causality, quantization, labels, DoS caps,
    /// and worst-case `i32` accumulator bounds.
    pub fn validate(&self) -> Result<TcnGeometry, TcnError> {
        if self.name.trim().is_empty() {
            return Err(TcnError::InvalidLabels {
                why: "model name must not be empty",
            });
        }
        check_dim("window_len", self.window_len, 1, MAX_TCN_WINDOW)?;
        check_dim("in_channels", self.in_channels, 1, MAX_TCN_CHANNELS)?;
        check_dim("layers", self.layers.len(), 1, MAX_TCN_LAYERS)?;
        check_dim("num_classes", self.class_labels.len(), 2, MAX_TCN_CLASSES)?;
        let mut seen = HashSet::with_capacity(self.class_labels.len());
        for label in &self.class_labels {
            if label.trim().is_empty() {
                return Err(TcnError::InvalidLabels {
                    why: "class label must not be empty",
                });
            }
            if !seen.insert(label.as_str()) {
                return Err(TcnError::InvalidLabels {
                    why: "duplicate class label",
                });
            }
        }
        let mut cur_channels = self.in_channels;
        let mut prev_qp = None;
        let mut prev_zero = None;
        let mut receptive_field = 1usize;
        let mut macs_per_step = 0usize;
        let mut hidden_cells = 0usize;
        for (idx, layer) in self.layers.iter().enumerate() {
            let (rf_delta, layer_macs) = validate_layer(
                layer,
                idx,
                self.window_len,
                cur_channels,
                prev_qp,
                prev_zero,
            )?;
            receptive_field = receptive_field
                .checked_add(rf_delta)
                .filter(|&rf| rf <= MAX_TCN_RECEPTIVE_FIELD)
                .ok_or(TcnError::ReceptiveFieldOverflow {
                    receptive_field: receptive_field.saturating_add(rf_delta),
                    limit: MAX_TCN_RECEPTIVE_FIELD,
                })?;
            macs_per_step = macs_per_step
                .checked_add(layer_macs)
                .filter(|&m| m <= MAX_TCN_TOTAL_MACS)
                .ok_or(TcnError::LimitExceeded {
                    what: "total MACs",
                    actual: macs_per_step.saturating_add(layer_macs),
                    limit: MAX_TCN_TOTAL_MACS,
                })?;
            hidden_cells = hidden_cells
                .checked_add(layer.out_channels * self.window_len)
                .ok_or(TcnError::LimitExceeded {
                    what: "store words",
                    actual: usize::MAX,
                    limit: MAX_TCN_STORE_WORDS,
                })?;
            cur_channels = layer.out_channels;
            prev_qp = layer.requant.output_qparams();
            prev_zero = Some(layer.requant.output_zero());
        }
        self.pool.validate(self.window_len)?;
        check_stage_link(
            prev_qp,
            prev_zero,
            self.pool.input_qparams(),
            self.pool.input_zero(),
            "pool",
        )?;
        if self.head.in_channels != cur_channels {
            return Err(TcnError::ShapeMismatch {
                context: "head in_channels",
                expected: cur_channels,
                actual: self.head.in_channels,
            });
        }
        if self.head.num_classes != self.class_labels.len() {
            return Err(TcnError::ShapeMismatch {
                context: "head num_classes",
                expected: self.class_labels.len(),
                actual: self.head.num_classes,
            });
        }
        let head_w = self.head.num_classes * self.head.in_channels;
        if self.head.weights.len() != head_w {
            return Err(TcnError::ShapeMismatch {
                context: "head weights",
                expected: head_w,
                actual: self.head.weights.len(),
            });
        }
        if self.head.biases.len() != self.head.num_classes {
            return Err(TcnError::ShapeMismatch {
                context: "head biases",
                expected: self.head.num_classes,
                actual: self.head.biases.len(),
            });
        }
        self.head.requant.validate("head")?;
        check_stage_link(
            self.pool.output_qparams(),
            Some(self.pool.output_zero()),
            self.head.requant.input_qparams(),
            self.head.requant.input_zero(),
            "head",
        )?;
        self.head.acc_range()?;
        macs_per_step = macs_per_step
            .checked_add(head_w)
            .filter(|&m| m <= MAX_TCN_TOTAL_MACS)
            .ok_or(TcnError::LimitExceeded {
                what: "total MACs",
                actual: macs_per_step.saturating_add(head_w),
                limit: MAX_TCN_TOTAL_MACS,
            })?;
        let naive_activation_cells = hidden_cells + cur_channels + self.head.num_classes;
        let scratch_scalars = 3usize;
        let store_words =
            self.in_channels * self.window_len + naive_activation_cells + 1 + scratch_scalars;
        if store_words > MAX_TCN_STORE_WORDS {
            return Err(TcnError::LimitExceeded {
                what: "store words",
                actual: store_words,
                limit: MAX_TCN_STORE_WORDS,
            });
        }
        Ok(TcnGeometry {
            receptive_field,
            macs_per_step,
            naive_activation_cells,
            reversible_peak_scratch_cells: naive_activation_cells + scratch_scalars,
            store_words,
            input_horizon_bits: (self.in_channels as u64) * 8,
            output_horizon_bits: ceil_log2(self.class_labels.len()),
        })
    }
}
