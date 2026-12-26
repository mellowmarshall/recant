#![doc = "In-place zero-burn Recant emitter for two-stream RevNet coupling blocks."]

use crate::ImportError;
use crate::emit::{Bases, Layout, ProcWriter, Rom};
use crate::emit_linear::{
    MAX_EMIT_OPS, acc_range_for, push_linear_rom, validate_linear_chain, verify_zero_burn,
    write_dense_mac, write_requant_proc,
};
use crate::linear::{LinearLayer, LinearRequant};
use crate::requant::{QMAX, QMIN};
use crate::revnet::{CouplingFn, RevNet, RevNetProgram};
use crate::tensor::MAX_ELEMENTS;

fn layer_out_range(
    l: &LinearLayer,
    in_range: (i32, i32),
    idx: usize,
) -> Result<(i32, i32), ImportError> {
    match l.requant {
        LinearRequant::StepTable { relu, .. } | LinearRequant::Shift { relu, .. } => {
            let zy = l.zy.clamp(QMIN, QMAX);
            let lo = if relu { zy } else { QMIN };
            Ok((lo, QMAX))
        }
        LinearRequant::Exact => acc_range_for(l, in_range, idx),
    }
}

fn push_branch_rom(
    branch: &CouplingFn,
    in_range: (i32, i32),
    stage_idx: &mut usize,
    rom: &mut Rom,
) -> Result<(Vec<Bases>, (i32, i32)), ImportError> {
    let mut cur_range = in_range;
    let mut bases = Vec::with_capacity(branch.layers.len());
    for l in &branch.layers {
        let idx = *stage_idx;
        *stage_idx += 1;
        let base = push_linear_rom(l, cur_range, idx, rom)?;
        let out_range = layer_out_range(l, cur_range, idx)?;
        bases.push(base);
        cur_range = out_range;
    }
    Ok((bases, cur_range))
}

fn add_range(a: (i32, i32), b: (i32, i32), idx: usize) -> Result<(i32, i32), ImportError> {
    let lo = i64::from(a.0) + i64::from(b.0);
    let hi = i64::from(a.1) + i64::from(b.1);
    match (i32::try_from(lo), i32::try_from(hi)) {
        (Ok(lo), Ok(hi)) => Ok((lo, hi)),
        _ => Err(ImportError::Range { layer: idx, lo, hi }),
    }
}

fn max_inner_hidden(net: &RevNet) -> usize {
    net.blocks
        .iter()
        .flat_map(|blk| [&blk.f, &blk.g])
        .map(|cf| {
            cf.layers
                .iter()
                .take(cf.layers.len().saturating_sub(1))
                .map(|l| l.tokens * l.n)
                .sum()
        })
        .max()
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn emit_branch_procs(
    macs: &mut String,
    hids: &mut String,
    infer_stmts: &mut Vec<String>,
    tag: &str,
    cf: &CouplingFn,
    bases: &[Bases],
    rom: &Rom,
    src_vars: &[String],
    dst_vars: &[String],
    hidden_vars: &[String],
) {
    let m = cf.layers.len();
    let mut spans: Vec<&[String]> = Vec::with_capacity(m + 1);
    spans.push(src_vars);
    let mut h_cursor = 0usize;
    for l in cf.layers.iter().take(m - 1) {
        let len = l.tokens * l.n;
        spans.push(&hidden_vars[h_cursor..h_cursor + len]);
        h_cursor += len;
    }
    spans.push(dst_vars);
    for (li, l) in cf.layers.iter().enumerate() {
        let b = bases[li];
        if !matches!(l.requant, LinearRequant::Exact) {
            write_requant_proc(macs, &format!("{tag}_req_{li}"), "q", b.t);
        }
        let w_slice = &rom.words[b.w as usize..b.w as usize + l.w.len()];
        for tok in 0..l.tokens {
            let tin = &spans[li][tok * l.k..(tok + 1) * l.k];
            for j in 0..l.n {
                let mut mpw = ProcWriter::start(macs, format_args!("{tag}_mac_{li}_{tok}_{j}"));
                let row = &w_slice[j * l.k..(j + 1) * l.k];
                write_dense_mac(
                    &mut mpw,
                    l.k,
                    row,
                    b.w + (j * l.k) as u32,
                    b.b + j as u32,
                    tin,
                );
                mpw.finish();
            }
        }
    }
    for li in 0..(m - 1) {
        let l = &cf.layers[li];
        let has_req = !matches!(l.requant, LinearRequant::Exact);
        let mut hpw = ProcWriter::start(hids, format_args!("{tag}_hid_{li}"));
        for tok in 0..l.tokens {
            let tout = &spans[li + 1][tok * l.n..(tok + 1) * l.n];
            for (j, o) in tout.iter().enumerate() {
                hpw.stmt(format_args!("call {tag}_mac_{li}_{tok}_{j}"));
                if has_req {
                    hpw.stmt(format_args!("call {tag}_req_{li}"));
                    hpw.stmt(format_args!("{o} += q"));
                    hpw.stmt(format_args!("uncall {tag}_req_{li}"));
                } else {
                    hpw.stmt(format_args!("{o} += acc"));
                }
                hpw.stmt(format_args!("uncall {tag}_mac_{li}_{tok}_{j}"));
            }
        }
        hpw.finish();
        infer_stmts.push(format!("call {tag}_hid_{li}"));
    }
    let last = m - 1;
    let l = &cf.layers[last];
    let has_req = !matches!(l.requant, LinearRequant::Exact);
    let mut bpw = ProcWriter::start(hids, format_args!("{tag}_apply"));
    for tok in 0..l.tokens {
        let tout = &spans[m][tok * l.n..(tok + 1) * l.n];
        for (j, o) in tout.iter().enumerate() {
            bpw.stmt(format_args!("call {tag}_mac_{last}_{tok}_{j}"));
            if has_req {
                bpw.stmt(format_args!("call {tag}_req_{last}"));
                bpw.stmt(format_args!("{o} += q"));
                bpw.stmt(format_args!("uncall {tag}_req_{last}"));
            } else {
                bpw.stmt(format_args!("{o} += acc"));
            }
            bpw.stmt(format_args!("uncall {tag}_mac_{last}_{tok}_{j}"));
        }
    }
    bpw.finish();
    infer_stmts.push(format!("call {tag}_apply"));
    for li in (0..(m - 1)).rev() {
        infer_stmts.push(format!("uncall {tag}_hid_{li}"));
    }
}

fn validate_revnet(net: &RevNet) -> Result<usize, ImportError> {
    if net.blocks.is_empty() || net.stream_width == 0 || net.tokens == 0 {
        return Err(ImportError::Graph(
            "RevNet requires positive stream width, tokens, and at least one block".into(),
        ));
    }
    let total_stream = net
        .tokens
        .checked_mul(net.stream_width)
        .and_then(|h| h.checked_mul(2))
        .filter(|&t| t <= MAX_ELEMENTS)
        .ok_or_else(|| ImportError::Graph("RevNet stream tensor exceeds element limit".into()))?;
    let mut total_ops = 0usize;
    for blk in &net.blocks {
        for cf in [&blk.f, &blk.g] {
            let ops = validate_linear_chain(&cf.layers, net.tokens)?;
            total_ops = total_ops
                .checked_add(ops)
                .filter(|&sum| sum <= MAX_EMIT_OPS)
                .ok_or_else(|| {
                    ImportError::Graph(format!(
                        "RevNet exceeds {MAX_EMIT_OPS} unrolled MAC operations"
                    ))
                })?;
            let first_k = cf.layers[0].k;
            let last_n = cf.layers[cf.layers.len() - 1].n;
            if first_k != net.stream_width || last_n != net.stream_width {
                return Err(ImportError::Graph(format!(
                    "RevNet coupling branch {first_k}->{last_n} does not match stream width {}",
                    net.stream_width
                )));
            }
        }
    }
    Ok(total_stream)
}

pub(crate) fn lower(net: &RevNet) -> Result<RevNetProgram, ImportError> {
    let total_stream = validate_revnet(net)?;
    let (s, d) = (net.tokens, net.stream_width);
    let mut rom = Rom {
        words: Vec::new(),
        stages: Vec::new(),
        tables: Vec::new(),
    };
    let (mut r1, mut r2, mut stage_idx) = ((QMIN, QMAX), (QMIN, QMAX), 0usize);
    let mut blk_roms = Vec::with_capacity(net.blocks.len());
    for blk in &net.blocks {
        let (f_bases, df_range) = push_branch_rom(&blk.f, r2, &mut stage_idx, &mut rom)?;
        r1 = add_range(r1, df_range, stage_idx)?;
        let (g_bases, dg_range) = push_branch_rom(&blk.g, r1, &mut stage_idx, &mut rom)?;
        r2 = add_range(r2, dg_range, stage_idx)?;
        blk_roms.push((f_bases, g_bases));
    }
    let inner_h = max_inner_hidden(net);
    let mut vars = Vec::with_capacity(total_stream + inner_h + 3);
    for i in 0..total_stream {
        vars.push(format!("s{i}"));
    }
    for i in 0..inner_h {
        vars.push(format!("h{i}"));
    }
    let hidden = total_stream..(total_stream + inner_h);
    vars.extend(["acc".to_string(), "q".to_string(), "t".to_string()]);
    let scratch = hidden.end..vars.len();
    let layout = Layout {
        vars,
        input: 0..total_stream,
        hidden: hidden.clone(),
        output: 0..total_stream,
        scratch: scratch.clone(),
    };
    let mut s1_vars = Vec::with_capacity(s * d);
    let mut s2_vars = Vec::with_capacity(s * d);
    for tok in 0..s {
        let base = tok * 2 * d;
        s1_vars.extend_from_slice(&layout.vars[base..base + d]);
        s2_vars.extend_from_slice(&layout.vars[base + d..base + 2 * d]);
    }
    let h_vars = &layout.vars[hidden.clone()];
    let (mut macs, mut hids) = (String::new(), String::new());
    let mut infer_stmts = Vec::new();
    for (bi, (blk, (f_bases, g_bases))) in net.blocks.iter().zip(&blk_roms).enumerate() {
        emit_branch_procs(
            &mut macs,
            &mut hids,
            &mut infer_stmts,
            &format!("f{bi}"),
            &blk.f,
            f_bases,
            &rom,
            &s2_vars,
            &s1_vars,
            h_vars,
        );
        emit_branch_procs(
            &mut macs,
            &mut hids,
            &mut infer_stmts,
            &format!("g{bi}"),
            &blk.g,
            g_bases,
            &rom,
            &s1_vars,
            &s2_vars,
            h_vars,
        );
    }
    let mut out = String::new();
    for chunk in layout.vars.chunks(16) {
        out.push_str(&chunk.join(" "));
        out.push('\n');
    }
    out.push_str(&macs);
    out.push_str(&hids);
    let parked: Vec<&str> = layout.vars[hidden]
        .iter()
        .chain(&layout.vars[scratch])
        .map(String::as_str)
        .collect();
    out.push_str("\n#[budget(erased_bits <= 0)]");
    let mut infer = ProcWriter::start(&mut out, format_args!("infer"));
    for s in &infer_stmts {
        infer.stmt(format_args!("{s}"));
    }
    for v in &parked {
        infer.stmt(format_args!("parkz {v}"));
    }
    infer.finish();
    let mut main = ProcWriter::start(&mut out, format_args!("main"));
    main.stmt(format_args!("call infer"));
    for v in &parked {
        main.stmt(format_args!("wakez {v}"));
    }
    main.finish();
    verify_zero_burn(&out)?;
    Ok(RevNetProgram {
        source: out,
        rom,
        layout,
        net: net.clone(),
    })
}
