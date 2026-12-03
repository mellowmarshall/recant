//! The PISA-T level of `recant profile` ([`crate::profile`] defines the
//! classes and u): the compiled program's pieces, read from the backend's
//! own labels (`Target::step`, `Target::entry`, `Target::exit`), and the
//! class of each step the emulator shows (`Compiled::run_seen`).

use crate::exit::Exit;
use crate::profile::{Class, Level, Stopped};
use crate::profile_watch::Watch;
use crate::stages;
use recant_backend::exec::Outcome as Emu;
use recant_backend::regs;
use recant_backend::{At, Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Dir;
use recant_emu::trace::step_pc;
use recant_mir::ir::{Dir as MirDir, Module};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// What the profile reads of a compiled program's labels.
struct Pieces {
    /// The program indexes of condition code (head and tail pieces).
    cond: HashSet<u32>,
    /// The entry of each procedure target, and whether it is inverted.
    entries: HashMap<u32, bool>,
    /// The exits of the procedure targets.
    exits: HashSet<u32>,
    /// A lifted program's copy: its statement's code.
    copy: Option<Range<u32>>,
}

impl Pieces {
    /// The pieces of `b`, compiled from `m`; `copy` is a lifted copy's
    /// block and statement in `main`.
    fn new(b: &Compiled, m: &Module, copy: Option<(usize, usize)>) -> Pieces {
        let labels = &b.program.labels;
        let mut starts: Vec<u32> = labels.values().copied().collect();
        starts.sort_unstable();
        starts.dedup();
        // a piece runs from its label to the next label
        let piece = |name: &str| {
            let a = *labels.get(name)?;
            let i = starts.partition_point(|s| *s <= a);
            let end = starts
                .get(i)
                .copied()
                .unwrap_or(b.program.machine.prog.len() as u32);
            Some(a..end)
        };
        let cond = b
            .steps
            .iter()
            .filter(|s| matches!(s.at, At::Head | At::Tail) && !s.insts.is_empty())
            .filter_map(|s| piece(&s.target.step(s.block, s.at)))
            .flatten()
            .collect();
        let targets: Vec<Target> = (0..m.procs.len())
            .flat_map(|i| [MirDir::Forward, MirDir::Backward].map(|d| Target::Proc(i, d)))
            .collect();
        let at = |t: &Target, name: String| labels.get(&name).map(|a| (*a, *t));
        Pieces {
            cond,
            entries: targets
                .iter()
                .filter_map(|t| at(t, t.entry()))
                .map(|(a, t)| (a, inverted(t)))
                .collect(),
            exits: targets
                .iter()
                .filter_map(|t| at(t, t.exit()))
                .map(|(a, _)| a)
                .collect(),
            copy: copy.and_then(|(k, j)| piece(&Target::Main.step(k, At::Stmt(j)))),
        }
    }
}

/// Is `t` statically inverted code?
fn inverted(t: Target) -> bool {
    matches!(t, Target::Proc(_, MirDir::Backward))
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

/// The class of `i`; `cond` says it is condition code, `data` is the
/// class of a data operation here (forward or uncompute).
fn class(i: Instr, cond: bool, data: Class) -> Class {
    match i {
        Instr::Burn { .. } => Class::Burn,
        Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. } => {
            Class::Park
        }
        Instr::Exch { .. } | Instr::Mxor { .. } | Instr::In { .. } | Instr::Out { .. } => {
            Class::Memory
        }
        Instr::Halt
        | Instr::Bnz { .. }
        | Instr::Cbnz { .. }
        | Instr::Bgtz { .. }
        | Instr::Cbgtz { .. }
        | Instr::Bra { .. }
        | Instr::Cbra { .. }
        | Instr::Swapbr { .. }
        | Instr::Illegal => Class::Control,
        Instr::Swap { .. } | Instr::Cswap { .. } if linkage(i) => Class::Control,
        _ if linkage(i) || cond => Class::Control,
        _ => data,
    }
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

pub(crate) fn run_io(
    b: &Compiled,
    m: &Module,
    (store, input): (&[u32], &[u32]),
    limit: u64,
    copy: Option<(usize, usize)>,
    w: &mut dyn Watch,
) -> (Level, Exit, u32) {
    let p = Pieces::new(b, m, copy);
    let l = b.layout;
    let temps = l.first_temp()..l.first_temp() + l.temp_regs();
    let mut level = Level::default();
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
                let i = mach
                    .prog
                    .get(pc as usize)
                    .map_or(Instr::Illegal, |w| decode(*w));
                if let Some(&inv) = p.entries.get(&pc) {
                    stack.push(pc);
                    under += usize::from(inv);
                }
                match p.copy.as_ref().is_some_and(|c| c.contains(&pc)) {
                    true => copied = true,
                    false => after |= copied,
                }
                let data = match under > 0 || after {
                    true => Class::Uncompute,
                    false => Class::Forward,
                };
                let c = class(i, p.cond.contains(&pc), data);
                level.add(i.mnemonic(), c);
                w.pisa(pc, c, &stack);
                for r in i.operands() {
                    if temps.contains(&r.bits()) {
                        peak = peak.max(r.bits() - temps.start + 1);
                    }
                }
                if p.exits.contains(&pc) {
                    let inv = stack.pop().and_then(|e| p.entries.get(&e).copied());
                    under -= usize::from(inv.unwrap_or(false));
                }
            },
            |m| output.clone_from(&m.output),
        )
    });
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
