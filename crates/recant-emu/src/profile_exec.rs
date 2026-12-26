//! Profiled forward and backward execution loop with zero semantic drift.

use crate::asm::Program;
use crate::code::{Code, Entry};
use crate::disasm::word_text;
use crate::encoding::decode;
use crate::isa::Instr;
use crate::machine::{Dir, LIVE, Machine, Res, Trap};
use crate::profile::{
    HotPc, HotProc, MemoryProfile, OpcodeClass, OpcodeHistogram, ProcSpan, ProfileConfig,
    ProfileReport, ProfileRun, pct_of,
};
use crate::step::{delta, step};
use crate::step_slow::{FastStep, parked_mask, step_decoded};
use crate::trace::step_pc;

struct Collector {
    total_steps: u64,
    attempted_steps: u64,
    histogram: OpcodeHistogram,
    pc_counts: Vec<u64>,
    accessed_bits: Vec<u64>,
    written_bits: Vec<u64>,
    touched_words: usize,
    written_words: usize,
    exch_count: u64,
    mxor_count: u64,
    max_address_accessed: Option<u32>,
    stack_high_water: u32,
    peak_parked: usize,
}

impl Collector {
    fn new(m: &Machine) -> Collector {
        let mem_words = m.mem.len();
        let bit_len = mem_words.div_ceil(64);
        Collector {
            total_steps: 0,
            attempted_steps: 0,
            histogram: OpcodeHistogram::default(),
            pc_counts: vec![0u64; m.prog.len()],
            accessed_bits: vec![0u64; bit_len],
            written_bits: vec![0u64; bit_len],
            touched_words: 0,
            written_words: 0,
            exch_count: 0,
            mxor_count: 0,
            max_address_accessed: None,
            stack_high_water: m.regs.get(30).copied().unwrap_or(0),
            peak_parked: m.park.iter().filter(|&&f| f != LIVE).count(),
        }
    }

    #[inline(always)]
    fn mark_accessed(&mut self, addr: usize) {
        if let Some(slot) = self.accessed_bits.get_mut(addr / 64) {
            let bit = 1u64 << (addr % 64);
            if *slot & bit == 0 {
                *slot |= bit;
                self.touched_words += 1;
            }
        }
        let addr_u32 = u32::try_from(addr).unwrap_or(u32::MAX);
        self.max_address_accessed = Some(
            self.max_address_accessed
                .map_or(addr_u32, |cur| cur.max(addr_u32)),
        );
    }

    #[inline(always)]
    fn mark_written(&mut self, addr: usize) {
        if let Some(slot) = self.written_bits.get_mut(addr / 64) {
            let bit = 1u64 << (addr % 64);
            if *slot & bit == 0 {
                *slot |= bit;
                self.written_words += 1;
            }
        }
    }

    #[inline(always)]
    fn record_mem_after(&mut self, instr: Instr, mem_op: Option<(usize, u32)>, mem: &[u32]) {
        match instr {
            Instr::Exch { .. } => {
                self.exch_count += 1;
                if let Some((addr, prev)) = mem_op {
                    self.mark_accessed(addr);
                    if mem.get(addr).is_some_and(|&after| after != prev) {
                        self.mark_written(addr);
                    }
                }
            }
            Instr::Mxor { .. } => {
                self.mxor_count += 1;
                if let Some((addr, _)) = mem_op {
                    self.mark_accessed(addr);
                }
            }
            _ => {}
        }
    }

    fn finish(self, m: &Machine, stop_trap: Option<Trap>, config: &ProfileConfig) -> ProfileReport {
        let spans = effective_spans(&config.proc_spans, m.prog.len());
        let has_overlap = spans.windows(2).any(|w| w[0].end_pc > w[1].start_pc);
        let proc_for_pc = |pc: u32| -> Option<String> {
            if has_overlap {
                spans
                    .iter()
                    .find(|s| s.contains(pc))
                    .map(|s| s.name.clone())
            } else {
                let idx = spans.partition_point(|s| s.end_pc <= pc);
                spans
                    .get(idx)
                    .filter(|s| s.contains(pc))
                    .map(|s| s.name.clone())
            }
        };
        let mut nonzero_pcs: Vec<(u32, u64)> = self
            .pc_counts
            .iter()
            .enumerate()
            .filter_map(|(pc, &count)| (count > 0).then_some((pc as u32, count)))
            .collect();
        let unique_pcs_executed = nonzero_pcs.len();
        nonzero_pcs.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let hot_pcs_truncated = nonzero_pcs.len() > config.top_k_pcs;
        let hot_pcs: Vec<HotPc> = nonzero_pcs
            .into_iter()
            .take(config.top_k_pcs)
            .map(|(pc, count)| {
                let word = m.prog.get(pc as usize).copied().unwrap_or(0);
                let instr = decode(word);
                HotPc {
                    pc,
                    count,
                    share_pct: pct_of(count, self.total_steps),
                    opcode_class: OpcodeClass::of(instr),
                    disasm: word_text(word),
                    proc_name: proc_for_pc(pc),
                }
            })
            .collect();

        let mut proc_rows: Vec<HotProc> = Vec::with_capacity(spans.len());
        for span in &spans {
            let start = (span.start_pc as usize).min(self.pc_counts.len());
            let end = (span.end_pc as usize).min(self.pc_counts.len());
            if start >= end {
                continue;
            }
            let mut steps = 0u64;
            let mut uniq = 0usize;
            for &c in &self.pc_counts[start..end] {
                if c > 0 {
                    steps += c;
                    uniq += 1;
                }
            }
            if steps > 0 {
                proc_rows.push(HotProc {
                    name: span.name.clone(),
                    start_pc: span.start_pc,
                    end_pc: span.end_pc,
                    steps,
                    share_pct: pct_of(steps, self.total_steps),
                    unique_pcs_executed: uniq,
                });
            }
        }
        proc_rows.sort_unstable_by(|a, b| {
            b.steps
                .cmp(&a.steps)
                .then_with(|| a.start_pc.cmp(&b.start_pc))
                .then_with(|| a.name.cmp(&b.name))
        });
        let hot_procs_truncated = proc_rows.len() > config.top_k_procs;
        proc_rows.truncate(config.top_k_procs);

        let base = config.stack_base.unwrap_or(0);
        let memory = MemoryProfile {
            total_accesses: self.exch_count + self.mxor_count,
            exch_count: self.exch_count,
            mxor_count: self.mxor_count,
            touched_words: self.touched_words,
            written_words: self.written_words,
            max_address_accessed: self.max_address_accessed,
            stack_high_water: self.stack_high_water,
            stack_depth_high_water: self.stack_high_water.saturating_sub(base),
            mem_capacity_words: m.mem.len(),
        };
        let final_parked = m.park.iter().filter(|&&f| f != LIVE).count();
        ProfileReport {
            dir: m.dir,
            total_steps: self.total_steps,
            attempted_steps: self.attempted_steps,
            stop_trap,
            final_pc: m.pc,
            final_br: m.br,
            peak_parked: self.peak_parked,
            final_parked,
            program_words: m.prog.len(),
            unique_pcs_executed,
            hot_pcs_truncated,
            hot_procs_truncated,
            histogram: self.histogram,
            memory,
            hot_pcs,
            hot_procs: proc_rows,
        }
    }
}

fn effective_spans(explicit: &[ProcSpan], prog_len: usize) -> Vec<ProcSpan> {
    if !explicit.is_empty() {
        let mut sorted: Vec<ProcSpan> = explicit
            .iter()
            .filter(|s| s.start_pc < s.end_pc)
            .cloned()
            .collect();
        sorted.sort_unstable_by(|a, b| {
            a.start_pc
                .cmp(&b.start_pc)
                .then_with(|| a.end_pc.cmp(&b.end_pc))
                .then_with(|| a.name.cmp(&b.name))
        });
        return sorted;
    }
    if prog_len == 0 {
        return Vec::new();
    }
    vec![ProcSpan::new(
        "main",
        0,
        u32::try_from(prog_len).unwrap_or(u32::MAX),
    )]
}

fn run_fast_dir<const BACK: bool>(
    n: u64,
    mut m: Machine,
    entries: &[Entry],
    col: &mut Collector,
) -> (Res, Option<Trap>) {
    let mut regs = [0u32; 32];
    regs[1..].copy_from_slice(&m.regs[1..]);
    let mut park = [0u32; 32];
    park.copy_from_slice(&m.park);
    let mut parked = parked_mask(&park);
    let mut pc = m.pc;
    let mut br = m.br;
    let mut trap = None;
    for _ in 0..n {
        let at = if BACK { pc.wrapping_sub(delta(br)) } else { pc };
        let Some(&entry) = entries.get(at as usize) else {
            col.attempted_steps += 1;
            trap = Some(Trap::TPc);
            break;
        };
        let mem_op = match entry.instr {
            Instr::Exch { a, .. } | Instr::Mxor { a, .. } => {
                let addr = regs[a.index() & 31] as usize;
                m.mem.get(addr).copied().map(|prev| (addr, prev))
            }
            _ => None,
        };
        let mut s = FastStep {
            pc: &mut pc,
            br: &mut br,
            regs: &mut regs,
            park: &mut park,
            parked: &mut parked,
            mem: &mut m.mem,
            input: &mut m.input,
            output: &mut m.output,
        };
        if let Err(t) = step_decoded::<BACK>(at, entry, &mut s) {
            col.attempted_steps += 1;
            trap = Some(t);
            break;
        }
        col.total_steps += 1;
        col.attempted_steps += 1;
        col.histogram.record(OpcodeClass::of(entry.instr));
        col.pc_counts[at as usize] += 1;
        col.record_mem_after(entry.instr, mem_op, &m.mem);
        col.stack_high_water = col.stack_high_water.max(regs[30]);
        col.peak_parked = col.peak_parked.max(parked.count_ones() as usize);
    }
    m.pc = pc;
    m.br = br;
    m.regs[1..].copy_from_slice(&regs[1..]);
    m.park.copy_from_slice(&park);
    match trap {
        Some(t) => (Res::Stop(t, m), Some(t)),
        None => (Res::Run(m), None),
    }
}

fn run_slow(n: u64, mut m: Machine, col: &mut Collector) -> (Res, Option<Trap>) {
    for _ in 0..n {
        let at = step_pc(&m);
        let instr = m
            .prog
            .get(at as usize)
            .map_or(Instr::Illegal, |&w| decode(w));
        let mem_op = match instr {
            Instr::Exch { a, .. } | Instr::Mxor { a, .. } if m.exists(a) => {
                let addr = m.reg(a) as usize;
                m.mem.get(addr).copied().map(|prev| (addr, prev))
            }
            _ => None,
        };
        if let Err(t) = step(&mut m) {
            col.attempted_steps += 1;
            return (Res::Stop(t, m), Some(t));
        }
        col.total_steps += 1;
        col.attempted_steps += 1;
        col.histogram.record(OpcodeClass::of(instr));
        if let Some(slot) = col.pc_counts.get_mut(at as usize) {
            *slot += 1;
        }
        col.record_mem_after(instr, mem_op, &m.mem);
        col.stack_high_water = col
            .stack_high_water
            .max(m.regs.get(30).copied().unwrap_or(0));
        let cur_parked = m.park.iter().filter(|&&f| f != LIVE).count();
        col.peak_parked = col.peak_parked.max(cur_parked);
    }
    (Res::Run(m), None)
}

/// Profile a PISA-T machine run in its current direction with zero semantic drift.
pub fn profile_run(machine: Machine, code: Option<&Code>, config: &ProfileConfig) -> ProfileRun {
    let mut col = Collector::new(&machine);
    let (result, stop_trap) = if machine.regs.len() == 32
        && machine.park.len() == 32
        && machine.regs[0] == 0
    {
        let owned_code;
        let table = match code {
            Some(c) if c.is_of_prog(&machine.prog) => c,
            _ => {
                owned_code = Code::from_prog(&machine.prog);
                &owned_code
            }
        };
        let entries = table.entries();
        match machine.dir {
            Dir::Forward => run_fast_dir::<false>(config.step_limit, machine, entries, &mut col),
            Dir::Backward => run_fast_dir::<true>(config.step_limit, machine, entries, &mut col),
        }
    } else {
        run_slow(config.step_limit, machine, &mut col)
    };
    recant_meter::charge(recant_meter::Unit::Emu, col.attempted_steps);
    let report = col.finish(result.machine(), stop_trap, config);
    ProfileRun { result, report }
}

/// Profile an assembled [`Program`] from its initial state.
pub fn profile_program(program: &Program, config: &ProfileConfig) -> ProfileRun {
    let owned_cfg;
    let cfg = if config.proc_spans.is_empty() {
        owned_cfg = config
            .clone()
            .with_labels(&program.labels, program.machine.prog.len());
        &owned_cfg
    } else {
        config
    };
    profile_run(program.machine.clone(), Some(program.code()), cfg)
}
