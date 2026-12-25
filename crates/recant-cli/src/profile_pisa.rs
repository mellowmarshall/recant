//! The PISA-T level of `recant profile` ([`crate::profile`] defines the
//! classes and u): the compiled program's pieces, read from the backend's
//! own labels (`Target::step`, `Target::entry`, `Target::exit`), and the
//! class of each step the emulator shows (`Compiled::run_seen`).

use crate::exit::Exit;
use crate::profile::{Class, Level, OpCounts, Stopped};
use crate::profile_watch::Watch;
use crate::stages;
use recant_backend::exec::Outcome as Emu;
use recant_backend::regs;
use recant_backend::{At, Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, MNEMONICS, Reg};
use recant_emu::machine::Dir;
use recant_emu::trace::step_pc;
use recant_mir::ir::{Dir as MirDir, Module};

const PISA_OP_COUNT: usize = MNEMONICS.len() + 1;
const PISA_ILLEGAL_OP: u8 = MNEMONICS.len() as u8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    None,
    Fwd,
    Inv,
}

#[derive(Clone, Copy)]
enum ClassKind {
    Data,
    Fixed(Class),
}

#[derive(Clone, Copy)]
struct PcMeta {
    op_id: u8,
    class: ClassKind,
    entry: Entry,
    is_copy: bool,
    is_exit: bool,
    max_temp: u8,
}

const ILLEGAL: PcMeta = PcMeta {
    op_id: PISA_ILLEGAL_OP,
    class: ClassKind::Fixed(Class::Control),
    entry: Entry::None,
    is_copy: false,
    is_exit: false,
    max_temp: 0,
};

fn pisa_op_id(i: Instr) -> u8 {
    let op = i.opcode() as usize;
    if op < MNEMONICS.len() {
        op as u8
    } else {
        PISA_ILLEGAL_OP
    }
}

fn pisa_op_name(id: usize) -> &'static str {
    MNEMONICS.get(id).copied().unwrap_or("ILLEGAL")
}

/// The register `i` writes, when it writes one (the data instructions).
fn written(i: Instr) -> Option<Reg> {
    match i {
        Instr::Add { d, .. }
        | Instr::Sub { d, .. }
        | Instr::Xor { d, .. }
        | Instr::Neg { d }
        | Instr::Addi { d, .. }
        | Instr::Xori { d, .. }
        | Instr::Andx { d, .. }
        | Instr::Orx { d, .. }
        | Instr::Mac { d, .. }
        | Instr::Sllx { d, .. }
        | Instr::Srlx { d, .. }
        | Instr::Rotl { d, .. }
        | Instr::Rotr { d, .. }
        | Instr::Sltux { d, .. } => Some(d),
        _ => None,
    }
}

/// Does `i` write the stack pointer or the link register (call linkage,
/// `regs::stack`, `regs::link`)?
pub fn linkage(i: Instr) -> bool {
    let link = |r: Reg| r == regs::stack() || r == regs::link();
    match i {
        Instr::Swap { a, b } | Instr::Cswap { a, b, .. } => link(a) || link(b),
        _ => written(i).is_some_and(link),
    }
}

fn class_kind(i: Instr) -> ClassKind {
    match i {
        Instr::Burn { .. } => ClassKind::Fixed(Class::Burn),
        Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. } => {
            ClassKind::Fixed(Class::Park)
        }
        Instr::Exch { .. } | Instr::Mxor { .. } => ClassKind::Fixed(Class::Memory),
        Instr::In { .. } | Instr::Out { .. } => ClassKind::Fixed(Class::Io),
        Instr::Halt
        | Instr::Bnz { .. }
        | Instr::Cbnz { .. }
        | Instr::Bgtz { .. }
        | Instr::Cbgtz { .. }
        | Instr::Bra { .. }
        | Instr::Cbra { .. }
        | Instr::Swapbr { .. }
        | Instr::Illegal => ClassKind::Fixed(Class::Control),
        _ if linkage(i) => ClassKind::Fixed(Class::Control),
        _ => ClassKind::Data,
    }
}

fn build_pc_meta(b: &Compiled, m: &Module, copy: Option<(usize, usize)>) -> Vec<PcMeta> {
    let l = b.layout;
    let temps = l.first_temp()..l.first_temp() + l.temp_regs();
    let prog = &b.program.machine.prog;
    let mut metas = Vec::with_capacity(prog.len());
    for &w in prog {
        let i = decode(w);
        let mut max_temp = 0u8;
        for r in i.operands() {
            if temps.contains(&r.bits()) {
                max_temp = max_temp.max((r.bits() - temps.start + 1) as u8);
            }
        }
        metas.push(PcMeta {
            op_id: pisa_op_id(i),
            class: class_kind(i),
            entry: Entry::None,
            is_copy: false,
            is_exit: false,
            max_temp,
        });
    }
    let labels = &b.program.labels;
    let mut starts: Vec<u32> = labels.values().copied().collect();
    starts.sort_unstable();
    starts.dedup();
    let len = metas.len() as u32;
    let piece = |name: &str| {
        let a = *labels.get(name)?;
        let i = starts.partition_point(|s| *s <= a);
        let end = starts.get(i).copied().unwrap_or(len);
        Some(a..end)
    };
    let cond_ranges = b
        .steps
        .iter()
        .filter(|s| matches!(s.at, At::Head | At::Tail) && !s.insts.is_empty())
        .filter_map(|s| piece(&s.target.step(s.block, s.at)));
    for range in cond_ranges {
        let start = (range.start as usize).min(metas.len());
        let end = (range.end as usize).clamp(start, metas.len());
        for meta in &mut metas[start..end] {
            if matches!(meta.class, ClassKind::Data) {
                meta.class = ClassKind::Fixed(Class::Control);
            }
        }
    }
    for i in 0..m.procs.len() {
        for d in [MirDir::Forward, MirDir::Backward] {
            let t = Target::Proc(i, d);
            if let Some(&a) = labels.get(&t.entry()) {
                let idx = a as usize;
                if idx >= metas.len() {
                    metas.resize(idx + 1, ILLEGAL);
                }
                metas[idx].entry = match d {
                    MirDir::Forward => Entry::Fwd,
                    MirDir::Backward => Entry::Inv,
                };
            }
            if let Some(&a) = labels.get(&t.exit()) {
                let idx = a as usize;
                if idx >= metas.len() {
                    metas.resize(idx + 1, ILLEGAL);
                }
                metas[idx].is_exit = true;
            }
        }
    }
    let copy_range = copy.and_then(|(k, j)| piece(&Target::Main.step(k, At::Stmt(j))));
    if let Some(range) = copy_range {
        let start = (range.start as usize).min(metas.len());
        let end = (range.end as usize).clamp(start, metas.len());
        for meta in &mut metas[start..end] {
            meta.is_copy = true;
        }
    }
    metas
}

/// Run `b` forward from `store` for at most `limit` steps and count its
/// steps, showing each to `w`; `copy` is a lifted copy's block and
/// statement in `main`. The level, the run's exit, and the most temporary
/// registers named at once.
pub fn run(
    b: &Compiled,
    m: &Module,
    store: &[u32],
    limit: u64,
    copy: Option<(usize, usize)>,
    w: &mut dyn Watch,
) -> (Level, Exit, u32) {
    run_io(b, m, (store, &[]), limit, copy, w)
}

pub(crate) fn run_io<W: Watch + ?Sized>(
    b: &Compiled,
    m: &Module,
    (store, input): (&[u32], &[u32]),
    limit: u64,
    copy: Option<(usize, usize)>,
    w: &mut W,
) -> (Level, Exit, u32) {
    let metas = build_pc_meta(b, m, copy);
    let mut level = Level::default();
    let mut counts = OpCounts::<PISA_OP_COUNT>::new();
    let (mut stack, mut under) = (Vec::new(), 0usize);
    let (mut copied, mut after, mut peak) = (false, false, 0u32);
    let mut start = b.load(store, Dir::Forward);
    start.input.extend(input);
    let mut output = Vec::new();
    let (out, work) = recant_meter::measure(|| {
        b.run_observed(
            start,
            limit,
            |mach| {
                let pc = step_pc(mach);
                let meta = metas.get(pc as usize).copied().unwrap_or(ILLEGAL);
                if meta.entry != Entry::None {
                    stack.push(pc);
                    under += usize::from(meta.entry == Entry::Inv);
                }
                if meta.is_copy {
                    copied = true;
                } else {
                    after |= copied;
                }
                let c = match meta.class {
                    ClassKind::Data => {
                        if under > 0 || after {
                            Class::Uncompute
                        } else {
                            Class::Forward
                        }
                    }
                    ClassKind::Fixed(c) => c,
                };
                counts.add(usize::from(meta.op_id), c);
                w.pisa(pc, c, &stack);
                peak = peak.max(u32::from(meta.max_temp));
                if meta.is_exit {
                    let inv = stack
                        .pop()
                        .and_then(|e| metas.get(e as usize))
                        .is_some_and(|m| m.entry == Entry::Inv);
                    under -= usize::from(inv);
                }
            },
            |m| output.clone_from(&m.output),
        )
    });
    counts.finish(&mut level, pisa_op_name);
    level.stopped = match out {
        Emu::Done(_) | Emu::Unclean(_) => None,
        Emu::Assert(_) => Some(Stopped::Assert),
        Emu::Trap(..) | Emu::Contract(_) => Some(Stopped::Trap),
        Emu::Limit => Some(Stopped::Limit),
    };
    let (outcome, exit) = stages::emulated(b, out, limit);
    level.outcome = outcome;
    level.output = output;
    level.steps = work.get(recant_meter::Unit::Emu);
    (level, exit, peak)
}
