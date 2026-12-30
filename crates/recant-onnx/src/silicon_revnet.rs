#![doc = "In-place two-stream RevNet coupling silicon `.rc` emitter."]

use crate::ImportError;
use crate::emit::ProcWriter;
use crate::emit_linear::validate_linear_chain;
use crate::qparams::refuse;
use crate::revnet::{CouplingFn, RevNet};
use crate::silicon::{SiliconKind, SiliconLowering, SiliconOptions, SiliconProgram, SiliconStats};
use crate::silicon_check::check_revnet_overflow;
use crate::silicon_emit::{
    check_bounds, emit_layer_proc, verify_silicon_source, write_header, write_relu_proc,
};
use crate::silicon_eval::chain_offsets;

#[allow(clippy::too_many_arguments)]
fn emit_coupling_branch(
    source: &mut String,
    main_steps: &mut Vec<String>,
    tag: &str,
    cf: &CouplingFn,
    offsets: &[(i32, i32, bool)],
    src_vars: &[String],
    dst_vars: &[String],
    hidden_vars: &[String],
    temp_vars: &[String],
    width: usize,
    lowering: SiliconLowering,
    stats: &mut SiliconStats,
    global_layer_idx: &mut usize,
) -> Result<(), ImportError> {
    let m = cf.layers.len();
    let mut spans: Vec<&[String]> = Vec::with_capacity(m + 1);
    spans.push(src_vars);
    let mut cursor = 0usize;
    for l in cf.layers.iter().take(m - 1) {
        let len = l.tokens * l.n;
        spans.push(&hidden_vars[cursor..cursor + len]);
        cursor += len;
    }
    spans.push(dst_vars);
    for (li, (l, &off)) in cf.layers.iter().zip(offsets).enumerate() {
        let name = format!("{tag}_l{li}");
        emit_layer_proc(
            source,
            &name,
            l,
            *global_layer_idx,
            off,
            spans[li],
            spans[li + 1],
            temp_vars,
            width,
            lowering,
            stats,
        )?;
        *global_layer_idx += 1;
    }
    for li in 0..m {
        main_steps.push(format!("call {tag}_l{li}"));
    }
    for li in (0..(m - 1)).rev() {
        main_steps.push(format!("uncall {tag}_l{li}"));
    }
    Ok(())
}

pub(crate) fn emit_revnet(
    net: &RevNet,
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    let width = opts.width;
    if width == 0 || width > 32 {
        return refuse(format!(
            "silicon register width {width} is out of range 1..=32"
        ));
    }
    if net.blocks.is_empty() || net.stream_width == 0 || net.tokens == 0 {
        return refuse(
            "RevNet requires positive stream width, tokens, and at least one block".into(),
        );
    }
    let total_stream = net
        .tokens
        .checked_mul(net.stream_width)
        .and_then(|v| v.checked_mul(2))
        .ok_or_else(|| ImportError::Graph("RevNet stream dimensions overflow".into()))?;
    let mut total_layers = 0usize;
    let mut total_taps = 0usize;
    let mut max_hidden = 0usize;
    let mut max_relu_temps = 0usize;
    let mut branch_offsets = Vec::with_capacity(net.blocks.len());
    for blk in &net.blocks {
        let mut pair = Vec::with_capacity(2);
        for cf in [&blk.f, &blk.g] {
            total_taps = total_taps
                .checked_add(validate_linear_chain(&cf.layers, net.tokens)?)
                .ok_or_else(|| ImportError::Graph("RevNet tap count overflow".into()))?;
            let first_k = cf.layers[0].k;
            let last_n = cf.layers[cf.layers.len() - 1].n;
            if first_k != net.stream_width || last_n != net.stream_width {
                return refuse(format!(
                    "RevNet coupling branch {first_k}->{last_n} does not match stream width {}",
                    net.stream_width
                ));
            }
            let offs = chain_offsets(&cf.layers, width)?;
            total_layers += cf.layers.len();
            let h_len: usize = cf
                .layers
                .iter()
                .take(cf.layers.len().saturating_sub(1))
                .map(|l| l.tokens * l.n)
                .sum();
            max_hidden = max_hidden.max(h_len);
            for (l, &(_, _, relu)) in cf.layers.iter().zip(&offs) {
                if relu {
                    max_relu_temps = max_relu_temps.max(l.tokens * l.n);
                }
            }
            pair.push(offs);
        }
        branch_offsets.push((pair.remove(0), pair.remove(0)));
    }
    let total_vars = total_stream + max_hidden + max_relu_temps;
    check_bounds(total_layers, total_taps, total_vars)?;
    check_revnet_overflow(net, &branch_offsets, width, opts.overflow)?;

    let mut vars = Vec::with_capacity(total_vars);
    for i in 0..total_stream {
        vars.push(format!("s{i}"));
    }
    let mut zero_vars = Vec::with_capacity(max_hidden + max_relu_temps);
    let hidden_start = vars.len();
    for i in 0..max_hidden {
        let name = format!("h{i}");
        zero_vars.push(name.clone());
        vars.push(name);
    }
    let hidden_end = vars.len();
    let temp_start = vars.len();
    for i in 0..max_relu_temps {
        let name = format!("t{i}");
        zero_vars.push(name.clone());
        vars.push(name);
    }
    let hidden_vars = vars[hidden_start..hidden_end].to_vec();
    let temp_vars = vars[temp_start..].to_vec();

    let (s, d) = (net.tokens, net.stream_width);
    let mut s1_vars = Vec::with_capacity(s * d);
    let mut s2_vars = Vec::with_capacity(s * d);
    for tok in 0..s {
        let base = tok * 2 * d;
        s1_vars.extend_from_slice(&vars[base..base + d]);
        s2_vars.extend_from_slice(&vars[base + d..base + 2 * d]);
    }

    let mut source = String::new();
    write_header(&mut source, &vars);
    if max_relu_temps > 0 {
        write_relu_proc(&mut source, width);
    }
    let mut stats = SiliconStats::default();
    let mut main_steps = Vec::new();
    let mut global_idx = 0usize;
    for (bi, (blk, (f_off, g_off))) in net.blocks.iter().zip(&branch_offsets).enumerate() {
        emit_coupling_branch(
            &mut source,
            &mut main_steps,
            &format!("f{bi}"),
            &blk.f,
            f_off,
            &s2_vars,
            &s1_vars,
            &hidden_vars,
            &temp_vars,
            width,
            opts.lowering,
            &mut stats,
            &mut global_idx,
        )?;
        emit_coupling_branch(
            &mut source,
            &mut main_steps,
            &format!("g{bi}"),
            &blk.g,
            g_off,
            &s1_vars,
            &s2_vars,
            &hidden_vars,
            &temp_vars,
            width,
            opts.lowering,
            &mut stats,
            &mut global_idx,
        )?;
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
        stats,
        kind: SiliconKind::RevNet(net.clone()),
    })
}
