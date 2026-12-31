#![doc = "Pure-register, zero-burn `.rc` emitter for two-stream reversible Transformer blocks (`RevAttention + RevFFN`)."]

use std::collections::BTreeSet;

use crate::ImportError;
use crate::emit::ProcWriter;
use crate::emit_linear::validate_linear_chain;
use crate::qparams::refuse;
use crate::silicon::{SiliconKind, SiliconOptions, SiliconProgram, SiliconStats};
use crate::silicon_attn::{SiliconRevTransformer, validate_rev_attention};
use crate::silicon_attn_check::check_rev_transformer_overflow;
use crate::silicon_attn_emit::{
    attn_workspace_len, emit_attn_subblock, write_asr_proc, write_relu_shift_xor_proc,
};
use crate::silicon_emit::{
    check_bounds, emit_layer_proc, verify_silicon_source, write_header, write_relu_proc,
};
use crate::silicon_eval::chain_offsets;

pub(crate) fn emit_rev_transformer(
    net: &SiliconRevTransformer,
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    let width = opts.width;
    opts.validate()?;
    if width < 2 {
        return refuse("RevTransformerBlock requires register width >= 2".into());
    }
    if net.blocks.is_empty() || net.seq_len == 0 || net.stream_width == 0 {
        return refuse(
            "RevTransformerBlock requires positive dimensions and at least one block".into(),
        );
    }
    let (s, d) = (net.seq_len, net.stream_width);
    let total_stream = s
        .checked_mul(d)
        .and_then(|v| v.checked_mul(2))
        .ok_or_else(|| {
            ImportError::Graph("RevTransformerBlock stream dimensions overflow".into())
        })?;
    let mut total_layers = 0usize;
    let mut total_taps = 0usize;
    let mut max_ws = 0usize;
    let mut ffn_offsets = Vec::with_capacity(net.blocks.len());
    let mut score_shifts = BTreeSet::new();
    let mut asr_xor_shifts = BTreeSet::new();
    let mut asr_add_shifts = BTreeSet::new();

    for blk in &net.blocks {
        let a = &blk.attention;
        if a.seq_len != s || a.d_in != d || a.d_out() != d {
            return refuse("RevTransformerBlock attention shape does not match stream".into());
        }
        total_taps = total_taps
            .checked_add(validate_rev_attention(a, width)?)
            .ok_or_else(|| ImportError::Graph("tap count overflow".into()))?;
        total_layers += a.layer_count();
        max_ws = max_ws.max(attn_workspace_len(a));
        score_shifts.insert(a.score_shift);
        if a.ctx_shift > 0 {
            if a.wo.is_some() {
                asr_xor_shifts.insert(a.ctx_shift);
            } else {
                asr_add_shifts.insert(a.ctx_shift);
            }
        }
        if a.out_shift > 0 {
            asr_add_shifts.insert(a.out_shift);
        }

        total_taps = total_taps
            .checked_add(validate_linear_chain(&blk.ffn, s)?)
            .ok_or_else(|| ImportError::Graph("tap count overflow".into()))?;
        if blk.ffn[0].k != d || blk.ffn[1].n != d {
            return refuse("RevTransformerBlock FFN shape does not match stream".into());
        }
        let offs = chain_offsets(&blk.ffn, width)?;
        total_layers += blk.ffn.len();
        let ffn_ws = 2 * s * blk.ffn[0].n;
        max_ws = max_ws.max(ffn_ws);
        ffn_offsets.push(offs);
    }

    let total_vars = total_stream + max_ws;
    check_bounds(total_layers, total_taps, total_vars)?;
    check_rev_transformer_overflow(
        net,
        &ffn_offsets,
        width,
        opts.input_range,
        opts.lowering,
        opts.overflow,
    )?;

    let mut vars = Vec::with_capacity(total_vars);
    for i in 0..total_stream {
        vars.push(format!("s{i}"));
    }
    let ws_start = vars.len();
    let mut zero_vars = Vec::with_capacity(max_ws);
    for k in 0..max_ws {
        let name = format!("w{k}");
        zero_vars.push(name.clone());
        vars.push(name);
    }
    let mut s1_vars = Vec::with_capacity(s * d);
    let mut s2_vars = Vec::with_capacity(s * d);
    for tok in 0..s {
        let base = tok * 2 * d;
        s1_vars.extend_from_slice(&vars[base..base + d]);
        s2_vars.extend_from_slice(&vars[base + d..base + 2 * d]);
    }
    let ws_vars = &vars[ws_start..];

    let mut source = String::new();
    write_header(&mut source, &vars);
    write_relu_proc(&mut source, width);
    for sh in score_shifts {
        write_relu_shift_xor_proc(&mut source, width, sh);
    }
    for sh in asr_xor_shifts {
        write_asr_proc(&mut source, width, sh, true);
    }
    for sh in asr_add_shifts {
        write_asr_proc(&mut source, width, sh, false);
    }

    let mut stats = SiliconStats::default();
    let mut main_steps = Vec::new();
    let mut global_layer = 0usize;
    for (bi, (blk, offs)) in net.blocks.iter().zip(&ffn_offsets).enumerate() {
        emit_attn_subblock(
            &mut source,
            &mut main_steps,
            &format!("b{bi}_attn"),
            &blk.attention,
            &s2_vars,
            &s1_vars,
            ws_vars,
            width,
            opts.lowering,
            &mut stats,
            &mut global_layer,
        )?;
        let h_len = s * blk.ffn[0].n;
        let h_vars = &ws_vars[..h_len];
        let t_vars = &ws_vars[h_len..2 * h_len];
        emit_layer_proc(
            &mut source,
            &format!("b{bi}_ffn_up"),
            &blk.ffn[0],
            global_layer,
            offs[0],
            &s1_vars,
            h_vars,
            t_vars,
            width,
            opts.lowering,
            &mut stats,
        )?;
        global_layer += 1;
        emit_layer_proc(
            &mut source,
            &format!("b{bi}_ffn_dn"),
            &blk.ffn[1],
            global_layer,
            offs[1],
            h_vars,
            &s2_vars,
            t_vars,
            width,
            opts.lowering,
            &mut stats,
        )?;
        global_layer += 1;
        main_steps.push(format!("call b{bi}_ffn_up"));
        main_steps.push(format!("call b{bi}_ffn_dn"));
        main_steps.push(format!("uncall b{bi}_ffn_up"));
    }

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
        input_vars: 0..total_stream,
        output_vars: 0..total_stream,
        zero_vars,
        width,
        overflow: opts.overflow,
        input_range: opts.input_range,
        stats,
        kind: SiliconKind::RevTransformer(Box::new(net.clone())),
    })
}
