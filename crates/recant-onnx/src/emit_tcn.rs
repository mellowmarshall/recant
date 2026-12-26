//! Bennett compute-copy-uncompute zero-burn R-MIR lowering for quantized causal
//! dilated 1D TCN stream classifiers.

use crate::emit::{Bases, Layout, MAX_ROM_WORDS, ProcWriter, Rom, write_requant};
use crate::emit_linear::write_requant_proc;
use crate::requant::{QMAX, QMIN, thresholds_by};
use crate::tcn::{TcnError, TcnGeometry, TcnHeadRequant, TcnLayer, TcnStreamSpec};
use crate::tcn_parked::WeightBank;
use recant_mir::ir::{FlagOp, Instr, Module};
use std::fmt::Write;

/// Verified zero-burn reversible program lowered from a [`TcnStreamSpec`].
#[derive(Clone, Debug, PartialEq)]
pub struct TcnProgram {
    /// Native Recant `.rc` source with Bennett compute-copy-uncompute scheduling.
    pub source: String,
    /// Read-only Tier 2 ROM holding folded weights, biases, step tables, and residual LUTs.
    pub rom: Rom,
    /// Store layout separating input window, hidden activations, `out_class`, and scratch scalars.
    pub layout: Layout,
    /// Validated classifier specification.
    pub spec: TcnStreamSpec,
    /// Validated geometry and Landauer horizon metrics.
    pub geometry: TcnGeometry,
    /// Static `Burn`/`Unburn` instruction count across the lowered R-MIR module (always 0).
    pub static_burn_ops: usize,
    /// Statically inferred worst-case erased bits for `main` (always 0).
    pub static_erased_bits: u64,
}

impl TcnProgram {
    /// Parse and lower the verified `.rc` source into an R-MIR [`Module`].
    pub fn lowered_module(&self) -> Result<Module, TcnError> {
        lower_source(&self.source)
    }
}

pub(crate) fn lower_source(source: &str) -> Result<Module, TcnError> {
    let ast = recant_syntax::parse_checked(source)
        .map_err(|ds| TcnError::Emit(format!("parse_checked failed: {ds:?}")))?;
    recant_mir::lower::lower(&ast)
        .map_err(|ds| TcnError::Emit(format!("R-MIR lowering failed: {ds:?}")))
}

struct LayerRom {
    bases: Bases,
    res_lut: Option<u32>,
}

struct HeadRom {
    bases: Bases,
    has_table: bool,
}

fn push_words(rom: &mut Rom, vals: &[i32]) -> Result<u32, TcnError> {
    let next = rom.words.len().saturating_add(vals.len());
    if next > MAX_ROM_WORDS {
        return Err(TcnError::LimitExceeded {
            what: "ROM words",
            actual: next,
            limit: MAX_ROM_WORDS,
        });
    }
    let at = rom.words.len() as u32;
    rom.words.extend(vals.iter().map(|&v| v as u32));
    Ok(at)
}

fn push_layer_rom(
    layer: &TcnLayer,
    window_len: usize,
    layer_idx: usize,
    rom: &mut Rom,
) -> Result<LayerRom, TcnError> {
    let range = layer.acc_range(window_len, layer_idx)?;
    let table = thresholds_by(|acc| layer.requant.apply(acc, layer.relu), range);
    let zw = layer.requant.weight_zero();
    let za = i64::from(layer.requant.input_zero());
    let w_shifted: Vec<i32> = layer.weights.iter().map(|&w| i32::from(w) - zw).collect();
    let mut b_folded = Vec::with_capacity(layer.out_channels * window_len);
    for oc in 0..layer.out_channels {
        for pos in 0..window_len {
            let mut sum = 0i64;
            layer.for_each_causal_tap(window_len, oc, pos, |_, wi| {
                sum += i64::from(w_shifted[wi]);
            });
            b_folded.push((i64::from(layer.biases[oc]) - za * sum) as i32);
        }
    }
    let w_at = push_words(rom, &w_shifted)?;
    let b_at = push_words(rom, &b_folded)?;
    let t_at = push_words(rom, &table)?;
    let res_lut = if layer.residual {
        let z = layer.requant.output_zero();
        let lut: Vec<i32> = (-256..=254).map(|s| (s - z).clamp(QMIN, QMAX)).collect();
        Some(push_words(rom, &lut)?)
    } else {
        None
    };
    let bases = Bases {
        w: w_at,
        b: b_at,
        t: t_at,
    };
    rom.stages.push(Some(bases));
    rom.tables.push(table);
    Ok(LayerRom { bases, res_lut })
}

fn push_pool_rom(spec: &TcnStreamSpec, rom: &mut Rom) -> Result<u32, TcnError> {
    let raw_range = (QMIN * spec.window_len as i32, QMAX * spec.window_len as i32);
    let table = thresholds_by(
        |raw_sum| spec.pool.eval_raw_sum(raw_sum, spec.window_len),
        raw_range,
    );
    let t_at = push_words(rom, &table)?;
    rom.stages.push(Some(Bases {
        w: t_at,
        b: t_at,
        t: t_at,
    }));
    rom.tables.push(table);
    Ok(t_at)
}

fn push_head_rom(spec: &TcnStreamSpec, rom: &mut Rom) -> Result<HeadRom, TcnError> {
    let head = &spec.head;
    let range = head.acc_range()?;
    let zw = head.requant.weight_zero();
    let za = i64::from(head.requant.input_zero());
    let w_shifted: Vec<i32> = head.weights.iter().map(|&w| i32::from(w) - zw).collect();
    let mut b_folded = Vec::with_capacity(head.num_classes);
    for cls in 0..head.num_classes {
        let row = cls * head.in_channels;
        let sum: i64 = (0..head.in_channels)
            .map(|i| i64::from(w_shifted[row + i]))
            .sum();
        b_folded.push((i64::from(head.biases[cls]) - za * sum) as i32);
    }
    let w_at = push_words(rom, &w_shifted)?;
    let b_at = push_words(rom, &b_folded)?;
    let (t_at, table, has_table) = match head.requant {
        TcnHeadRequant::Exact { .. } => (b_at, Vec::new(), false),
        _ => {
            let table = thresholds_by(|acc| head.requant.apply(acc), range);
            let at = push_words(rom, &table)?;
            (at, table, true)
        }
    };
    let bases = Bases {
        w: w_at,
        b: b_at,
        t: t_at,
    };
    rom.stages.push(Some(bases));
    rom.tables.push(table);
    Ok(HeadRom { bases, has_table })
}

fn build_layout(
    spec: &TcnStreamSpec,
) -> (
    Layout,
    Vec<std::ops::Range<usize>>,
    std::ops::Range<usize>,
    std::ops::Range<usize>,
) {
    let in_len = spec.in_channels * spec.window_len;
    let mut vars: Vec<String> = (0..in_len).map(|i| format!("x{i}")).collect();
    let input = 0..vars.len();
    let mut stage_ranges = Vec::with_capacity(spec.layers.len() + 1);
    stage_ranges.push(input.clone());
    for (idx, layer) in spec.layers.iter().enumerate() {
        let start = vars.len();
        let len = layer.out_channels * spec.window_len;
        vars.extend((0..len).map(|j| format!("h{idx}_{j}")));
        stage_ranges.push(start..vars.len());
    }
    let pool_start = vars.len();
    vars.extend((0..spec.head.in_channels).map(|c| format!("p{c}")));
    let pool_range = pool_start..vars.len();
    let logits_start = vars.len();
    vars.extend((0..spec.head.num_classes).map(|k| format!("lg{k}")));
    let logits_range = logits_start..vars.len();
    let hidden = input.end..vars.len();
    let out_start = vars.len();
    vars.push("out_class".to_string());
    let output = out_start..vars.len();
    let scratch_start = vars.len();
    vars.extend(["acc".to_string(), "q".to_string(), "t".to_string()]);
    let scratch = scratch_start..vars.len();
    let layout = Layout {
        vars,
        input,
        hidden,
        output,
        scratch,
    };
    (layout, stage_ranges, pool_range, logits_range)
}

fn write_argmax_cond(out: &mut String, logits: &[String], cls: usize) {
    let mut first = true;
    for (other, var) in logits.iter().enumerate() {
        if other == cls {
            continue;
        }
        if !first {
            out.push_str(" & ");
        }
        first = false;
        let op = if other < cls { ">$" } else { ">=$" };
        let _ = write!(out, "({} {op} {var})", logits[cls]);
    }
}

fn verify_rmir_zero_burn(module: &Module) -> Result<(usize, u64), TcnError> {
    let checked = recant_mir::wf::check(module)
        .map_err(|err| TcnError::Emit(format!("R-MIR wf::check failed: {err:?}")))?;
    recant_mir::park::check(&checked)
        .map_err(|err| TcnError::Emit(format!("R-MIR park check failed: {err:?}")))?;
    let burn_ops = module
        .procs
        .iter()
        .chain([&module.main])
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .filter(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Burn | FlagOp::Unburn,
                    ..
                }
            )
        })
        .count();
    if burn_ops != 0 {
        return Err(TcnError::Emit(format!(
            "expected zero Burn instructions, found {burn_ops}"
        )));
    }
    let erased_idx = recant_mir::cost::class("erased_bits").expect("R-MIR erased bits class");
    let cost = recant_mir::cost::infer(module)
        .main
        .map_err(|why| TcnError::Emit(format!("unbounded static cost in lowered TCN: {why:?}")))?;
    let erased_bits = cost.0[erased_idx];
    if erased_bits != 0 {
        return Err(TcnError::Emit(format!(
            "expected 0 static erased_bits, got {erased_bits}"
        )));
    }
    Ok((burn_ops, erased_bits))
}

fn write_tap(
    pw: &mut ProcWriter<'_>,
    bank: Option<&mut WeightBank>,
    x: &str,
    a: usize,
    weight: u32,
) {
    if let Some(bank) = bank {
        bank.write_tap(pw, x, a, weight);
    } else if weight != 0 {
        pw.stmt(format_args!("t ^= m[{a}]; acc += {x} * t; t ^= m[{a}]"));
    }
}

pub(crate) fn emit_classifier(
    spec: &TcnStreamSpec,
    rom: &mut Rom,
    prefix: &str,
    mut bank: Option<&mut WeightBank>,
) -> Result<(Layout, String), TcnError> {
    let mut layer_roms = Vec::with_capacity(spec.layers.len());
    for (idx, layer) in spec.layers.iter().enumerate() {
        layer_roms.push(push_layer_rom(layer, spec.window_len, idx, rom)?);
    }
    let pool_t = push_pool_rom(spec, rom)?;
    let head_rom = push_head_rom(spec, rom)?;
    let (mut layout, stage_ranges, pool_range, logits_range) = build_layout(spec);
    for name in &mut layout.vars[..layout.scratch.start] {
        name.insert_str(0, prefix);
    }
    let mut helpers = String::new();
    let mut forward_body = String::new();
    let mut fpw = ProcWriter::start(
        &mut forward_body,
        format_args!("{prefix}tcn_forward_logits"),
    );
    for (idx, (layer, lrom)) in spec.layers.iter().zip(&layer_roms).enumerate() {
        write_requant_proc(
            &mut helpers,
            &format!("{prefix}tcn_req_{idx}"),
            "q",
            lrom.bases.t,
        );
        let in_vars = &layout.vars[stage_ranges[idx].clone()];
        let out_vars = &layout.vars[stage_ranges[idx + 1].clone()];
        let w_base = lrom.bases.w as usize;
        let w_slice = &rom.words[w_base..w_base + layer.weights.len()];
        for oc in 0..layer.out_channels {
            for pos in 0..spec.window_len {
                let j = oc * spec.window_len + pos;
                let mut mpw =
                    ProcWriter::start(&mut helpers, format_args!("{prefix}tcn_mac_{idx}_{j}"));
                mpw.stmt(format_args!("acc ^= m[{}]", lrom.bases.b as usize + j));
                layer.for_each_causal_tap(spec.window_len, oc, pos, |xi, wi| {
                    write_tap(
                        &mut mpw,
                        bank.as_deref_mut(),
                        &in_vars[xi],
                        w_base + wi,
                        w_slice[wi],
                    );
                });
                mpw.finish();
                fpw.stmt(format_args!("call {prefix}tcn_mac_{idx}_{j}"));
                fpw.stmt(format_args!("call {prefix}tcn_req_{idx}"));
                let dst = &out_vars[j];
                if let Some(lut_base) = lrom.res_lut {
                    let skip = &in_vars[j];
                    let addr = lut_base + 256;
                    fpw.stmt(format_args!("q += {skip}"));
                    fpw.stmt(format_args!("{dst} ^= m[{addr} + q]"));
                    fpw.stmt(format_args!("q -= {skip}"));
                } else {
                    fpw.stmt(format_args!("{dst} += q"));
                }
                fpw.stmt(format_args!("uncall {prefix}tcn_req_{idx}"));
                fpw.stmt(format_args!("uncall {prefix}tcn_mac_{idx}_{j}"));
            }
        }
    }
    write_requant_proc(&mut helpers, &format!("{prefix}tcn_pool_req"), "q", pool_t);
    let last_vars = &layout.vars[stage_ranges[spec.layers.len()].clone()];
    let pool_vars = &layout.vars[pool_range];
    for (c, pv) in pool_vars.iter().enumerate() {
        let mut mpw = ProcWriter::start(&mut helpers, format_args!("{prefix}tcn_pool_mac_{c}"));
        let base = c * spec.window_len;
        for pos in 0..spec.window_len {
            mpw.stmt(format_args!("acc += {}", last_vars[base + pos]));
        }
        mpw.finish();
        fpw.stmt(format_args!("call {prefix}tcn_pool_mac_{c}"));
        fpw.stmt(format_args!("call {prefix}tcn_pool_req"));
        fpw.stmt(format_args!("{pv} += q"));
        fpw.stmt(format_args!("uncall {prefix}tcn_pool_req"));
        fpw.stmt(format_args!("uncall {prefix}tcn_pool_mac_{c}"));
    }
    if head_rom.has_table {
        let mut rpw = ProcWriter::start(&mut helpers, format_args!("{prefix}tcn_head_req"));
        write_requant(&mut rpw, "q", head_rom.bases.t);
        rpw.finish();
    }
    let logit_vars = &layout.vars[logits_range];
    let hw_base = head_rom.bases.w as usize;
    let hw_slice = &rom.words[hw_base..hw_base + spec.head.weights.len()];
    for (cls, lv) in logit_vars.iter().enumerate() {
        let mut mpw = ProcWriter::start(&mut helpers, format_args!("{prefix}tcn_head_mac_{cls}"));
        mpw.stmt(format_args!(
            "acc ^= m[{}]",
            head_rom.bases.b as usize + cls
        ));
        let row = cls * spec.head.in_channels;
        for (i, pv) in pool_vars.iter().enumerate() {
            write_tap(
                &mut mpw,
                bank.as_deref_mut(),
                pv,
                hw_base + row + i,
                hw_slice[row + i],
            );
        }
        mpw.finish();
        fpw.stmt(format_args!("call {prefix}tcn_head_mac_{cls}"));
        if head_rom.has_table {
            fpw.stmt(format_args!("call {prefix}tcn_head_req"));
            fpw.stmt(format_args!("{lv} += q"));
            fpw.stmt(format_args!("uncall {prefix}tcn_head_req"));
        } else {
            fpw.stmt(format_args!("{lv} += acc"));
        }
        fpw.stmt(format_args!("uncall {prefix}tcn_head_mac_{cls}"));
    }
    fpw.finish();
    let mut argmax_proc = String::new();
    let mut apw = ProcWriter::start(&mut argmax_proc, format_args!("{prefix}tcn_argmax_copy"));
    let mut cond = String::new();
    for cls in 1..logit_vars.len() {
        cond.clear();
        write_argmax_cond(&mut cond, logit_vars, cls);
        apw.stmt(format_args!(
            "if {cond} then {prefix}out_class ^= {cls} else skip fi {cond}"
        ));
    }
    apw.finish();
    helpers.push_str(&forward_body);
    helpers.push_str(&argmax_proc);
    Ok((layout, helpers))
}

/// Lower a validated [`TcnStreamSpec`] into a verified zero-burn Bennett
/// compute-copy-uncompute R-MIR program (`tcn_forward_logits` -> `tcn_argmax_copy`
/// -> `uncall tcn_forward_logits`).
pub fn lower_tcn(spec: &TcnStreamSpec) -> Result<TcnProgram, TcnError> {
    build_tcn(spec, None).map(|(program, _)| program)
}

pub(crate) fn build_tcn(
    spec: &TcnStreamSpec,
    mut bank: Option<&mut WeightBank>,
) -> Result<(TcnProgram, Module), TcnError> {
    let mut geometry = spec.validate()?;
    let mut rom = Rom {
        words: Vec::new(),
        stages: Vec::with_capacity(spec.layers.len() + 2),
        tables: Vec::with_capacity(spec.layers.len() + 2),
    };
    let (mut layout, helpers) = emit_classifier(spec, &mut rom, "", bank.as_deref_mut())?;
    let scalars = layout.scratch.clone();
    if let Some(weights) = &bank {
        weights.declare(&mut layout.vars)?;
        layout.scratch.end = layout.vars.len();
        geometry.store_words = layout.vars.len();
    }
    let mut out = String::new();
    for chunk in layout.vars.chunks(16) {
        out.push_str(&chunk.join(" "));
        out.push('\n');
    }
    out.push_str(&helpers);
    if let Some(weights) = &bank {
        weights.write_loader(&mut out);
    }
    out.push_str("\n#[budget(erased_bits <= 0)]");
    let mut infer = ProcWriter::start(&mut out, format_args!("infer"));
    infer.stmt(format_args!("call tcn_forward_logits"));
    infer.stmt(format_args!("call tcn_argmax_copy"));
    infer.stmt(format_args!("uncall tcn_forward_logits"));
    for v in &layout.vars[layout.hidden.clone()] {
        infer.stmt(format_args!("if ({v} == 0) then skip else skip fi 1"));
    }
    for v in &layout.vars[scalars.clone()] {
        infer.stmt(format_args!("parkz {v}"));
    }
    infer.finish();
    let mut main = ProcWriter::start(&mut out, format_args!("main"));
    if bank.is_some() {
        main.stmt(format_args!("call tcn_load"));
    }
    main.stmt(format_args!("call infer"));
    if bank.is_some() {
        main.stmt(format_args!("uncall tcn_load"));
    }
    for v in &layout.vars[scalars] {
        main.stmt(format_args!("wakez {v}"));
    }
    main.finish();
    let module = lower_source(&out)?;
    let (static_burn_ops, static_erased_bits) = verify_rmir_zero_burn(&module)?;
    Ok((
        TcnProgram {
            source: out,
            rom,
            layout,
            spec: spec.clone(),
            geometry,
            static_burn_ops,
            static_erased_bits,
        },
        module,
    ))
}
