#![doc = "Exact overflow/saturation checks, modular weight reduction, and CSD decomposition."]

use crate::ImportError;
use crate::linear::{LinearLayer, LinearRequant};
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN};
use crate::revnet::RevNet;
use crate::silicon::{SiliconLowering, SiliconOverflow};
use crate::silicon_eval::folded_silicon_layer;

pub(crate) const F32_EXACT_INT_MAX: i128 = 1i128 << 24;

pub(crate) type LayerOffset = (i32, i32, bool);
pub(crate) type BranchOffsets = (Vec<LayerOffset>, Vec<LayerOffset>);

#[doc = "Reduce a constant integer weight modulo `2^width` into its canonical signed representative `[-2^(width-1), 2^(width-1)-1]`."]
pub(crate) fn reduce_mod_signed(wf: i32, width: usize) -> i32 {
    if width >= 32 {
        return wf;
    }
    let mask = (1u32 << width) - 1;
    let low = (wf as u32) & mask;
    if low == 0 {
        return 0;
    }
    let half = 1u32 << (width - 1);
    if low >= half {
        (i64::from(low) - (1i64 << width)) as i32
    } else {
        low as i32
    }
}

#[doc = "Decompose a canonical signed modular weight into minimal Canonical Signed Digit (CSD) `(sign, shift)` terms."]
pub(crate) fn csd_terms(w_mod: i32, width: usize) -> Vec<(i8, u32)> {
    if w_mod == 0 {
        return Vec::new();
    }
    let neg = w_mod < 0;
    let mut mag = u64::from(w_mod.unsigned_abs());
    let mut terms = Vec::new();
    let mut shift = 0u32;
    while mag > 0 && (shift as usize) < width {
        if (mag & 1) == 0 {
            mag >>= 1;
        } else {
            let digit: i8 = if (mag & 3) == 3 {
                mag = (mag + 1) >> 1;
                -1
            } else {
                mag = (mag - 1) >> 1;
                1
            };
            terms.push((if neg { -digit } else { digit }, shift));
        }
        shift += 1;
    }
    terms
}

pub(crate) fn check_fits_exact(
    lo: i128,
    hi: i128,
    width: usize,
    float_path: bool,
    what: &str,
) -> Result<(), ImportError> {
    let min_w = -(1i128 << (width - 1));
    let max_w = (1i128 << (width - 1)) - 1;
    if lo < min_w || hi > max_w {
        let req = (1..=32usize)
            .find(|&w| lo >= -(1i128 << (w - 1)) && hi < (1i128 << (w - 1)))
            .unwrap_or(33);
        return refuse(format!(
            "{what} range [{lo}, {hi}] overflows signed {width}-bit register (requires width >= {req}); pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
        ));
    }
    if float_path && (lo < -F32_EXACT_INT_MAX || hi > F32_EXACT_INT_MAX) {
        return refuse(format!(
            "{what} range [{lo}, {hi}] exceeds IEEE-754 float32 exact-integer ceiling [-{F32_EXACT_INT_MAX}, {F32_EXACT_INT_MAX}] (+/- 2^24); pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
        ));
    }
    Ok(())
}

pub(crate) fn check_bias_fits(val: i32, width: usize, what: &str) -> Result<(), ImportError> {
    if reduce_mod_signed(val, width) != val {
        return check_fits_exact(i128::from(val), i128::from(val), width, false, what);
    }
    Ok(())
}

fn signed_iv((lo, hi): (i128, i128), neg: bool) -> (i128, i128) {
    if neg { (-hi, -lo) } else { (lo, hi) }
}

fn step_shift_term(
    acc: &mut (i128, i128),
    x_iv: (i128, i128),
    neg: bool,
    sh: u32,
    width: usize,
    tag: &str,
) -> Result<(), ImportError> {
    if (sh as usize) >= width {
        return refuse(format!(
            "{tag}: shift << {sh} exceeds signed {width}-bit register in Exact mode"
        ));
    }
    let shifted = (x_iv.0 << sh, x_iv.1 << sh);
    check_fits_exact(shifted.0, shifted.1, width, false, &format!("{tag} shift"))?;
    let term = signed_iv(shifted, neg);
    check_fits_exact(term.0, term.1, width, false, &format!("{tag} term"))?;
    acc.0 += term.0;
    acc.1 += term.1;
    check_fits_exact(acc.0, acc.1, width, false, &format!("{tag} partial sum"))
}

pub(crate) struct AffineTrace {
    pub(crate) sem_ranges: Vec<(i128, i128)>,
    pub(crate) dst_ranges: Vec<(i128, i128)>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn trace_affine_exact(
    l: &LinearLayer,
    eff_za: i32,
    bias_add: i32,
    reg_in: &[(i128, i128)],
    onnx_in: &[(i128, i128)],
    dst_init: &[(i128, i128)],
    width: usize,
    lowering: SiliconLowering,
    float_path: bool,
    tag: &str,
) -> Result<AffineTrace, ImportError> {
    let (wf, bf) = folded_silicon_layer(l, eff_za, 0)?;
    let mut sem_ranges = Vec::with_capacity(l.n);
    let mut dst_ranges = Vec::with_capacity(l.n);
    let za = i128::from(l.za);
    let zw = i128::from(l.zw);
    for j in 0..l.n {
        let bf_sum = i64::from(bf[j]) + i64::from(bias_add);
        let bf_eff = i32::try_from(bf_sum).map_err(|_| ImportError::Range {
            layer: 0,
            lo: bf_sum,
            hi: bf_sum,
        })?;
        check_bias_fits(bf_eff, width, &format!("{tag}[{j}] folded bias"))?;
        let mut acc = (
            dst_init[j].0 + i128::from(bf_eff),
            dst_init[j].1 + i128::from(bf_eff),
        );
        check_fits_exact(
            acc.0,
            acc.1,
            width,
            false,
            &format!("{tag}[{j}] after folded bias"),
        )?;
        let row = j * l.k;
        for round in 0..l.k {
            let i = (j + round) % l.k;
            let w = wf[row + i];
            if w == 0 {
                continue;
            }
            if reduce_mod_signed(w, width) != w {
                return check_fits_exact(
                    i128::from(w),
                    i128::from(w),
                    width,
                    false,
                    &format!("{tag}[{j},{i}] weight"),
                )
                .map(|_| unreachable!());
            }
            let x_iv = reg_in[i];
            let abs = w.unsigned_abs();
            let tap_tag = format!("{tag}[{j},{i}]");
            if abs == 1 {
                let term = signed_iv(x_iv, w < 0);
                check_fits_exact(term.0, term.1, width, false, &format!("{tap_tag} term"))?;
                acc.0 += term.0;
                acc.1 += term.1;
                check_fits_exact(
                    acc.0,
                    acc.1,
                    width,
                    false,
                    &format!("{tap_tag} partial sum"),
                )?;
            } else if abs.is_power_of_two() {
                step_shift_term(&mut acc, x_iv, w < 0, abs.trailing_zeros(), width, &tap_tag)?;
            } else {
                match lowering {
                    SiliconLowering::Csd => {
                        for (ci, (sign, sh)) in csd_terms(w, width).into_iter().enumerate() {
                            step_shift_term(
                                &mut acc,
                                x_iv,
                                sign < 0,
                                sh,
                                width,
                                &format!("{tap_tag}.csd{ci}"),
                            )?;
                        }
                    }
                    SiliconLowering::GeneralMul => {
                        if width < 32 && u64::from(abs) >= (1u64 << width) {
                            return refuse(format!(
                                "{tap_tag} multiplier {abs} overflows {width}-bit register in Exact mode"
                            ));
                        }
                        let prod = (x_iv.0 * i128::from(abs), x_iv.1 * i128::from(abs));
                        check_fits_exact(prod.0, prod.1, width, false, &format!("{tap_tag} mul"))?;
                        let term = signed_iv(prod, w < 0);
                        check_fits_exact(term.0, term.1, width, false, &format!("{tap_tag} term"))?;
                        acc.0 += term.0;
                        acc.1 += term.1;
                        check_fits_exact(
                            acc.0,
                            acc.1,
                            width,
                            false,
                            &format!("{tap_tag} partial sum"),
                        )?;
                    }
                }
            }
        }
        let mut sem_lo = i128::from(l.bias[j]);
        let mut sem_hi = i128::from(l.bias[j]);
        if float_path {
            check_fits_exact(sem_lo, sem_hi, 32, true, &format!("{tag}[{j}] bias"))?;
        }
        for (i, &(ox_lo, ox_hi)) in onnx_in.iter().enumerate() {
            let w = i128::from(l.w[row + i]) - zw;
            let a = (ox_lo - za) * w;
            let b = (ox_hi - za) * w;
            let (p_lo, p_hi) = (a.min(b), a.max(b));
            if float_path {
                check_fits_exact(p_lo, p_hi, 32, true, &format!("{tag}[{j},{i}] f32 prod"))?;
            }
            sem_lo += p_lo;
            sem_hi += p_hi;
            if float_path {
                check_fits_exact(sem_lo, sem_hi, 32, true, &format!("{tag}[{j},{i}] f32 sum"))?;
            }
        }
        sem_ranges.push((sem_lo, sem_hi));
        dst_ranges.push(acc);
    }
    Ok(AffineTrace {
        sem_ranges,
        dst_ranges,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_chain_overflow(
    layers: &[LinearLayer],
    offsets: &[LayerOffset],
    width: usize,
    in_range: (i32, i32),
    dst_init: Option<(i32, i32)>,
    lowering: SiliconLowering,
    overflow: SiliconOverflow,
    float_path: bool,
    base_layer_idx: usize,
) -> Result<(i32, i32), ImportError> {
    if overflow == SiliconOverflow::ModularWrap {
        return Ok((QMIN, QMAX));
    }
    let iv = (i128::from(in_range.0), i128::from(in_range.1));
    check_fits_exact(iv.0, iv.1, width, float_path, "chain input")?;
    let mut reg_ranges = vec![iv; layers[0].k];
    let mut onnx_ranges = vec![iv; layers[0].k];
    let last = layers.len() - 1;
    for (local_idx, (l, &(eff_za, eff_zy, relu))) in layers.iter().zip(offsets).enumerate() {
        let layer_idx = base_layer_idx + local_idx;
        let tag = format!("layer {layer_idx}");
        let is_last = local_idx == last;
        let layer_dst = if is_last && let Some((dlo, dhi)) = dst_init {
            vec![(i128::from(dlo), i128::from(dhi)); l.n]
        } else {
            vec![(0i128, 0i128); l.n]
        };
        let trace_dst = if relu {
            vec![(0i128, 0i128); l.n]
        } else {
            layer_dst.clone()
        };
        let tr = trace_affine_exact(
            l,
            eff_za,
            if relu { 0 } else { eff_zy },
            &reg_ranges,
            &onnx_ranges,
            &trace_dst,
            width,
            lowering,
            float_path,
            &tag,
        )?;
        let mut next_reg = Vec::with_capacity(l.n);
        let mut next_onnx = Vec::with_capacity(l.n);
        for j in 0..l.n {
            let (acc_lo, acc_hi) = tr.sem_ranges[j];
            check_fits_exact(
                acc_lo,
                acc_hi,
                width,
                float_path,
                &format!("{tag}[{j}] acc"),
            )?;
            let (post_lo, post_hi) = if relu {
                (acc_lo.max(0), acc_hi.max(0))
            } else {
                (acc_lo, acc_hi)
            };
            if relu {
                let d_relu = (layer_dst[j].0 + post_lo, layer_dst[j].1 + post_hi);
                check_fits_exact(
                    d_relu.0,
                    d_relu.1,
                    width,
                    false,
                    &format!("{tag}[{j}] after ReLU"),
                )?;
                check_bias_fits(eff_zy, width, &format!("{tag}[{j}] output zero point"))?;
                let d_out = (d_relu.0 + i128::from(eff_zy), d_relu.1 + i128::from(eff_zy));
                check_fits_exact(
                    d_out.0,
                    d_out.1,
                    width,
                    false,
                    &format!("{tag}[{j}] output"),
                )?;
                next_reg.push(d_out);
            } else {
                next_reg.push(tr.dst_ranges[j]);
            }
            let q_lo = post_lo + i128::from(l.zy);
            let q_hi = post_hi + i128::from(l.zy);
            if float_path {
                check_fits_exact(q_lo, q_hi, 32, true, &format!("{tag}[{j}] f32 output"))?;
            }
            check_fits_exact(
                post_lo + i128::from(eff_zy),
                post_hi + i128::from(eff_zy),
                width,
                false,
                &format!("{tag}[{j}] output"),
            )?;
            if !matches!(l.requant, LinearRequant::Exact)
                && (q_lo < i128::from(QMIN) || q_hi > i128::from(QMAX))
            {
                return refuse(format!(
                    "{tag} quantized output range [{q_lo}, {q_hi}] saturates ONNX int8 [{QMIN}, {QMAX}]; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
                ));
            }
            next_onnx.push((q_lo, q_hi));
        }
        reg_ranges = next_reg;
        onnx_ranges = next_onnx;
    }
    let out_lo = onnx_ranges.iter().map(|r| r.0).min().unwrap_or(0);
    let out_hi = onnx_ranges.iter().map(|r| r.1).max().unwrap_or(0);
    let lo_i32 = i32::try_from(out_lo).map_err(|_| ImportError::Range {
        layer: base_layer_idx + last,
        lo: out_lo as i64,
        hi: out_hi as i64,
    })?;
    let hi_i32 = i32::try_from(out_hi).map_err(|_| ImportError::Range {
        layer: base_layer_idx + last,
        lo: out_lo as i64,
        hi: out_hi as i64,
    })?;
    Ok((lo_i32, hi_i32))
}

pub(crate) fn check_revnet_overflow(
    net: &RevNet,
    branch_offsets: &[BranchOffsets],
    width: usize,
    in_range: (i32, i32),
    lowering: SiliconLowering,
    overflow: SiliconOverflow,
) -> Result<(), ImportError> {
    if overflow == SiliconOverflow::ModularWrap {
        return Ok(());
    }
    let mut s1_range = in_range;
    let mut s2_range = in_range;
    let mut base_idx = 0usize;
    for (bi, (blk, (f_off, g_off))) in net.blocks.iter().zip(branch_offsets).enumerate() {
        let (df_lo, df_hi) = check_chain_overflow(
            &blk.f.layers,
            f_off,
            width,
            s2_range,
            Some(s1_range),
            lowering,
            overflow,
            true,
            base_idx,
        )?;
        base_idx += blk.f.layers.len();
        let next_s1_lo = i128::from(s1_range.0) + i128::from(df_lo);
        let next_s1_hi = i128::from(s1_range.1) + i128::from(df_hi);
        if next_s1_lo < i128::from(QMIN) || next_s1_hi > i128::from(QMAX) {
            return refuse(format!(
                "RevNet block {bi} stream s1 range [{next_s1_lo}, {next_s1_hi}] exceeds ONNX int8 [{QMIN}, {QMAX}] after residual addition; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        check_fits_exact(
            next_s1_lo,
            next_s1_hi,
            width,
            true,
            &format!("RevNet block {bi} stream s1"),
        )?;
        s1_range = (next_s1_lo as i32, next_s1_hi as i32);

        let (dg_lo, dg_hi) = check_chain_overflow(
            &blk.g.layers,
            g_off,
            width,
            s1_range,
            Some(s2_range),
            lowering,
            overflow,
            true,
            base_idx,
        )?;
        base_idx += blk.g.layers.len();
        let next_s2_lo = i128::from(s2_range.0) + i128::from(dg_lo);
        let next_s2_hi = i128::from(s2_range.1) + i128::from(dg_hi);
        if next_s2_lo < i128::from(QMIN) || next_s2_hi > i128::from(QMAX) {
            return refuse(format!(
                "RevNet block {bi} stream s2 range [{next_s2_lo}, {next_s2_hi}] exceeds ONNX int8 [{QMIN}, {QMAX}] after residual addition; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        check_fits_exact(
            next_s2_lo,
            next_s2_hi,
            width,
            true,
            &format!("RevNet block {bi} stream s2"),
        )?;
        s2_range = (next_s2_lo as i32, next_s2_hi as i32);
    }
    Ok(())
}
