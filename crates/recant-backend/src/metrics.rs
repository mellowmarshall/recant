//! Deterministic per-procedure and module-wide backend codegen telemetry.
//!
//! Inspects a [`Compiled`] program's layout, block table, flow steps, and
//! emitted PISA-T instruction words to compute register-pressure peaks,
//! spill/reload instruction counts, stack-frame words, branch and call/uncall
//! counts, and code sizes, with canonical RFC 8259 JSON and Markdown renderers.

use crate::regs::{LINK_WORDS, Layout, link, stack};
use crate::{BlockCode, Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::profile::ProcSpan;
use recant_mir::ir::Dir;

/// Telemetry for one compiled procedure target (`main`, `pI`, or `pI_inv`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcMetrics {
    /// Compiled target identifier.
    pub target: Target,
    /// Assembly label prefix (`main`, `p0`, `p0_inv`, ...).
    pub name: String,
    /// Whether this target is a statically inverted (`uncall`) procedure.
    pub is_inverse: bool,
    /// Inclusive start PC in the compiled program.
    pub start_pc: u32,
    /// Exclusive end PC in the compiled program.
    pub end_pc: u32,
    /// Number of emitted R-MIR blocks in this target.
    pub block_count: usize,
    /// Total emitted PISA-T instruction words in this target.
    pub instruction_count: usize,
    /// Code size in bytes (`instruction_count * 4`).
    pub code_bytes: usize,
    /// Peak physical register pressure across the target's instructions (`0..=31`).
    pub register_pressure_peak: u32,
    /// Distinct non-zero physical registers referenced anywhere in this target.
    pub distinct_regs_used: u32,
    /// Peak temporary or spill-pool register depth used in this target.
    pub temp_regs_peak: u32,
    /// Spill/reload `EXCH r, [r29]` instructions (spilled layout only).
    pub spill_exch_count: usize,
    /// Spill address setup/teardown `XORI r29, imm` instructions (spilled layout only).
    pub spill_addr_setup_count: usize,
    /// Total spill/reload overhead instructions (`spill_exch_count + spill_addr_setup_count`).
    pub spill_total_insns: usize,
    /// Stack-pointer / link-register save/restore instructions (`r30`).
    pub stack_link_insns: usize,
    /// Branch and come-from instructions (`BNZ`, `CBNZ`, `BGTZ`, `CBGTZ`, `BRA`, `CBRA`).
    pub branch_count: usize,
    /// Forward `call` sites emitted inside this target.
    pub call_count: usize,
    /// Inverted `uncall` sites emitted inside this target.
    pub uncall_count: usize,
    /// Total call and uncall sites (`call_count + uncall_count`).
    pub calls_total: usize,
    /// Stack-frame words attributable to this target (shared frame plus link save if calling).
    pub stack_frame_words: u32,
}

/// Deterministic module-wide backend telemetry for a [`Compiled`] program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleMetrics {
    /// Total emitted PISA-T instruction words across all procedures.
    pub total_instructions: usize,
    /// Total code size in bytes (`total_instructions * 4`).
    pub total_code_bytes: usize,
    /// Number of compiled procedure targets.
    pub proc_count: usize,
    /// Total emitted R-MIR blocks across all targets.
    pub total_blocks: usize,
    /// Total store variables in the module.
    pub vars_total: usize,
    /// Variables kept resident in registers (`r1..=r{resident_vars}`).
    pub resident_vars: usize,
    /// Variables spilled to frame words (`vars_total - resident_vars`).
    pub spilled_vars: usize,
    /// Whether the backend chose a spilled layout.
    pub is_spilled: bool,
    /// Temporary spill slots allocated in the frame.
    pub temp_slots: u32,
    /// Total stack-frame words (`spilled_vars + temp_slots`).
    pub stack_frame_words: u32,
    /// Program data memory size (`msize`) in words.
    pub data_mem_words: u32,
    /// Total emulator data memory words (`msize + DATA_WORDS + stack_frame_words`).
    pub total_mem_words: usize,
    /// Peak physical register pressure across all compiled procedures.
    pub register_pressure_peak: u32,
    /// Total spill/reload `EXCH r, [r29]` instructions across all procedures.
    pub total_spill_exch: usize,
    /// Total spill address setup `XORI r29, imm` instructions across all procedures.
    pub total_spill_addr_setup: usize,
    /// Total spill overhead instructions (`total_spill_exch + total_spill_addr_setup`).
    pub total_spill_insns: usize,
    /// Total stack-pointer / link-register instructions across all procedures.
    pub total_stack_link_insns: usize,
    /// Total branch and come-from instructions across all procedures.
    pub total_branch_count: usize,
    /// Total forward `call` sites across all procedures.
    pub total_call_count: usize,
    /// Total inverted `uncall` sites across all procedures.
    pub total_uncall_count: usize,
    /// Per-procedure telemetry in emission order.
    pub procs: Vec<ProcMetrics>,
}

/// Collect deterministic backend telemetry for `compiled`.
pub fn collect_metrics(compiled: &Compiled) -> ModuleMetrics {
    ModuleMetrics::from_compiled(compiled)
}

impl ModuleMetrics {
    /// Inspect `compiled` and build deterministic per-procedure and module telemetry.
    pub fn from_compiled(compiled: &Compiled) -> ModuleMetrics {
        let layout = compiled.layout;
        let grouped = group_blocks_by_target(&compiled.blocks);
        let prog = compiled.program.machine.prog.as_slice();
        let mut procs = Vec::with_capacity(grouped.len());
        for (target, blocks) in grouped {
            procs.push(measure_target(target, &blocks, compiled, prog, layout));
        }

        let total_instructions: usize = procs.iter().map(|p| p.instruction_count).sum();
        let total_code_bytes = total_instructions.saturating_mul(4);
        let total_blocks: usize = procs.iter().map(|p| p.block_count).sum();
        let register_pressure_peak = procs
            .iter()
            .map(|p| p.register_pressure_peak)
            .max()
            .unwrap_or(0);
        let total_spill_exch: usize = procs.iter().map(|p| p.spill_exch_count).sum();
        let total_spill_addr_setup: usize = procs.iter().map(|p| p.spill_addr_setup_count).sum();
        let total_spill_insns = total_spill_exch + total_spill_addr_setup;
        let total_stack_link_insns: usize = procs.iter().map(|p| p.stack_link_insns).sum();
        let total_branch_count: usize = procs.iter().map(|p| p.branch_count).sum();
        let total_call_count: usize = procs.iter().map(|p| p.call_count).sum();
        let total_uncall_count: usize = procs.iter().map(|p| p.uncall_count).sum();

        ModuleMetrics {
            total_instructions,
            total_code_bytes,
            proc_count: procs.len(),
            total_blocks,
            vars_total: layout.vars(),
            resident_vars: layout.resident_vars(),
            spilled_vars: layout.vars().saturating_sub(layout.resident_vars()),
            is_spilled: layout.is_spilled(),
            temp_slots: layout.temp_slots(),
            stack_frame_words: layout.frame(),
            data_mem_words: layout.msize(),
            total_mem_words: layout.mem_words(),
            register_pressure_peak,
            total_spill_exch,
            total_spill_addr_setup,
            total_spill_insns,
            total_stack_link_insns,
            total_branch_count,
            total_call_count,
            total_uncall_count,
            procs,
        }
    }

    /// Convert per-procedure PC ranges into [`ProcSpan`]s for `recant-emu::profile`.
    pub fn proc_spans(&self) -> Vec<ProcSpan> {
        self.procs
            .iter()
            .filter(|p| p.start_pc < p.end_pc)
            .map(|p| ProcSpan::new(p.name.clone(), p.start_pc, p.end_pc))
            .collect()
    }
}

fn group_blocks_by_target(blocks: &[BlockCode]) -> Vec<(Target, Vec<BlockCode>)> {
    let mut out: Vec<(Target, Vec<BlockCode>)> = Vec::new();
    for &blk in blocks {
        if let Some((_, list)) = out.iter_mut().find(|(t, _)| *t == blk.target) {
            list.push(blk);
        } else {
            out.push((blk.target, vec![blk]));
        }
    }
    out
}

fn is_branch_instr(instr: Instr) -> bool {
    matches!(
        instr,
        Instr::Bnz { .. }
            | Instr::Cbnz { .. }
            | Instr::Bgtz { .. }
            | Instr::Cbgtz { .. }
            | Instr::Bra { .. }
            | Instr::Cbra { .. }
    )
}

fn measure_target(
    target: Target,
    blocks: &[BlockCode],
    compiled: &Compiled,
    prog: &[u32],
    layout: Layout,
) -> ProcMetrics {
    let start_pc = blocks.iter().map(|b| b.start).min().unwrap_or(0);
    let end_pc = blocks
        .iter()
        .map(|b| b.start.saturating_add(b.len))
        .max()
        .unwrap_or(start_pc);
    let sp_reg = stack();
    let lr_reg = link();
    let addr_reg = layout.addr();
    let cond_reg = layout.cond();
    let first_temp = layout.first_temp();
    let last_temp = if layout.is_spilled() { 28u32 } else { 29u32 };

    let mut instruction_count = 0usize;
    let mut reg_mask = 0u32;
    let mut temp_regs_peak = 0u32;
    let mut block_peak_pressure = 0u32;
    let mut spill_exch_count = 0usize;
    let mut spill_addr_setup_count = 0usize;
    let mut stack_link_insns = 0usize;
    let mut branch_count = 0usize;

    for blk in blocks {
        let lo = blk.start as usize;
        let hi = lo.saturating_add(blk.len as usize).min(prog.len());
        instruction_count += hi.saturating_sub(lo);
        let mut blk_temp_mask = 0u32;
        let mut blk_extra_mask = 0u32;
        for &word in &prog[lo..hi] {
            let instr = decode(word);
            if is_branch_instr(instr) {
                branch_count += 1;
            }
            match instr {
                Instr::Exch { a, .. } if layout.is_spilled() && a == addr_reg => {
                    spill_exch_count += 1;
                }
                Instr::Xori { d, .. } if layout.is_spilled() && d == addr_reg => {
                    spill_addr_setup_count += 1;
                }
                Instr::Exch { d, a } if d == lr_reg && a == sp_reg => {
                    stack_link_insns += 1;
                }
                Instr::Addi { d, .. } if d == sp_reg => {
                    stack_link_insns += 1;
                }
                _ => {}
            }
            for r in instr.operands() {
                let idx = r.bits();
                if idx == 0 {
                    continue;
                }
                reg_mask |= 1u32 << idx;
                if idx >= first_temp && idx <= last_temp {
                    let depth = idx - first_temp + 1;
                    temp_regs_peak = temp_regs_peak.max(depth);
                    blk_temp_mask |= 1u32 << idx;
                } else if r == cond_reg
                    || (layout.is_spilled() && r == addr_reg)
                    || r == sp_reg
                    || r == lr_reg
                {
                    blk_extra_mask |= 1u32 << idx;
                }
            }
        }
        let resident_base = if instruction_count > 0 {
            layout.resident_vars() as u32
        } else {
            0
        };
        let blk_pressure =
            (resident_base + blk_temp_mask.count_ones() + blk_extra_mask.count_ones()).min(31);
        block_peak_pressure = block_peak_pressure.max(blk_pressure);
    }

    let mut call_count = 0usize;
    let mut uncall_count = 0usize;
    let mut saves_link = false;
    for fs in &compiled.flows {
        if fs.target != target {
            continue;
        }
        match fs.inst.flow.as_str() {
            "call" | "call-up" | "call-down" => {
                if fs
                    .inst
                    .labels
                    .first()
                    .is_some_and(|l| l.ends_with("_inv_entry"))
                {
                    uncall_count += 1;
                } else {
                    call_count += 1;
                }
            }
            "entry-save" => {
                saves_link = true;
            }
            _ => {}
        }
    }

    let distinct_regs_used = reg_mask.count_ones();
    let register_pressure_peak = block_peak_pressure.max(distinct_regs_used).min(31);
    let spill_total_insns = spill_exch_count + spill_addr_setup_count;
    let stack_frame_words = layout.frame() + if saves_link { LINK_WORDS } else { 0 };

    ProcMetrics {
        target,
        name: target.prefix(),
        is_inverse: matches!(target, Target::Proc(_, Dir::Backward)),
        start_pc,
        end_pc,
        block_count: blocks.len(),
        instruction_count,
        code_bytes: instruction_count.saturating_mul(4),
        register_pressure_peak,
        distinct_regs_used,
        temp_regs_peak,
        spill_exch_count,
        spill_addr_setup_count,
        spill_total_insns,
        stack_link_insns,
        branch_count,
        call_count,
        uncall_count,
        calls_total: call_count + uncall_count,
        stack_frame_words,
    }
}
