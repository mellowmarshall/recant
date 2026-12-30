#![doc = "Pure-register `.rc` code generation, CSD/linear lowering, and ZeroBurn verification for ONNX silicon macros."]

use std::fmt::Write as _;

use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_mir::ir::{BinOp, Instr};

use crate::ImportError;
use crate::emit::ProcWriter;
use crate::emit_linear::validate_linear_chain;
use crate::linear::LinearLayer;
use crate::qparams::refuse;
use crate::silicon::{
    MAX_SILICON_LAYERS, MAX_SILICON_TAPS, MAX_SILICON_VARS, SiliconKind, SiliconLowering,
    SiliconOptions, SiliconProgram, SiliconStats,
};
use crate::silicon_check::{check_chain_overflow, csd_terms, reduce_mod_signed};
use crate::silicon_eval::{chain_offsets, folded_silicon_layer};

pub(crate) fn write_relu_proc(out: &mut String, width: usize) {
    let mut pw = ProcWriter::start(out, format_args!("relu_w(x, dst)"));
    if width >= 32 {
        pw.stmt(format_args!("dst += (x & 0x7fffffff) & ((x >> 31) - 1)"));
    } else {
        let full_mask = (1u32 << width) - 1;
        let pos_mask = (1u32 << (width - 1)) - 1;
        let shift = width - 1;
        pw.stmt(format_args!(
            "dst += (x & 0x{pos_mask:x}) & (((x & 0x{full_mask:x}) >> {shift}) - 1)"
        ));
    }
    pw.finish();
}

pub(crate) fn write_bias(
    pw: &mut ProcWriter<'_>,
    dst: &str,
    bias: i32,
    width: usize,
    stats: &mut SiliconStats,
    emitted: &mut bool,
) {
    let b_mod = reduce_mod_signed(bias, width);
    if b_mod == 0 {
        return;
    }
    stats.bias_ops += 1;
    *emitted = true;
    if b_mod < 0 {
        pw.stmt(format_args!("{dst} -= {}", b_mod.unsigned_abs()));
    } else {
        pw.stmt(format_args!("{dst} += {}", b_mod as u32));
    }
}

#[allow(clippy::too_many_arguments)]
fn write_tap(
    pw: &mut ProcWriter<'_>,
    dst: &str,
    src: &str,
    wf: i32,
    width: usize,
    lowering: SiliconLowering,
    stats: &mut SiliconStats,
    emitted: &mut bool,
) {
    stats.total_taps += 1;
    let w_mod = reduce_mod_signed(wf, width);
    if w_mod == 0 {
        stats.zero_taps += 1;
        return;
    }
    let op = if w_mod < 0 { "-=" } else { "+=" };
    let abs = w_mod.unsigned_abs();
    if abs == 1 {
        stats.unit_taps += 1;
        *emitted = true;
        pw.stmt(format_args!("{dst} {op} {src}"));
    } else if abs.is_power_of_two() {
        let sh = abs.trailing_zeros();
        stats.shift_taps += 1;
        *emitted = true;
        pw.stmt(format_args!("{dst} {op} {src} << {sh}"));
    } else {
        match lowering {
            SiliconLowering::Csd => {
                let terms = csd_terms(w_mod, width);
                stats.csd_taps += 1;
                stats.csd_terms += terms.len();
                *emitted = true;
                for (sign, sh) in terms {
                    let term_op = if sign < 0 { "-=" } else { "+=" };
                    if sh == 0 {
                        pw.stmt(format_args!("{dst} {term_op} {src}"));
                    } else {
                        pw.stmt(format_args!("{dst} {term_op} {src} << {sh}"));
                    }
                }
            }
            SiliconLowering::GeneralMul => {
                stats.mul_taps += 1;
                *emitted = true;
                pw.stmt(format_args!("{dst} {op} {src} * {abs}"));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_affine_proc(
    out: &mut String,
    name: &str,
    l: &LinearLayer,
    wf: &[i32],
    bf: &[i32],
    src: &[String],
    dst: &[String],
    width: usize,
    lowering: SiliconLowering,
    stats: &mut SiliconStats,
) {
    let mut pw = ProcWriter::start(out, format_args!("{name}"));
    let mut emitted = false;
    for tok in 0..l.tokens {
        let tout = &dst[tok * l.n..(tok + 1) * l.n];
        for (j, o) in tout.iter().enumerate() {
            write_bias(&mut pw, o, bf[j], width, stats, &mut emitted);
        }
    }
    for round in 0..l.k {
        for tok in 0..l.tokens {
            let tin = &src[tok * l.k..(tok + 1) * l.k];
            let tout = &dst[tok * l.n..(tok + 1) * l.n];
            for (j, o) in tout.iter().enumerate() {
                let i = (j + round) % l.k;
                write_tap(
                    &mut pw,
                    o,
                    &tin[i],
                    wf[j * l.k + i],
                    width,
                    lowering,
                    stats,
                    &mut emitted,
                );
            }
        }
    }
    if !emitted {
        pw.stmt(format_args!("skip"));
    }
    pw.finish();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_layer_proc(
    out: &mut String,
    tag: &str,
    l: &LinearLayer,
    layer_idx: usize,
    (eff_za, eff_zy, relu): (i32, i32, bool),
    src: &[String],
    dst: &[String],
    temps: &[String],
    width: usize,
    lowering: SiliconLowering,
    stats: &mut SiliconStats,
) -> Result<(), ImportError> {
    let (wf, mut bf) = folded_silicon_layer(l, eff_za, layer_idx)?;
    if !relu {
        for b in &mut bf {
            let sum = i64::from(*b) + i64::from(eff_zy);
            *b = i32::try_from(sum).map_err(|_| ImportError::Range {
                layer: layer_idx,
                lo: sum,
                hi: sum,
            })?;
        }
        emit_affine_proc(out, tag, l, &wf, &bf, src, dst, width, lowering, stats);
        return Ok(());
    }
    let pre_name = format!("{tag}_pre");
    let t_slice = &temps[..l.tokens * l.n];
    emit_affine_proc(
        out, &pre_name, l, &wf, &bf, src, t_slice, width, lowering, stats,
    );
    let mut pw = ProcWriter::start(out, format_args!("{tag}"));
    pw.stmt(format_args!("call {pre_name}"));
    for (t_var, d_var) in t_slice.iter().zip(dst) {
        stats.relu_ops += 1;
        pw.stmt(format_args!("call relu_w({t_var}, {d_var})"));
    }
    pw.stmt(format_args!("uncall {pre_name}"));
    let mut bias_emitted = false;
    for d_var in dst {
        write_bias(&mut pw, d_var, eff_zy, width, stats, &mut bias_emitted);
    }
    pw.finish();
    Ok(())
}

pub(crate) fn verify_silicon_source(source: &str, stats: &SiliconStats) -> Result<(), ImportError> {
    let show = |ds: Vec<recant_ast::diag::Diagnostic>| {
        let first = ds.first().map(|d| format!("{d:?}")).unwrap_or_default();
        ImportError::Emit(format!("{} diagnostics, first {first}", ds.len()))
    };
    let prog = recant_syntax::parse_checked(source).map_err(show)?;
    let module = recant_mir::lower::lower(&prog).map_err(show)?;
    recant_mir::wf::check(&module).map_err(|e| ImportError::Emit(format!("R-MIR: {e:?}")))?;
    let erased_idx = recant_mir::cost::class("erased_bits").unwrap_or(1);
    let costs = recant_mir::cost::infer(&module);
    let main_burn = match &costs.main {
        Ok(events) => events.0[erased_idx],
        Err(why) => {
            return Err(ImportError::Emit(format!(
                "unbounded cost in silicon macro: {why:?}"
            )));
        }
    };
    if main_burn != 0 {
        return Err(ImportError::Emit(format!(
            "silicon macro erased {main_burn} bits; expected zero burn"
        )));
    }
    let charge = audit(&module);
    if charge.classification != ChargeClassification::ZeroBurn {
        return Err(ImportError::Emit(format!(
            "silicon macro charge classification is {:?}, expected ZeroBurn",
            charge.classification
        )));
    }
    let mut mul_count = 0usize;
    for instr in module
        .procs
        .iter()
        .chain(std::iter::once(&module.main))
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
    {
        match instr {
            Instr::Mem { .. } => {
                return Err(ImportError::Emit(
                    "silicon macro contains forbidden memory instruction".into(),
                ));
            }
            Instr::Flag { .. } => {
                return Err(ImportError::Emit(
                    "silicon macro contains forbidden flag instruction".into(),
                ));
            }
            Instr::Update { e, .. } if e.any_bin(|op| op == BinOp::Mul) => {
                mul_count += 1;
            }
            _ => {}
        }
    }
    let expected_muls = stats.mul_taps + stats.dynamic_mul_ops;
    if mul_count != expected_muls {
        return Err(ImportError::Emit(format!(
            "silicon macro R-MIR mul count {mul_count} != expected {expected_muls}"
        )));
    }
    Ok(())
}

pub(crate) fn check_bounds(
    layers_count: usize,
    total_taps: usize,
    total_vars: usize,
) -> Result<(), ImportError> {
    if layers_count > MAX_SILICON_LAYERS {
        return Err(ImportError::TooMany {
            what: "silicon layers",
            limit: MAX_SILICON_LAYERS,
        });
    }
    if total_taps > MAX_SILICON_TAPS {
        return Err(ImportError::TooMany {
            what: "silicon matrix taps",
            limit: MAX_SILICON_TAPS,
        });
    }
    if total_vars > MAX_SILICON_VARS {
        return Err(ImportError::TooMany {
            what: "silicon store variables",
            limit: MAX_SILICON_VARS,
        });
    }
    Ok(())
}

pub(crate) fn write_header(out: &mut String, vars: &[String]) {
    for chunk in vars.chunks(16) {
        let _ = writeln!(out, "{}", chunk.join(" "));
    }
}

pub(crate) fn emit_linear(
    layers: &[LinearLayer],
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    opts.validate()?;
    let width = opts.width;
    if layers.is_empty() {
        return refuse("no linear layer".into());
    }
    let total_taps = validate_linear_chain(layers, layers[0].tokens)?;
    let offsets = chain_offsets(layers, width)?;
    let in_len = layers[0].tokens * layers[0].k;
    let last = layers.len() - 1;
    let out_len = layers[last].tokens * layers[last].n;
    let max_relu_temps = layers
        .iter()
        .zip(&offsets)
        .filter(|(_, (_, _, relu))| *relu)
        .map(|(l, _)| l.tokens * l.n)
        .max()
        .unwrap_or(0);
    let mut vars = Vec::new();
    for i in 0..in_len {
        vars.push(format!("x{i}"));
    }
    let input_vars = 0..vars.len();
    let mut zero_vars = Vec::new();
    let mut hidden_spans = Vec::with_capacity(last);
    for (idx, l) in layers.iter().take(last).enumerate() {
        let start = vars.len();
        for j in 0..(l.tokens * l.n) {
            let name = format!("h{idx}_{j}");
            zero_vars.push(name.clone());
            vars.push(name);
        }
        hidden_spans.push(start..vars.len());
    }
    let out_start = vars.len();
    for j in 0..out_len {
        vars.push(format!("y{j}"));
    }
    let output_vars = out_start..vars.len();
    let temp_start = vars.len();
    for j in 0..max_relu_temps {
        let name = format!("t{j}");
        zero_vars.push(name.clone());
        vars.push(name);
    }
    let temp_vars = vars[temp_start..].to_vec();
    check_bounds(layers.len(), total_taps, vars.len())?;
    check_chain_overflow(
        layers,
        &offsets,
        width,
        opts.input_range,
        None,
        opts.lowering,
        opts.overflow,
        true,
        0,
    )?;

    let mut source = String::new();
    write_header(&mut source, &vars);
    if max_relu_temps > 0 {
        write_relu_proc(&mut source, width);
    }
    let mut stats = SiliconStats::default();
    let mut spans: Vec<Vec<String>> = Vec::with_capacity(layers.len() + 1);
    spans.push(vars[input_vars.clone()].to_vec());
    for span in &hidden_spans {
        spans.push(vars[span.clone()].to_vec());
    }
    spans.push(vars[output_vars.clone()].to_vec());
    for (idx, (l, &off)) in layers.iter().zip(&offsets).enumerate() {
        emit_layer_proc(
            &mut source,
            &format!("layer{idx}"),
            l,
            idx,
            off,
            &spans[idx],
            &spans[idx + 1],
            &temp_vars,
            width,
            opts.lowering,
            &mut stats,
        )?;
    }
    let mut main = ProcWriter::start(&mut source, format_args!("main"));
    for idx in 0..=last {
        main.stmt(format_args!("call layer{idx}"));
    }
    for idx in (0..last).rev() {
        main.stmt(format_args!("uncall layer{idx}"));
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
        kind: SiliconKind::Linear(layers.to_vec()),
    })
}
