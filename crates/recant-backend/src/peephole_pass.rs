//! Stack-and-window reversible peephole driver for [`Compiled`] programs and
//! raw PISA-T assembly.

use std::collections::HashSet;

use crate::metrics::collect_metrics;
use crate::peephole::{CancelKind, PeepholeAsm, PeepholeCompiled, PeepholeConfig, PeepholeDelta};
use crate::peephole_parse::{
    addi_label_offsets_fit_i16, build_guards, parse_asm_lines, protected_step_pcs, remap_blocks,
};
use crate::peephole_rules::{
    cancels_pair, has_static_trap, instr_regs_mask, is_cancelable_kind, is_plain_reg_only,
    regs_exist, update_known_const,
};
use crate::{Compiled, Error};
use recant_emu::asm::{AsmError, Program, assemble};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Dir;

#[derive(Clone, Copy)]
struct StackEntry {
    pc: usize,
    instr: Instr,
    regs_mask: u32,
    can_cancel: bool,
    plain_trap_free: bool,
}

struct PassContext {
    is_compiled: bool,
    spilled_addr_reg: Option<Reg>,
    extra_parkable_mask: u32,
    extra_protected_pcs: HashSet<usize>,
    config: PeepholeConfig,
}

fn init_known_consts(program: &Program, ctx: &PassContext) -> [Option<u32>; 32] {
    let mut known = [None; 32];
    known[0] = Some(0);
    if ctx.is_compiled {
        if let Some(addr) = ctx.spilled_addr_reg {
            known[addr.index()] = Some(0);
        }
        return known;
    }
    if program.machine.dir == Dir::Forward && program.machine.pc == 0 {
        for (r, &v) in program.machine.regs.iter().enumerate().take(32).skip(1) {
            known[r] = Some(v);
        }
    }
    known
}

fn reset_known_consts(spilled_addr_reg: Option<Reg>, r29_zero: bool) -> [Option<u32>; 32] {
    let mut known = [None; 32];
    known[0] = Some(0);
    if r29_zero && let Some(addr) = spilled_addr_reg {
        known[addr.index()] = Some(0);
    }
    known
}

fn run_single_pass(
    src: &str,
    program: &Program,
    ctx: &PassContext,
) -> (String, Vec<bool>, [usize; CancelKind::ALL.len()]) {
    let prog = program.machine.prog.as_slice();
    let n = prog.len();
    let parsed = parse_asm_lines(src, program);
    let decoded: Vec<Instr> = prog.iter().map(|&w| decode(w)).collect();
    let guards = build_guards(
        &parsed,
        &decoded,
        program,
        ctx.is_compiled,
        ctx.config.fold_across_step_labels,
        ctx.extra_parkable_mask,
        &ctx.extra_protected_pcs,
    );

    let max_regs = program.machine.regs.len().min(program.machine.park.len());
    let mem_words = program.machine.mem.len();
    let mut kept = vec![true; n];
    let mut by_kind = [0usize; CancelKind::ALL.len()];
    let mut stack: Vec<StackEntry> = Vec::new();
    let mut known = init_known_consts(program, ctx);

    for (pc, &ins) in decoded.iter().enumerate() {
        if guards.barriers[pc] {
            stack.clear();
            if pc > 0 {
                known = reset_known_consts(ctx.spilled_addr_reg, guards.r29_zero_at[pc]);
            }
        }
        let regs_mask = instr_regs_mask(ins);
        let operands_ok = regs_exist(ins, max_regs)
            && !has_static_trap(ins)
            && (regs_mask & guards.parkable_mask) == 0;
        let mem_ok = match ins {
            Instr::Exch { a, .. } | Instr::Mxor { a, .. } => {
                known[a.index()].is_some_and(|addr| (addr as usize) < mem_words)
            }
            _ => true,
        };
        let can_cancel = !guards.protected[pc] && is_cancelable_kind(ins) && operands_ok && mem_ok;
        let plain_trap_free = is_plain_reg_only(ins) && operands_ok;
        let touches_mem = matches!(ins, Instr::Exch { .. } | Instr::Mxor { .. });

        let mut matched_idx = None;
        if can_cancel {
            let max_back = ctx.config.max_window.min(stack.len());
            for dist in 0..=max_back {
                if dist >= stack.len() {
                    break;
                }
                let idx = stack.len() - 1 - dist;
                let cand = stack[idx];
                if cand.can_cancel
                    && let Some(kind) = cancels_pair(cand.instr, ins)
                {
                    matched_idx = Some((idx, kind));
                    break;
                }
                if !cand.plain_trap_free
                    || (cand.regs_mask & regs_mask) != 0
                    || (touches_mem
                        && matches!(cand.instr, Instr::Exch { .. } | Instr::Mxor { .. }))
                {
                    break;
                }
            }
        }

        if let Some((idx, kind)) = matched_idx {
            let removed = stack.remove(idx);
            kept[removed.pc] = false;
            kept[pc] = false;
            by_kind[kind as usize] += 1;
            update_known_const(&mut known, ins);
        } else {
            update_known_const(&mut known, ins);
            stack.push(StackEntry {
                pc,
                instr: ins,
                regs_mask,
                can_cancel,
                plain_trap_free,
            });
        }
        if guards.barriers[pc + 1] {
            stack.clear();
            known = reset_known_consts(ctx.spilled_addr_reg, guards.r29_zero_at[pc + 1]);
        }
    }

    let mut out = String::with_capacity(src.len());
    for line in &parsed {
        match line.pc {
            Some(pc) if !kept[pc] => {
                if !line.labels.is_empty() {
                    for (i, lbl) in line.labels.iter().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        out.push_str(lbl);
                        out.push(':');
                    }
                    out.push('\n');
                }
            }
            _ => {
                out.push_str(line.raw);
                out.push('\n');
            }
        }
    }
    (out, kept, by_kind)
}

/// Optimize a [`Compiled`] program with the default [`PeepholeConfig`].
///
/// Reassembles `asm` and remaps `blocks` while preserving pre-peephole `steps`
/// metadata (all guarded memory and `assert-zero` steps stay protected at their
/// step labels so [`Compiled::stubs`] and [`Compiled::assert_traps`] remain
/// exact).
pub fn optimize_compiled(compiled: &Compiled) -> Result<PeepholeCompiled, Error> {
    optimize_compiled_with(compiled, PeepholeConfig::default())
}

/// Optimize a [`Compiled`] program using an explicit [`PeepholeConfig`].
///
/// See [`PeepholeCompiled::compiled`] for the `steps` metadata contract.
pub fn optimize_compiled_with(
    compiled: &Compiled,
    config: PeepholeConfig,
) -> Result<PeepholeCompiled, Error> {
    let before = collect_metrics(compiled);
    let mut cur = compiled.clone();
    let mut total_by_kind = [0usize; CancelKind::ALL.len()];

    let extra_parkable_mask = if compiled.layout.parks() || compiled.layout.stops() {
        let mut mask = 0u32;
        for r in 1..=compiled.layout.resident_vars().min(31) {
            mask |= 1u32 << r;
        }
        mask
    } else {
        0u32
    };
    let spilled_addr_reg = compiled.layout.is_spilled().then(|| compiled.layout.addr());

    for _ in 0..config.max_passes.max(1) {
        let ctx = PassContext {
            is_compiled: true,
            spilled_addr_reg,
            extra_parkable_mask,
            extra_protected_pcs: protected_step_pcs(&cur),
            config,
        };
        let (new_asm, kept, by_kind) = run_single_pass(&cur.asm, &cur.program, &ctx);
        let removed: usize = by_kind.iter().copied().sum();
        if removed == 0 {
            break;
        }
        let Ok(new_prog) = assemble(&new_asm) else {
            break;
        };
        if !addi_label_offsets_fit_i16(&new_asm, &new_prog.labels) {
            break;
        }
        let new_blocks = remap_blocks(&cur.blocks, &kept);
        for (dst, &cnt) in total_by_kind.iter_mut().zip(&by_kind) {
            *dst += cnt;
        }
        cur.asm = new_asm;
        cur.program = new_prog;
        cur.blocks = new_blocks;
    }

    let after = collect_metrics(&cur);
    let delta = PeepholeDelta::from_counts(
        before.total_instructions,
        after.total_instructions,
        (before.total_spill_exch, after.total_spill_exch),
        (before.total_spill_addr_setup, after.total_spill_addr_setup),
        total_by_kind,
    );
    Ok(PeepholeCompiled {
        compiled: cur,
        before,
        after,
        delta,
    })
}

/// Optimize raw PISA-T assembly with strict label/branch/trap/park safety guards.
pub fn optimize_asm(src: &str) -> Result<PeepholeAsm, AsmError> {
    optimize_asm_with(
        src,
        PeepholeConfig {
            fold_across_step_labels: false,
            ..PeepholeConfig::default()
        },
    )
}

/// Optimize raw PISA-T assembly using an explicit [`PeepholeConfig`].
pub fn optimize_asm_with(src: &str, config: PeepholeConfig) -> Result<PeepholeAsm, AsmError> {
    let initial_prog = assemble(src)?;
    let before_insns = initial_prog.machine.prog.len();
    let mut cur_asm = src.to_string();
    let mut cur_prog = initial_prog;
    let mut total_by_kind = [0usize; CancelKind::ALL.len()];
    let raw_cfg = PeepholeConfig {
        fold_across_step_labels: false,
        ..config
    };

    for _ in 0..raw_cfg.max_passes.max(1) {
        let ctx = PassContext {
            is_compiled: false,
            spilled_addr_reg: None,
            extra_parkable_mask: 0,
            extra_protected_pcs: HashSet::new(),
            config: raw_cfg,
        };
        let (new_asm, _, by_kind) = run_single_pass(&cur_asm, &cur_prog, &ctx);
        let removed: usize = by_kind.iter().copied().sum();
        if removed == 0 {
            break;
        }
        let Ok(new_prog) = assemble(&new_asm) else {
            break;
        };
        if !addi_label_offsets_fit_i16(&new_asm, &new_prog.labels) {
            break;
        }
        for (dst, &cnt) in total_by_kind.iter_mut().zip(&by_kind) {
            *dst += cnt;
        }
        cur_asm = new_asm;
        cur_prog = new_prog;
    }

    let after_insns = cur_prog.machine.prog.len();
    let delta =
        PeepholeDelta::from_counts(before_insns, after_insns, (0, 0), (0, 0), total_by_kind);
    Ok(PeepholeAsm {
        asm: cur_asm,
        program: cur_prog,
        delta,
    })
}
