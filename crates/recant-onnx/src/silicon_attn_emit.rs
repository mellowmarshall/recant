#![doc = "Pure-register, zero-burn `.rc` emitter for quantized ReLU self-attention subblocks and macros."]

use crate::ImportError;
use crate::emit::ProcWriter;
use crate::silicon::{SiliconKind, SiliconLowering, SiliconOptions, SiliconProgram, SiliconStats};
use crate::silicon_attn::{SiliconRevAttention, validate_rev_attention};
use crate::silicon_attn_check::check_rev_attention_overflow;
use crate::silicon_emit::{
    check_bounds, emit_affine_proc, verify_silicon_source, write_bias, write_header,
};
use crate::silicon_eval::folded_silicon_layer;

pub(crate) fn write_relu_shift_xor_proc(out: &mut String, width: usize, shift: u8) {
    let mut pw = ProcWriter::start(out, format_args!("relu_shift_xor_{shift}(x, dst)"));
    let k = usize::from(shift);
    if k >= width.saturating_sub(1) {
        pw.stmt(format_args!("skip"));
    } else if width >= 32 {
        if k == 0 {
            pw.stmt(format_args!("dst ^= (x & 0x7fffffff) & ((x >> 31) - 1)"));
        } else {
            pw.stmt(format_args!(
                "dst ^= ((x & 0x7fffffff) & ((x >> 31) - 1)) >> {k}"
            ));
        }
    } else {
        let full_mask = (1u32 << width) - 1;
        let pos_mask = (1u32 << (width - 1)) - 1;
        let sbit = width - 1;
        if k == 0 {
            pw.stmt(format_args!(
                "dst ^= (x & 0x{pos_mask:x}) & (((x & 0x{full_mask:x}) >> {sbit}) - 1)"
            ));
        } else {
            pw.stmt(format_args!(
                "dst ^= ((x & 0x{pos_mask:x}) & (((x & 0x{full_mask:x}) >> {sbit}) - 1)) >> {k}"
            ));
        }
    }
    pw.finish();
}

pub(crate) fn write_asr_proc(out: &mut String, width: usize, shift: u8, xor_mode: bool) {
    let prefix = if xor_mode { "asr_xor" } else { "asr_add" };
    let op = if xor_mode { "^=" } else { "+=" };
    let mut pw = ProcWriter::start(out, format_args!("{prefix}_{shift}(x, dst)"));
    let k = usize::from(shift);
    if k == 0 {
        pw.stmt(format_args!("dst {op} x"));
    } else if width >= 32 {
        if k >= 32 {
            pw.stmt(format_args!("dst {op} (0 - (x >> 31))"));
        } else {
            let fill = 32 - k;
            pw.stmt(format_args!(
                "dst {op} (x >> {k}) | ((0 - (x >> 31)) << {fill})"
            ));
        }
    } else {
        let full_mask = (1u32 << width) - 1;
        let sbit = width - 1;
        if k >= width {
            pw.stmt(format_args!(
                "dst {op} (0 - ((x & 0x{full_mask:x}) >> {sbit}))"
            ));
        } else {
            let fill = width - k;
            pw.stmt(format_args!(
                "dst {op} ((x & 0x{full_mask:x}) >> {k}) | ((0 - ((x & 0x{full_mask:x}) >> {sbit})) << {fill})"
            ));
        }
    }
    pw.finish();
}

fn pair_slots(attn: &SiliconRevAttention) -> usize {
    let pairs = attn.num_heads * attn.active_pairs_per_head();
    if pairs <= 8 { pairs } else { 1 }
}

pub(crate) fn attn_workspace_len(attn: &SiliconRevAttention) -> usize {
    let s = attn.seq_len;
    let qkv = s * (2 * attn.d_qk + attn.d_v);
    let scalar = 2 * pair_slots(attn);
    let ctx_raw = if attn.wo.is_some() || attn.ctx_shift > 0 {
        s * attn.d_v
    } else {
        0
    };
    let ctx_sh = if attn.wo.is_some() && attn.ctx_shift > 0 {
        s * attn.d_v
    } else {
        0
    };
    let wo_pre = match &attn.wo {
        Some(wo) if attn.out_shift > 0 => s * wo.n,
        _ => 0,
    };
    qkv + scalar + ctx_raw + ctx_sh + wo_pre
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_attn_subblock(
    out: &mut String,
    main_steps: &mut Vec<String>,
    tag: &str,
    attn: &SiliconRevAttention,
    src_vars: &[String],
    dst_vars: &[String],
    ws: &[String],
    width: usize,
    lowering: SiliconLowering,
    stats: &mut SiliconStats,
    global_layer_idx: &mut usize,
) -> Result<(), ImportError> {
    let s = attn.seq_len;
    let mut cur = 0usize;
    let q_vars = &ws[cur..cur + s * attn.d_qk];
    cur += s * attn.d_qk;
    let k_vars = &ws[cur..cur + s * attn.d_qk];
    cur += s * attn.d_qk;
    let v_vars = &ws[cur..cur + s * attn.d_v];
    cur += s * attn.d_v;
    let slots = pair_slots(attn);
    let pair_scratch = &ws[cur..cur + 2 * slots];
    cur += 2 * slots;
    let use_ctx_buf = attn.wo.is_some() || attn.ctx_shift > 0;
    let ctx_raw = if use_ctx_buf {
        let slice = &ws[cur..cur + s * attn.d_v];
        cur += s * attn.d_v;
        slice
    } else {
        dst_vars
    };
    let ctx_sh = if attn.wo.is_some() && attn.ctx_shift > 0 {
        let slice = &ws[cur..cur + s * attn.d_v];
        cur += s * attn.d_v;
        slice
    } else {
        &[]
    };
    let wo_pre = match &attn.wo {
        Some(wo) if attn.out_shift > 0 => &ws[cur..cur + s * wo.n],
        _ => &[],
    };

    for (suffix, l, dst) in [
        ("q", &attn.wq, q_vars),
        ("k", &attn.wk, k_vars),
        ("v", &attn.wv, v_vars),
    ] {
        let (wf, bf) = folded_silicon_layer(l, l.za, *global_layer_idx)?;
        *global_layer_idx += 1;
        emit_affine_proc(
            out,
            &format!("{tag}_{suffix}"),
            l,
            &wf,
            &bf,
            src_vars,
            dst,
            width,
            lowering,
            stats,
        );
    }

    let h = attn.num_heads;
    let dk = attn.d_qk / h;
    let dv = attn.d_v / h;
    let mut pairs = Vec::with_capacity(h * attn.active_pairs_per_head());
    for delta in 0..s {
        for head in 0..h {
            for i in 0..s {
                let j = (i + s - delta) % s;
                if attn.causal && j > i {
                    continue;
                }
                pairs.push((head, i, j));
            }
        }
    }
    let mut pair_names = Vec::with_capacity(pairs.len());
    for (pidx, (head, i, j)) in pairs.into_iter().enumerate() {
        let qk_off = head * dk;
        let v_off = head * dv;
        let slot = pidx % slots;
        let sc_var = &pair_scratch[2 * slot];
        let aw_var = &pair_scratch[2 * slot + 1];
        let sc_name = format!("{tag}_sc_{head}_{i}_{j}");
        let mut spw = ProcWriter::start(out, format_args!("{sc_name}"));
        for u in 0..dk {
            let qv = &q_vars[i * attn.d_qk + qk_off + u];
            let kv = &k_vars[j * attn.d_qk + qk_off + u];
            stats.dynamic_mul_ops += 1;
            spw.stmt(format_args!("{sc_var} += {qv} * {kv}"));
        }
        spw.finish();

        let av_name = format!("{tag}_av_{head}_{i}_{j}");
        let mut apw = ProcWriter::start(out, format_args!("{av_name}"));
        apw.stmt(format_args!("call {sc_name}"));
        stats.relu_ops += 1;
        apw.stmt(format_args!(
            "call relu_shift_xor_{}({sc_var}, {aw_var})",
            attn.score_shift
        ));
        for c in 0..dv {
            let vv = &v_vars[j * attn.d_v + v_off + c];
            let dst = &ctx_raw[i * attn.d_v + v_off + c];
            stats.dynamic_mul_ops += 1;
            apw.stmt(format_args!("{dst} += {vv} * {aw_var}"));
        }
        apw.stmt(format_args!(
            "uncall relu_shift_xor_{}({sc_var}, {aw_var})",
            attn.score_shift
        ));
        apw.stmt(format_args!("uncall {sc_name}"));
        apw.finish();
        pair_names.push(av_name);
    }

    if use_ctx_buf {
        let ctx_name = format!("{tag}_ctx");
        let mut cpw = ProcWriter::start(out, format_args!("{ctx_name}"));
        for pn in &pair_names {
            cpw.stmt(format_args!("call {pn}"));
        }
        cpw.finish();
    }

    if attn.wo.is_some() && attn.ctx_shift > 0 {
        let mut shpw = ProcWriter::start(out, format_args!("{tag}_ctx_sh"));
        for (src, dst) in ctx_raw.iter().zip(ctx_sh) {
            shpw.stmt(format_args!(
                "call asr_xor_{}({src}, {dst})",
                attn.ctx_shift
            ));
        }
        shpw.finish();
    }

    main_steps.push(format!("call {tag}_q"));
    main_steps.push(format!("call {tag}_k"));
    main_steps.push(format!("call {tag}_v"));
    match &attn.wo {
        None if attn.ctx_shift == 0 => {
            for pn in &pair_names {
                main_steps.push(format!("call {pn}"));
            }
            if attn.ctx_zp != 0 {
                let mut bpw = ProcWriter::start(out, format_args!("{tag}_zp"));
                let mut emitted = false;
                for d in dst_vars {
                    write_bias(&mut bpw, d, attn.ctx_zp, width, stats, &mut emitted);
                }
                if !emitted {
                    bpw.stmt(format_args!("skip"));
                }
                bpw.finish();
                main_steps.push(format!("call {tag}_zp"));
            }
        }
        None => {
            main_steps.push(format!("call {tag}_ctx"));
            let mut opw = ProcWriter::start(out, format_args!("{tag}_out_sh"));
            let mut bias_emitted = false;
            for (src, dst) in ctx_raw.iter().zip(dst_vars) {
                opw.stmt(format_args!(
                    "call asr_add_{}({src}, {dst})",
                    attn.ctx_shift
                ));
                write_bias(&mut opw, dst, attn.ctx_zp, width, stats, &mut bias_emitted);
            }
            opw.finish();
            main_steps.push(format!("call {tag}_out_sh"));
            main_steps.push(format!("uncall {tag}_ctx"));
        }
        Some(wo) => {
            let wo_src = if attn.ctx_shift > 0 { ctx_sh } else { ctx_raw };
            let (wf, mut bf) = folded_silicon_layer(wo, 0, *global_layer_idx)?;
            *global_layer_idx += 1;
            if attn.out_shift == 0 {
                for b in &mut bf {
                    let sum = i64::from(*b) + i64::from(wo.zy);
                    *b = i32::try_from(sum).map_err(|_| ImportError::Range {
                        layer: *global_layer_idx,
                        lo: sum,
                        hi: sum,
                    })?;
                }
                emit_affine_proc(
                    out,
                    &format!("{tag}_wo"),
                    wo,
                    &wf,
                    &bf,
                    wo_src,
                    dst_vars,
                    width,
                    lowering,
                    stats,
                );
            } else {
                emit_affine_proc(
                    out,
                    &format!("{tag}_wo_pre"),
                    wo,
                    &wf,
                    &bf,
                    wo_src,
                    wo_pre,
                    width,
                    lowering,
                    stats,
                );
                let mut wpw = ProcWriter::start(out, format_args!("{tag}_wo_sh"));
                let mut bias_emitted = false;
                for (src, dst) in wo_pre.iter().zip(dst_vars) {
                    wpw.stmt(format_args!(
                        "call asr_add_{}({src}, {dst})",
                        attn.out_shift
                    ));
                    write_bias(&mut wpw, dst, wo.zy, width, stats, &mut bias_emitted);
                }
                wpw.finish();
            }
            main_steps.push(format!("call {tag}_ctx"));
            if attn.ctx_shift > 0 {
                main_steps.push(format!("call {tag}_ctx_sh"));
            }
            if attn.out_shift == 0 {
                main_steps.push(format!("call {tag}_wo"));
            } else {
                main_steps.push(format!("call {tag}_wo_pre"));
                main_steps.push(format!("call {tag}_wo_sh"));
                main_steps.push(format!("uncall {tag}_wo_pre"));
            }
            if attn.ctx_shift > 0 {
                main_steps.push(format!("uncall {tag}_ctx_sh"));
            }
            main_steps.push(format!("uncall {tag}_ctx"));
        }
    }
    main_steps.push(format!("uncall {tag}_v"));
    main_steps.push(format!("uncall {tag}_k"));
    main_steps.push(format!("uncall {tag}_q"));
    Ok(())
}

pub(crate) fn emit_rev_attention(
    attn: &SiliconRevAttention,
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    let width = opts.width;
    opts.validate()?;
    let total_taps = validate_rev_attention(attn, width)?;
    let in_len = attn.seq_len * attn.d_in;
    let out_len = attn.seq_len * attn.d_out();
    let ws_len = attn_workspace_len(attn);
    let total_vars = in_len + out_len + ws_len;
    check_bounds(attn.layer_count(), total_taps, total_vars)?;
    check_rev_attention_overflow(
        attn,
        width,
        opts.input_range,
        None,
        opts.lowering,
        opts.overflow,
        "RevAttention",
    )?;

    let mut vars = Vec::with_capacity(total_vars);
    for i in 0..in_len {
        vars.push(format!("x{i}"));
    }
    let input_vars = 0..vars.len();
    let out_start = vars.len();
    for j in 0..out_len {
        vars.push(format!("y{j}"));
    }
    let output_vars = out_start..vars.len();
    let ws_start = vars.len();
    let mut zero_vars = Vec::with_capacity(ws_len);
    for k in 0..ws_len {
        let name = format!("w{k}");
        zero_vars.push(name.clone());
        vars.push(name);
    }

    let mut source = String::new();
    write_header(&mut source, &vars);
    write_relu_shift_xor_proc(&mut source, width, attn.score_shift);
    if attn.ctx_shift > 0 {
        write_asr_proc(&mut source, width, attn.ctx_shift, attn.wo.is_some());
    }
    if attn.out_shift > 0 {
        write_asr_proc(&mut source, width, attn.out_shift, false);
    }

    let mut stats = SiliconStats::default();
    let mut main_steps = Vec::new();
    let mut global_layer = 0usize;
    emit_attn_subblock(
        &mut source,
        &mut main_steps,
        "attn",
        attn,
        &vars[input_vars.clone()],
        &vars[output_vars.clone()],
        &vars[ws_start..],
        width,
        opts.lowering,
        &mut stats,
        &mut global_layer,
    )?;

    let mut main = ProcWriter::start(&mut source, format_args!("main"));
    for step in &main_steps {
        main.stmt(format_args!("{step}"));
    }
    main.finish();
    stats.regime = Some(stats.classify_regime());
    verify_silicon_source(&source, &stats)?;
    Ok(SiliconProgram {
        source,
        vars,
        input_vars,
        output_vars,
        zero_vars,
        width,
        overflow: opts.overflow,
        input_range: opts.input_range,
        stats,
        kind: SiliconKind::RevAttention(Box::new(attn.clone())),
    })
}
