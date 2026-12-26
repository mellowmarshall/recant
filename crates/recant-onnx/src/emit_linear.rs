#![doc = "Zero-burn Recant emission helpers for quantized linear, RevNet, and attention blocks."]

use crate::ImportError;
use crate::emit::{Bases, Layout, MAX_ROM_WORDS, ProcWriter, Rom, write_requant};
use crate::linear::{LinearLayer, LinearProgram, LinearRequant};
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN, requant, thresholds_by};
use crate::tensor::MAX_ELEMENTS;
use std::fmt::Write;

pub(crate) const MAX_EMIT_OPS: usize = 65_536;

pub(crate) fn requant_linear(acc: i32, zy: i32, rq: LinearRequant) -> i32 {
    match rq {
        LinearRequant::StepTable { s_f32, relu } => requant(acc, s_f32, zy, relu),
        LinearRequant::Shift { shift, relu } => {
            let shifted = match shift {
                0 => acc,
                s => {
                    let round = 1i64 << (s - 1);
                    ((i64::from(acc) + round) >> s) as i32
                }
            };
            let zy = zy.clamp(QMIN, QMAX);
            let lo = if relu { zy } else { QMIN };
            shifted.saturating_add(zy).clamp(lo, QMAX)
        }
        LinearRequant::Exact => acc,
    }
}

pub(crate) fn folded_layer(l: &LinearLayer) -> (Vec<i32>, Vec<i32>) {
    let w: Vec<i32> = l.w.iter().map(|w| w - l.zw).collect();
    let za = i64::from(l.za);
    let mut b = Vec::with_capacity(l.n);
    for j in 0..l.n {
        let sum: i64 = (0..l.k).map(|i| i64::from(w[j * l.k + i])).sum();
        b.push((i64::from(l.bias[j]) - za * sum) as i32);
    }
    (w, b)
}

pub(crate) fn acc_range_for(
    l: &LinearLayer,
    (in_lo, in_hi): (i32, i32),
    index: usize,
) -> Result<(i32, i32), ImportError> {
    let overflow = || ImportError::Range {
        layer: index,
        lo: i64::MIN,
        hi: i64::MAX,
    };
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    let (za, zw) = (i64::from(l.za), i64::from(l.zw));
    let min_x = i64::from(in_lo).checked_sub(za).ok_or_else(overflow)?;
    let max_x = i64::from(in_hi).checked_sub(za).ok_or_else(overflow)?;
    for j in 0..l.n {
        let mut a = i64::from(l.bias[j]);
        let mut b = a;
        let mut fold = a;
        let row = j * l.k;
        for i in 0..l.k {
            let w = i64::from(l.w[row + i])
                .checked_sub(zw)
                .ok_or_else(overflow)?;
            let p = min_x.checked_mul(w).ok_or_else(overflow)?;
            let q = max_x.checked_mul(w).ok_or_else(overflow)?;
            a = a.checked_add(p.min(q)).ok_or_else(overflow)?;
            b = b.checked_add(p.max(q)).ok_or_else(overflow)?;
            let z_term = za.checked_mul(w).ok_or_else(overflow)?;
            fold = fold.checked_sub(z_term).ok_or_else(overflow)?;
        }
        if i32::try_from(fold).is_err() {
            return Err(ImportError::Range {
                layer: index,
                lo: fold,
                hi: fold,
            });
        }
        lo = lo.min(a);
        hi = hi.max(b);
    }
    match (i32::try_from(lo), i32::try_from(hi)) {
        (Ok(lo), Ok(hi)) if hi < i32::MAX => Ok((lo, hi)),
        _ => Err(ImportError::Range {
            layer: index,
            lo,
            hi,
        }),
    }
}

pub(crate) fn layer_table(
    l: &LinearLayer,
    in_range: (i32, i32),
    index: usize,
) -> Result<Vec<i32>, ImportError> {
    let range = acc_range_for(l, in_range, index)?;
    match l.requant {
        LinearRequant::Exact => Ok(Vec::new()),
        LinearRequant::StepTable { s_f32, .. } => {
            if !(s_f32.is_finite() && s_f32 > 0.0) {
                return refuse(format!(
                    "linear layer {index} requant scale {s_f32} is not finite and positive"
                ));
            }
            Ok(thresholds_by(|a| requant_linear(a, l.zy, l.requant), range))
        }
        LinearRequant::Shift { shift, .. } => {
            if shift > 30 {
                return Err(ImportError::Range {
                    layer: index,
                    lo: i64::from(shift),
                    hi: 30,
                });
            }
            Ok(thresholds_by(|a| requant_linear(a, l.zy, l.requant), range))
        }
    }
}

pub(crate) fn push_linear_rom(
    l: &LinearLayer,
    in_range: (i32, i32),
    index: usize,
    rom: &mut Rom,
) -> Result<Bases, ImportError> {
    let t = layer_table(l, in_range, index)?;
    let (w, b) = folded_layer(l);
    let next = rom.words.len() + w.len() + b.len() + t.len();
    if next > MAX_ROM_WORDS {
        return Err(ImportError::RomSize(next));
    }
    let w_at = rom.words.len() as u32;
    rom.words.extend(w.iter().map(|v| *v as u32));
    let b_at = rom.words.len() as u32;
    rom.words.extend(b.iter().map(|v| *v as u32));
    let t_at = rom.words.len() as u32;
    rom.words.extend(t.iter().map(|v| *v as u32));
    let base = Bases {
        w: w_at,
        b: b_at,
        t: t_at,
    };
    rom.stages.push(Some(base));
    rom.tables.push(t);
    Ok(base)
}

pub(crate) fn write_requant_proc(out: &mut String, name: &str, dst: &str, t_base: u32) {
    let mut pw = ProcWriter::start(out, format_args!("{name}"));
    write_requant(&mut pw, dst, t_base);
    pw.finish();
}

pub(crate) fn write_dense_mac(
    pw: &mut ProcWriter<'_>,
    k: usize,
    row_w: &[u32],
    w_base: u32,
    b_addr: u32,
    ins: &[String],
) {
    pw.stmt(format_args!("acc ^= m[{b_addr}]"));
    for i in 0..k {
        if row_w[i] != 0 {
            let a = w_base as usize + i;
            let x = &ins[i];
            let dst = pw.next_stmt();
            let _ = write!(dst, "t ^= m[{a}]; acc += {x} * t; t ^= m[{a}]");
        }
    }
}

pub(crate) fn verify_zero_burn(src: &str) -> Result<recant_mir::ir::Module, ImportError> {
    let show = |ds: Vec<recant_ast::diag::Diagnostic>| {
        let first = ds.first().map(|d| format!("{d:?}")).unwrap_or_default();
        ImportError::Emit(format!("{} diagnostics, first {first}", ds.len()))
    };
    let p = recant_syntax::parse_checked(src).map_err(show)?;
    let (m, map) = recant_mir::lower::lower_mapped(&p).map_err(show)?;
    let c = recant_mir::wf::check(&m).map_err(|e| ImportError::Emit(format!("R-MIR: {e:?}")))?;
    let ds = recant_mir::park::diagnostics(&c, &map);
    if !ds.is_empty() {
        return Err(show(ds));
    }
    let erased_idx = recant_mir::cost::class("erased_bits").unwrap_or(1);
    let costs = recant_mir::cost::infer(&m);
    let main_burn = match &costs.main {
        Ok(events) => events.0[erased_idx],
        Err(why) => {
            return Err(ImportError::Emit(format!(
                "unbounded cost in emitted program: {why:?}"
            )));
        }
    };
    if main_burn != 0 {
        return Err(ImportError::Emit(format!(
            "expected zero burn, got {main_burn} erased bits"
        )));
    }
    Ok(m)
}

fn build_layout(layers: &[LinearLayer]) -> Layout {
    let mut vars = Vec::new();
    let in_len = layers[0].tokens * layers[0].k;
    for i in 0..in_len {
        vars.push(format!("x{i}"));
    }
    let input = 0..vars.len();
    let last = layers.len() - 1;
    for (idx, l) in layers.iter().take(last).enumerate() {
        for j in 0..(l.tokens * l.n) {
            vars.push(format!("h{idx}_{j}"));
        }
    }
    let hidden = input.end..vars.len();
    let out_len = layers[last].tokens * layers[last].n;
    for j in 0..out_len {
        vars.push(format!("y{j}"));
    }
    let output = hidden.end..vars.len();
    vars.extend(["acc".to_string(), "q".to_string(), "t".to_string()]);
    let scratch = output.end..vars.len();
    Layout {
        vars,
        input,
        hidden,
        output,
        scratch,
    }
}

pub(crate) fn validate_linear_chain(
    layers: &[LinearLayer],
    expect_tokens: usize,
) -> Result<usize, ImportError> {
    if layers.is_empty() || expect_tokens == 0 {
        return refuse("empty linear layer chain".to_string());
    }
    let in_i8 = |v: i32| (QMIN..=QMAX).contains(&v);
    let mut total_ops = 0usize;
    for (idx, l) in layers.iter().enumerate() {
        let Some(nk) = l.n.checked_mul(l.k) else {
            return refuse(format!("linear layer {idx} dimensions overflow"));
        };
        if l.tokens != expect_tokens
            || l.k == 0
            || l.n == 0
            || l.w.len() != nk
            || l.bias.len() != l.n
        {
            return refuse(format!("linear layer {idx} has malformed dimensions"));
        }
        let in_ok = l.tokens.checked_mul(l.k).is_some_and(|e| e <= MAX_ELEMENTS);
        let out_ok = l.tokens.checked_mul(l.n).is_some_and(|e| e <= MAX_ELEMENTS);
        if !in_ok || !out_ok {
            return refuse(format!(
                "linear layer {idx} exceeds {MAX_ELEMENTS} elements"
            ));
        }
        if !in_i8(l.za) || !in_i8(l.zw) || !in_i8(l.zy) || l.w.iter().any(|&w| !in_i8(w)) {
            return refuse(format!(
                "linear layer {idx} has weight or zero point outside int8 range -128..=127"
            ));
        }
        let Some(ops) = l.tokens.checked_mul(nk) else {
            return refuse(format!("linear layer {idx} operation count overflows"));
        };
        total_ops = total_ops
            .checked_add(ops)
            .filter(|&sum| sum <= MAX_EMIT_OPS)
            .ok_or_else(|| {
                ImportError::Graph(format!(
                    "linear chain exceeds {MAX_EMIT_OPS} unrolled MAC operations"
                ))
            })?;
        if idx > 0 && layers[idx - 1].n != l.k {
            return refuse(format!(
                "linear layer {idx} expects {} inputs, previous outputs {}",
                l.k,
                layers[idx - 1].n
            ));
        }
    }
    Ok(total_ops)
}

pub(crate) fn emit_layers(
    layers: &[LinearLayer],
    residual: bool,
) -> Result<LinearProgram, ImportError> {
    if layers.is_empty() {
        return refuse("no linear layer".to_string());
    }
    let _ = validate_linear_chain(layers, layers[0].tokens)?;
    let mut rom = Rom {
        words: Vec::new(),
        stages: Vec::with_capacity(layers.len()),
        tables: Vec::with_capacity(layers.len()),
    };
    let mut cur_range = (QMIN, QMAX);
    for (idx, l) in layers.iter().enumerate() {
        push_linear_rom(l, cur_range, idx, &mut rom)?;
        cur_range = match l.requant {
            LinearRequant::StepTable { relu, .. } | LinearRequant::Shift { relu, .. } => {
                let zy = l.zy.clamp(QMIN, QMAX);
                (if relu { zy } else { QMIN }, QMAX)
            }
            LinearRequant::Exact => acc_range_for(l, cur_range, idx)?,
        };
    }
    let layout = build_layout(layers);
    let mut starts = Vec::with_capacity(layers.len() + 2);
    starts.push(0);
    let mut cursor = layers[0].tokens * layers[0].k;
    starts.push(cursor);
    for l in layers {
        cursor += l.tokens * l.n;
        starts.push(cursor);
    }
    let mut out = String::new();
    for chunk in layout.vars.chunks(16) {
        out.push_str(&chunk.join(" "));
        out.push('\n');
    }
    let mut body_procs = String::new();
    for (idx, (l, b)) in layers.iter().zip(&rom.stages).enumerate() {
        let Some(b) = *b else { continue };
        let has_req = !matches!(l.requant, LinearRequant::Exact);
        if has_req {
            write_requant_proc(&mut out, &format!("req{idx}"), "q", b.t);
        }
        let ins = &layout.vars[starts[idx]..starts[idx + 1]];
        let outs = &layout.vars[starts[idx + 1]..starts[idx + 2]];
        let w_slice = &rom.words[b.w as usize..b.w as usize + l.w.len()];
        let mut lpw = ProcWriter::start(&mut body_procs, format_args!("layer{idx}"));
        for tok in 0..l.tokens {
            let tok_in = &ins[tok * l.k..(tok + 1) * l.k];
            let tok_out = &outs[tok * l.n..(tok + 1) * l.n];
            for (j, o) in tok_out.iter().enumerate() {
                let mut mpw = ProcWriter::start(&mut out, format_args!("mac{idx}_{tok}_{j}"));
                let row = &w_slice[j * l.k..(j + 1) * l.k];
                write_dense_mac(
                    &mut mpw,
                    l.k,
                    row,
                    b.w + (j * l.k) as u32,
                    b.b + j as u32,
                    tok_in,
                );
                mpw.finish();
                lpw.stmt(format_args!("call mac{idx}_{tok}_{j}"));
                if has_req {
                    lpw.stmt(format_args!("call req{idx}"));
                    lpw.stmt(format_args!("{o} += q"));
                    lpw.stmt(format_args!("uncall req{idx}"));
                } else {
                    lpw.stmt(format_args!("{o} += acc"));
                }
                lpw.stmt(format_args!("uncall mac{idx}_{tok}_{j}"));
            }
        }
        lpw.finish();
    }
    out.push_str(&body_procs);
    let last = layers.len() - 1;
    let parked: Vec<&str> = layout.vars[layout.hidden.clone()]
        .iter()
        .chain(&layout.vars[layout.scratch.clone()])
        .map(String::as_str)
        .collect();
    out.push_str("\n#[budget(erased_bits <= 0)]");
    let mut infer = ProcWriter::start(&mut out, format_args!("infer"));
    for idx in 0..=last {
        infer.stmt(format_args!("call layer{idx}"));
    }
    for idx in (0..last).rev() {
        infer.stmt(format_args!("uncall layer{idx}"));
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
    Ok(LinearProgram {
        source: out,
        rom,
        layout,
        layers: layers.to_vec(),
        residual,
    })
}
