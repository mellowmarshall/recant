#![doc = "Strict Exact-mode interval range prover for pure-register ReLU self-attention and reversible Transformer blocks."]

use crate::ImportError;
use crate::linear::{LinearLayer, LinearRequant};
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN};
use crate::silicon::{SiliconLowering, SiliconOverflow};
use crate::silicon_attn::{SiliconRevAttention, SiliconRevTransformer};
use crate::silicon_check::{
    LayerOffset, check_bias_fits, check_chain_overflow, check_fits_exact, trace_affine_exact,
};

fn check_fits_i8(lo: i128, hi: i128, width: usize, what: &str) -> Result<(), ImportError> {
    if lo < i128::from(QMIN) || hi > i128::from(QMAX) {
        return refuse(format!(
            "{what} quantized output range [{lo}, {hi}] saturates ONNX int8 [{QMIN}, {QMAX}]; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
        ));
    }
    Ok(())
}

fn prod_interval((a_lo, a_hi): (i128, i128), (b_lo, b_hi): (i128, i128)) -> (i128, i128) {
    let p0 = a_lo * b_lo;
    let p1 = a_lo * b_hi;
    let p2 = a_hi * b_lo;
    let p3 = a_hi * b_hi;
    (p0.min(p1).min(p2).min(p3), p0.max(p1).max(p2).max(p3))
}

#[allow(clippy::too_many_arguments)]
fn check_proj_exact(
    l: &LinearLayer,
    in_ranges: &[(i128, i128)],
    width: usize,
    lowering: SiliconLowering,
    float_path: bool,
    tag: &str,
) -> Result<Vec<(i128, i128)>, ImportError> {
    let zero_dst = vec![(0i128, 0i128); l.n];
    let tr = trace_affine_exact(
        l, l.za, 0, in_ranges, in_ranges, &zero_dst, width, lowering, float_path, tag,
    )?;
    for (j, &(lo, hi)) in tr.sem_ranges.iter().enumerate() {
        check_fits_exact(
            lo,
            hi,
            width,
            float_path,
            &format!("{tag}[{j}] accumulator"),
        )?;
        let q_lo = lo + i128::from(l.zy);
        let q_hi = hi + i128::from(l.zy);
        if !matches!(l.requant, LinearRequant::Exact) {
            check_fits_i8(q_lo, q_hi, width, &format!("{tag}[{j}]"))?;
        }
    }
    Ok(tr.sem_ranges)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_rev_attention_overflow(
    attn: &SiliconRevAttention,
    width: usize,
    in_range: (i32, i32),
    dst_init: Option<(i32, i32)>,
    lowering: SiliconLowering,
    overflow: SiliconOverflow,
    tag: &str,
) -> Result<(i32, i32), ImportError> {
    if overflow == SiliconOverflow::ModularWrap {
        return Ok((QMIN, QMAX));
    }
    if attn.uses_float_path && !attn.float_scales_exact_pow2 {
        return refuse(format!(
            "{tag}: non-power-of-two or non-normal float32 scale cannot be proved exact under SiliconOverflow::Exact; use exact normal positive power-of-two scales or pass --modular-wrap"
        ));
    }
    if attn.score_shift > 0 && !attn.score_shift_exact_floor {
        return refuse(format!(
            "{tag}: score_shift={} without Floor/integer Div rounds to nearest-even in ONNX instead of exact >>{}; add Floor for Exact parity or pass --modular-wrap",
            attn.score_shift, attn.score_shift
        ));
    }
    if attn.ctx_shift > 0 && !attn.ctx_shift_exact_floor {
        return refuse(format!(
            "{tag}: ctx_shift={} without Floor rounds to nearest-even in ONNX instead of exact arithmetic >>{}; add Floor for Exact parity or pass --modular-wrap",
            attn.ctx_shift, attn.ctx_shift
        ));
    }
    if attn.out_shift > 0 && !attn.out_shift_exact_floor {
        return refuse(format!(
            "{tag}: out_shift={} without Floor rounds to nearest-even in ONNX instead of exact arithmetic >>{}; add Floor for Exact parity or pass --modular-wrap",
            attn.out_shift, attn.out_shift
        ));
    }
    if usize::from(attn.score_shift) >= width
        || usize::from(attn.ctx_shift) >= width
        || usize::from(attn.out_shift) >= width
    {
        return refuse(format!(
            "{tag}: shift exceeds register width {width} in Exact mode"
        ));
    }
    let fp = attn.uses_float_path;
    let in_iv = (i128::from(in_range.0), i128::from(in_range.1));
    check_fits_exact(in_iv.0, in_iv.1, width, fp, &format!("{tag} input"))?;
    let in_ranges = vec![in_iv; attn.d_in];
    let q_ranges = check_proj_exact(
        &attn.wq,
        &in_ranges,
        width,
        lowering,
        fp,
        &format!("{tag}.Q"),
    )?;
    let k_ranges = check_proj_exact(
        &attn.wk,
        &in_ranges,
        width,
        lowering,
        fp,
        &format!("{tag}.K"),
    )?;
    let v_ranges = check_proj_exact(
        &attn.wv,
        &in_ranges,
        width,
        lowering,
        fp,
        &format!("{tag}.V"),
    )?;

    let dst_iv = dst_init.map_or((0i128, 0i128), |(lo, hi)| (i128::from(lo), i128::from(hi)));
    let (s, h) = (attn.seq_len, attn.num_heads);
    let (dk, dv) = (attn.d_qk / h, attn.d_v / h);
    let mut ctx_centered_lo = vec![i128::MAX; attn.d_v];
    let mut ctx_centered_hi = vec![i128::MIN; attn.d_v];
    let mut ctx_out_lo = vec![i128::MAX; attn.d_v];
    let mut ctx_out_hi = vec![i128::MIN; attn.d_v];
    let direct_to_dst = attn.wo.is_none() && attn.ctx_shift == 0;

    for head in 0..h {
        let qk_off = head * dk;
        let v_off = head * dv;
        let mut s_lo = 0i128;
        let mut s_hi = 0i128;
        for u in 0..dk {
            let (p_lo, p_hi) = prod_interval(q_ranges[qk_off + u], k_ranges[qk_off + u]);
            check_fits_exact(
                p_lo,
                p_hi,
                width,
                fp,
                &format!("{tag}.head{head}.qk_prod[{u}]"),
            )?;
            s_lo += p_lo;
            s_hi += p_hi;
            check_fits_exact(
                s_lo,
                s_hi,
                width,
                fp,
                &format!("{tag}.head{head}.qk_sum[{u}]"),
            )?;
        }
        if attn.scores_quantized_i8 {
            check_fits_i8(s_lo, s_hi, width, &format!("{tag}.head{head}.score"))?;
        }
        let r_lo = s_lo.max(0);
        let r_hi = s_hi.max(0);
        let a_lo = r_lo >> attn.score_shift;
        let a_hi = r_hi >> attn.score_shift;
        check_fits_exact(
            a_lo,
            a_hi,
            width,
            fp,
            &format!("{tag}.head{head}.attn_weight"),
        )?;
        if let Some(za) = attn.score_quant_zp {
            check_fits_i8(
                a_lo + i128::from(za),
                a_hi + i128::from(za),
                width,
                &format!("{tag}.head{head}.attn_weight"),
            )?;
        }
        for i in 0..s {
            let j_count = if attn.causal { i + 1 } else { s };
            for c in 0..dv {
                let vc = v_ranges[v_off + c];
                let (p_lo, p_hi) = prod_interval((a_lo, a_hi), vc);
                check_fits_exact(
                    p_lo,
                    p_hi,
                    width,
                    fp,
                    &format!("{tag}.head{head}.av_prod[t{i},c{c}]"),
                )?;
                let mut acc_lo = 0i128;
                let mut acc_hi = 0i128;
                let mut hw_lo = if direct_to_dst { dst_iv.0 } else { 0i128 };
                let mut hw_hi = if direct_to_dst { dst_iv.1 } else { 0i128 };
                for step in 0..j_count {
                    acc_lo += p_lo;
                    acc_hi += p_hi;
                    check_fits_exact(
                        acc_lo,
                        acc_hi,
                        width,
                        fp,
                        &format!("{tag}.head{head}.av_sum[t{i},j{step},c{c}]"),
                    )?;
                    hw_lo += p_lo;
                    hw_hi += p_hi;
                    check_fits_exact(
                        hw_lo,
                        hw_hi,
                        width,
                        false,
                        &format!("{tag}.head{head}.av_dst[t{i},j{step},c{c}]"),
                    )?;
                }
                let sh_lo = acc_lo >> attn.ctx_shift;
                let sh_hi = acc_hi >> attn.ctx_shift;
                check_fits_exact(
                    sh_lo,
                    sh_hi,
                    width,
                    fp,
                    &format!("{tag}.head{head}.ctx[t{i},c{c}]"),
                )?;
                if attn.wo.is_none() {
                    let post_add = if direct_to_dst {
                        (hw_lo, hw_hi)
                    } else {
                        (dst_iv.0 + sh_lo, dst_iv.1 + sh_hi)
                    };
                    check_fits_exact(
                        post_add.0,
                        post_add.1,
                        width,
                        false,
                        &format!("{tag}.head{head}.ctx_dst[t{i},c{c}]"),
                    )?;
                    check_bias_fits(attn.ctx_zp, width, &format!("{tag}.ctx_zp"))?;
                    check_fits_exact(
                        post_add.0 + i128::from(attn.ctx_zp),
                        post_add.1 + i128::from(attn.ctx_zp),
                        width,
                        false,
                        &format!("{tag}.head{head}.ctx_dst_zp[t{i},c{c}]"),
                    )?;
                }
                let q_lo = sh_lo + i128::from(attn.ctx_zp);
                let q_hi = sh_hi + i128::from(attn.ctx_zp);
                check_fits_exact(
                    q_lo,
                    q_hi,
                    width,
                    fp,
                    &format!("{tag}.head{head}.ctx_out[t{i},c{c}]"),
                )?;
                if attn.ctx_quantized {
                    check_fits_i8(q_lo, q_hi, width, &format!("{tag}.head{head}.ctx"))?;
                }
                ctx_centered_lo[v_off + c] = ctx_centered_lo[v_off + c].min(sh_lo);
                ctx_centered_hi[v_off + c] = ctx_centered_hi[v_off + c].max(sh_hi);
                ctx_out_lo[v_off + c] = ctx_out_lo[v_off + c].min(q_lo);
                ctx_out_hi[v_off + c] = ctx_out_hi[v_off + c].max(q_hi);
            }
        }
    }

    let (out_lo, out_hi) = match &attn.wo {
        None => {
            let lo = ctx_out_lo.into_iter().min().unwrap_or(0);
            let hi = ctx_out_hi.into_iter().max().unwrap_or(0);
            (lo, hi)
        }
        Some(wo) => {
            let reg_in: Vec<(i128, i128)> =
                ctx_centered_lo.into_iter().zip(ctx_centered_hi).collect();
            let onnx_in: Vec<(i128, i128)> = ctx_out_lo.into_iter().zip(ctx_out_hi).collect();
            let wo_dst = if attn.out_shift == 0 {
                vec![dst_iv; wo.n]
            } else {
                vec![(0i128, 0i128); wo.n]
            };
            let tr = trace_affine_exact(
                wo,
                0,
                if attn.out_shift == 0 { wo.zy } else { 0 },
                &reg_in,
                &onnx_in,
                &wo_dst,
                width,
                lowering,
                fp,
                &format!("{tag}.Wo"),
            )?;
            let mut o_lo = i128::MAX;
            let mut o_hi = i128::MIN;
            for (j, &(acc_lo, acc_hi)) in tr.sem_ranges.iter().enumerate() {
                check_fits_exact(acc_lo, acc_hi, width, fp, &format!("{tag}.Wo[{j}] acc"))?;
                let sh_lo = acc_lo >> attn.out_shift;
                let sh_hi = acc_hi >> attn.out_shift;
                if attn.out_shift > 0 {
                    let post_add = (dst_iv.0 + sh_lo, dst_iv.1 + sh_hi);
                    check_fits_exact(
                        post_add.0,
                        post_add.1,
                        width,
                        false,
                        &format!("{tag}.Wo[{j}] dst"),
                    )?;
                    check_bias_fits(wo.zy, width, &format!("{tag}.Wo.zy"))?;
                    check_fits_exact(
                        post_add.0 + i128::from(wo.zy),
                        post_add.1 + i128::from(wo.zy),
                        width,
                        false,
                        &format!("{tag}.Wo[{j}] dst_zp"),
                    )?;
                }
                let q_lo = sh_lo + i128::from(wo.zy);
                let q_hi = sh_hi + i128::from(wo.zy);
                check_fits_exact(q_lo, q_hi, width, fp, &format!("{tag}.Wo[{j}] output"))?;
                if !matches!(wo.requant, LinearRequant::Exact) {
                    check_fits_i8(q_lo, q_hi, width, &format!("{tag}.Wo[{j}]"))?;
                }
                o_lo = o_lo.min(q_lo);
                o_hi = o_hi.max(q_hi);
            }
            (o_lo, o_hi)
        }
    };
    let out_lo_i32 = i32::try_from(out_lo).map_err(|_| ImportError::Range {
        layer: 0,
        lo: out_lo as i64,
        hi: out_hi as i64,
    })?;
    let out_hi_i32 = i32::try_from(out_hi).map_err(|_| ImportError::Range {
        layer: 0,
        lo: out_lo as i64,
        hi: out_hi as i64,
    })?;
    Ok((out_lo_i32, out_hi_i32))
}

pub(crate) fn check_rev_transformer_overflow(
    net: &SiliconRevTransformer,
    ffn_offsets: &[Vec<LayerOffset>],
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
    let mut base_layer = 0usize;
    for (bi, (blk, ffn_off)) in net.blocks.iter().zip(ffn_offsets).enumerate() {
        let (da_lo, da_hi) = check_rev_attention_overflow(
            &blk.attention,
            width,
            s2_range,
            Some(s1_range),
            lowering,
            overflow,
            &format!("RevTransformer block {bi} attn"),
        )?;
        let next_s1_lo = i128::from(s1_range.0) + i128::from(da_lo);
        let next_s1_hi = i128::from(s1_range.1) + i128::from(da_hi);
        if next_s1_lo < i128::from(QMIN) || next_s1_hi > i128::from(QMAX) {
            return refuse(format!(
                "RevTransformer block {bi} stream s1 range [{next_s1_lo}, {next_s1_hi}] exceeds ONNX int8 [{QMIN}, {QMAX}] after residual addition; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        check_fits_exact(
            next_s1_lo,
            next_s1_hi,
            width,
            blk.attention.uses_float_path,
            &format!("RevTransformer block {bi} stream s1"),
        )?;
        s1_range = (next_s1_lo as i32, next_s1_hi as i32);

        if blk.ffn_uses_float && !blk.ffn_scales_exact_pow2 {
            return refuse(format!(
                "RevTransformer block {bi} FFN: non-power-of-two or non-normal float32 scale cannot be proved exact under SiliconOverflow::Exact; use exact normal positive power-of-two scales or pass --modular-wrap"
            ));
        }
        let (df_lo, df_hi) = check_chain_overflow(
            &blk.ffn,
            ffn_off,
            width,
            s1_range,
            Some(s2_range),
            lowering,
            overflow,
            blk.ffn_uses_float,
            base_layer,
        )?;
        base_layer += blk.ffn.len();
        let next_s2_lo = i128::from(s2_range.0) + i128::from(df_lo);
        let next_s2_hi = i128::from(s2_range.1) + i128::from(df_hi);
        if next_s2_lo < i128::from(QMIN) || next_s2_hi > i128::from(QMAX) {
            return refuse(format!(
                "RevTransformer block {bi} stream s2 range [{next_s2_lo}, {next_s2_hi}] exceeds ONNX int8 [{QMIN}, {QMAX}] after residual addition; pass SiliconOverflow::ModularWrap / --modular-wrap to opt in to mod 2^{width} arithmetic"
            ));
        }
        check_fits_exact(
            next_s2_lo,
            next_s2_hi,
            width,
            blk.ffn_uses_float,
            &format!("RevTransformer block {bi} stream s2"),
        )?;
        s2_range = (next_s2_lo as i32, next_s2_hi as i32);
    }
    Ok(())
}
