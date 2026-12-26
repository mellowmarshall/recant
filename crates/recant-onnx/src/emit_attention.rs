#![doc = "Zero-burn reversible Recant emitter for quantized scaled dot-product attention."]

use crate::ImportError;
use crate::attention::{
    ATTN_SCALE, ATTN_SHIFT, AttnConfig, AttnProgram, AttnSpec, LUT_SIZE, SelfAttnBlock,
    check_attn_bounds, check_self_attn,
};
use crate::emit::{Bases, Layout, MAX_ROM_WORDS, ProcWriter, Rom};
use crate::emit_conv::write_select;
use crate::emit_linear::{push_linear_rom, verify_zero_burn, write_dense_mac, write_requant_proc};
use crate::linear::{LinearLayer, LinearRequant};
use crate::requant::{QMAX, QMIN};
use crate::transformer_parked_emit::WeightBank;
use recant_mir::ir::Module;
use std::fmt::Write;

fn shifted_var(var: &str, zero: i32) -> String {
    match zero {
        0 => var.to_string(),
        z if z > 0 => format!("({var} - {z})"),
        z => format!("({var} + {})", -z),
    }
}

pub(crate) fn push_lut_rom(cfg: &AttnConfig, rom: &mut Rom) -> Result<u32, ImportError> {
    let next = rom.words.len() + cfg.lut.table.len();
    if next > MAX_ROM_WORDS {
        return Err(ImportError::RomSize(next));
    }
    let base = rom.words.len() as u32;
    rom.words.extend(cfg.lut.table.iter().map(|v| *v as u32));
    rom.stages.push(Some(Bases {
        w: base,
        b: base,
        t: base,
    }));
    rom.tables.push(cfg.lut.table.clone());
    Ok(base)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_proj(
    macs: &mut String,
    procs: &mut String,
    tag: &str,
    l: &LinearLayer,
    b: Bases,
    rom: &Rom,
    ins: &[String],
    outs: &[String],
    residual: bool,
    bank: Option<&mut WeightBank>,
) {
    let has_req = !matches!(l.requant, LinearRequant::Exact);
    if has_req {
        write_requant_proc(macs, &format!("{tag}_req"), "q", b.t);
    }
    let w_slice = &rom.words[b.w as usize..b.w as usize + l.w.len()];
    let weights = bank.map(|bank| bank.projection(macs, tag, b.w, w_slice));
    let mut ppw = ProcWriter::start(procs, format_args!("{tag}_proj"));
    if let Some(weights) = &weights {
        weights.load(&mut ppw, tag, "call");
    }
    for tok in 0..l.tokens {
        let tin = &ins[tok * l.k..(tok + 1) * l.k];
        let tout = &outs[tok * l.n..(tok + 1) * l.n];
        for (j, o) in tout.iter().enumerate() {
            let mut mpw = ProcWriter::start(macs, format_args!("{tag}_mac_{tok}_{j}"));
            let row = &w_slice[j * l.k..(j + 1) * l.k];
            let bias = b.b + j as u32;
            if let Some(weights) = &weights {
                weights.write_mac(&mut mpw, bias, j * l.k, tin);
            } else {
                write_dense_mac(&mut mpw, l.k, row, b.w + (j * l.k) as u32, bias, tin);
            }
            mpw.finish();
            ppw.stmt(format_args!("call {tag}_mac_{tok}_{j}"));
            if has_req {
                ppw.stmt(format_args!("call {tag}_req"));
                ppw.stmt(format_args!("{o} += q"));
                if residual {
                    crate::emit_multi_head::wrap_byte(&mut ppw, o);
                }
                ppw.stmt(format_args!("uncall {tag}_req"));
            } else {
                ppw.stmt(format_args!("{o} += acc"));
            }
            ppw.stmt(format_args!("uncall {tag}_mac_{tok}_{j}"));
        }
    }
    if let Some(weights) = &weights {
        weights.load(&mut ppw, tag, "uncall");
    }
    ppw.finish();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_attn_core(
    macs: &mut String,
    procs: &mut String,
    tag: &str,
    cfg: &AttnConfig,
    lut_base: u32,
    q_vars: &[String],
    k_vars: &[String],
    v_vars: &[String],
    out_vars: &[String],
) {
    let s_names: Vec<String> = (0..cfg.seq_len).map(|j| format!("as{j}")).collect();
    let s_refs: Vec<&str> = s_names.iter().map(String::as_str).collect();
    let mut sm_pw = ProcWriter::start(procs, format_args!("{tag}_softmax"));
    let mut cond = String::new();
    write_select(&mut sm_pw, "amx", &s_refs, &mut cond);
    let last_addr = lut_base + (LUT_SIZE as u32 - 1);
    for (j, sj) in s_names.iter().enumerate() {
        sm_pw.stmt(format_args!("ad += amx"));
        sm_pw.stmt(format_args!("ad -= {sj}"));
        sm_pw.stmt(format_args!(
            "if (ad < {LUT_SIZE}) then ae{j} ^= m[{lut_base} + ad] else ae{j} ^= m[{last_addr}] fi (ad < {LUT_SIZE})"
        ));
        sm_pw.stmt(format_args!("ad += {sj}"));
        sm_pw.stmt(format_args!("ad -= amx"));
    }
    for j in 0..cfg.seq_len {
        sm_pw.stmt(format_args!("az += ae{j}"));
    }
    for j in 0..cfg.seq_len {
        sm_pw.stmt(format_args!("aa{j} += (ae{j} * {ATTN_SCALE}) / az"));
    }
    sm_pw.finish();
    for c in 0..cfg.d_v {
        let mut vpw = ProcWriter::start(macs, format_args!("{tag}_vmac_{c}"));
        for j in 0..cfg.seq_len {
            let vv = shifted_var(&v_vars[j * cfg.d_v + c], cfg.zv);
            vpw.stmt(format_args!("acc += aa{j} * {vv}"));
        }
        vpw.finish();
    }
    let half = 1i32 << (ATTN_SHIFT - 1);
    for i in 0..cfg.seq_len {
        let mut sc_pw = ProcWriter::start(procs, format_args!("{tag}_score_{i}"));
        for j in 0..cfg.seq_len {
            let mut dpw = ProcWriter::start(macs, format_args!("{tag}_dot_{i}_{j}"));
            for u in 0..cfg.d_k {
                let qv = shifted_var(&q_vars[i * cfg.d_k + u], cfg.zq);
                let kv = shifted_var(&k_vars[j * cfg.d_k + u], cfg.zk);
                dpw.stmt(format_args!("acc += {qv} * {kv}"));
            }
            dpw.finish();
            sc_pw.stmt(format_args!("call {tag}_dot_{i}_{j}"));
            let out_s = sc_pw.next_stmt();
            match (cfg.scale.mul, cfg.scale.shift) {
                (1, 0) => {
                    let _ = write!(out_s, "as{j} += acc");
                }
                (1, sh) => {
                    let _ = write!(out_s, "as{j} += acc >>$ {sh}");
                }
                (m, 0) => {
                    let _ = write!(out_s, "as{j} += acc * {m}");
                }
                (m, sh) => {
                    let _ = write!(out_s, "as{j} += (acc * {m}) >>$ {sh}");
                }
            }
            sc_pw.stmt(format_args!("uncall {tag}_dot_{i}_{j}"));
        }
        sc_pw.finish();
        let mut vp = ProcWriter::start(procs, format_args!("{tag}_val_{i}"));
        for c in 0..cfg.d_v {
            let dst = &out_vars[i * cfg.d_v + c];
            vp.stmt(format_args!("call {tag}_vmac_{c}"));
            let out_s = vp.next_stmt();
            match cfg.zv {
                0 => {
                    let _ = write!(out_s, "{dst} += (acc + {half}) >>$ {ATTN_SHIFT}");
                }
                z if z > 0 => {
                    let _ = write!(out_s, "{dst} += ((acc + {half}) >>$ {ATTN_SHIFT}) + {z}");
                }
                z => {
                    let _ = write!(out_s, "{dst} += ((acc + {half}) >>$ {ATTN_SHIFT}) - {}", -z);
                }
            }
            vp.stmt(format_args!("uncall {tag}_vmac_{c}"));
        }
        vp.finish();
    }
}

pub(crate) fn push_rows(vars: &mut Vec<String>, seq_len: usize) {
    for prefix in ["as", "ae", "aa"] {
        vars.extend((0..seq_len).map(|j| format!("{prefix}{j}")));
    }
}

pub(crate) fn push_scalars(vars: &mut Vec<String>, with_q: bool) {
    vars.extend(["amx", "az", "acc", "ad"].map(String::from));
    if with_q {
        vars.extend(["q", "t"].map(String::from));
    }
}

fn push_attn_scratch(vars: &mut Vec<String>, seq_len: usize, with_q: bool) {
    push_rows(vars, seq_len);
    push_scalars(vars, with_q);
}

pub(crate) fn finish_program(
    vars: &[String],
    macs: &str,
    procs: &str,
    infer_stmts: &[String],
    parked: &[&str],
    loader: Option<&str>,
) -> Result<(String, Module), ImportError> {
    let mut out = String::new();
    for chunk in vars.chunks(16) {
        out.push_str(&chunk.join(" "));
        out.push('\n');
    }
    out.push_str(macs);
    out.push_str(procs);
    out.push_str("\n#[budget(erased_bits <= 0)]");
    let mut infer = ProcWriter::start(&mut out, format_args!("infer"));
    for s in infer_stmts {
        infer.stmt(format_args!("{s}"));
    }
    for v in parked {
        infer.stmt(format_args!("parkz {v}"));
    }
    infer.finish();
    let mut main = ProcWriter::start(&mut out, format_args!("main"));
    if let Some(name) = loader {
        main.stmt(format_args!("call {name}"));
    }
    main.stmt(format_args!("call infer"));
    for v in parked {
        main.stmt(format_args!("wakez {v}"));
    }
    if let Some(name) = loader {
        main.stmt(format_args!("uncall {name}"));
    }
    main.finish();
    let module = verify_zero_burn(&out)?;
    Ok((out, module))
}

fn lower_qkv(cfg: &AttnConfig) -> Result<AttnProgram, ImportError> {
    check_attn_bounds(cfg)?;
    let mut rom = Rom {
        words: Vec::new(),
        stages: Vec::new(),
        tables: Vec::new(),
    };
    let lut_base = push_lut_rom(cfg, &mut rom)?;
    let (q_len, v_len) = (cfg.seq_len * cfg.d_k, cfg.seq_len * cfg.d_v);
    let mut vars: Vec<String> = (0..q_len)
        .map(|i| format!("qi{i}"))
        .chain((0..q_len).map(|i| format!("ki{i}")))
        .chain((0..v_len).map(|i| format!("vi{i}")))
        .collect();
    let input = 0..vars.len();
    let hidden = input.end..input.end;
    vars.extend((0..v_len).map(|i| format!("y{i}")));
    let output = hidden.end..vars.len();
    push_attn_scratch(&mut vars, cfg.seq_len, false);
    let scratch = output.end..vars.len();
    let layout = Layout {
        vars,
        input,
        hidden,
        output: output.clone(),
        scratch: scratch.clone(),
    };
    let (mut macs, mut procs) = (String::new(), String::new());
    emit_attn_core(
        &mut macs,
        &mut procs,
        "attn",
        cfg,
        lut_base,
        &layout.vars[0..q_len],
        &layout.vars[q_len..2 * q_len],
        &layout.vars[2 * q_len..2 * q_len + v_len],
        &layout.vars[output],
    );
    let mut infer_stmts = Vec::with_capacity(cfg.seq_len * 5);
    for i in 0..cfg.seq_len {
        infer_stmts.extend([
            format!("call attn_score_{i}"),
            "call attn_softmax".into(),
            format!("call attn_val_{i}"),
            "uncall attn_softmax".into(),
            format!("uncall attn_score_{i}"),
        ]);
    }
    let parked: Vec<&str> = layout.vars[scratch].iter().map(String::as_str).collect();
    let (source, _) = finish_program(&layout.vars, &macs, &procs, &infer_stmts, &parked, None)?;
    Ok(AttnProgram {
        source,
        rom,
        layout,
        spec: AttnSpec::Qkv(cfg.clone()),
    })
}

fn lower_self_attn(block: &SelfAttnBlock) -> Result<AttnProgram, ImportError> {
    check_self_attn(block)?;
    let cfg = &block.attn;
    let mut rom = Rom {
        words: Vec::new(),
        stages: Vec::new(),
        tables: Vec::new(),
    };
    let bq = push_linear_rom(&block.wq, (QMIN, QMAX), 0, &mut rom)?;
    let bk = push_linear_rom(&block.wk, (QMIN, QMAX), 1, &mut rom)?;
    let bv = push_linear_rom(&block.wv, (QMIN, QMAX), 2, &mut rom)?;
    let lut_base = push_lut_rom(cfg, &mut rom)?;
    let bo = match &block.wo {
        Some(wo) => Some(push_linear_rom(wo, (QMIN, QMAX), 4, &mut rom)?),
        None => None,
    };
    let (in_len, q_len, v_len) = (
        block.wq.tokens * block.wq.k,
        cfg.seq_len * cfg.d_k,
        cfg.seq_len * cfg.d_v,
    );
    let out_len = block.wo.as_ref().map_or(v_len, |wo| wo.tokens * wo.n);
    let mut vars: Vec<String> = (0..in_len).map(|i| format!("x{i}")).collect();
    let input = 0..vars.len();
    let q_start = vars.len();
    vars.extend((0..q_len).map(|i| format!("hq{i}")));
    let k_start = vars.len();
    vars.extend((0..q_len).map(|i| format!("hk{i}")));
    let v_start = vars.len();
    vars.extend((0..v_len).map(|i| format!("hv{i}")));
    let ctx_start = vars.len();
    if block.wo.is_some() {
        vars.extend((0..v_len).map(|i| format!("hc{i}")));
    }
    let hidden = input.end..vars.len();
    vars.extend((0..out_len).map(|i| format!("y{i}")));
    let output = hidden.end..vars.len();
    push_attn_scratch(&mut vars, cfg.seq_len, true);
    let scratch = output.end..vars.len();
    let layout = Layout {
        vars,
        input: input.clone(),
        hidden: hidden.clone(),
        output: output.clone(),
        scratch: scratch.clone(),
    };
    let (x_v, q_v, k_v, v_v) = (
        &layout.vars[input],
        &layout.vars[q_start..k_start],
        &layout.vars[k_start..v_start],
        &layout.vars[v_start..ctx_start],
    );
    let ctx_v = if block.wo.is_some() {
        &layout.vars[ctx_start..hidden.end]
    } else {
        &layout.vars[output.clone()]
    };
    let (mut macs, mut procs) = (String::new(), String::new());
    emit_proj(
        &mut macs, &mut procs, "wq", &block.wq, bq, &rom, x_v, q_v, false, None,
    );
    emit_proj(
        &mut macs, &mut procs, "wk", &block.wk, bk, &rom, x_v, k_v, false, None,
    );
    emit_proj(
        &mut macs, &mut procs, "wv", &block.wv, bv, &rom, x_v, v_v, false, None,
    );
    emit_attn_core(
        &mut macs, &mut procs, "attn", cfg, lut_base, q_v, k_v, v_v, ctx_v,
    );
    if let (Some(wo), Some(b)) = (&block.wo, bo) {
        emit_proj(
            &mut macs,
            &mut procs,
            "wo",
            wo,
            b,
            &rom,
            ctx_v,
            &layout.vars[output],
            false,
            None,
        );
    }
    let mut infer_stmts = vec![
        "call wq_proj".into(),
        "call wk_proj".into(),
        "call wv_proj".into(),
    ];
    for i in 0..cfg.seq_len {
        infer_stmts.extend([
            format!("call attn_score_{i}"),
            "call attn_softmax".into(),
            format!("call attn_val_{i}"),
            "uncall attn_softmax".into(),
            format!("uncall attn_score_{i}"),
        ]);
    }
    if block.wo.is_some() {
        infer_stmts.push("call wo_proj".into());
        for i in (0..cfg.seq_len).rev() {
            infer_stmts.extend([
                format!("call attn_score_{i}"),
                "call attn_softmax".into(),
                format!("uncall attn_val_{i}"),
                "uncall attn_softmax".into(),
                format!("uncall attn_score_{i}"),
            ]);
        }
    }
    infer_stmts.extend([
        "uncall wv_proj".into(),
        "uncall wk_proj".into(),
        "uncall wq_proj".into(),
    ]);
    let parked: Vec<&str> = layout.vars[hidden]
        .iter()
        .chain(&layout.vars[scratch])
        .map(String::as_str)
        .collect();
    let (source, _) = finish_program(&layout.vars, &macs, &procs, &infer_stmts, &parked, None)?;
    Ok(AttnProgram {
        source,
        rom,
        layout,
        spec: AttnSpec::SelfAttn(Box::new(block.clone())),
    })
}

pub(crate) fn lower(spec: &AttnSpec) -> Result<AttnProgram, ImportError> {
    match spec {
        AttnSpec::MultiHead(block) => crate::emit_multi_head::lower(block),
        AttnSpec::Qkv(cfg) => lower_qkv(cfg),
        AttnSpec::SelfAttn(blk) => lower_self_attn(blk),
    }
}
