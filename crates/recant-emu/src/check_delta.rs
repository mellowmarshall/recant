//! The undo record of one step, so a checked run keeps its trajectory in a
//! few words a step instead of a machine a step (#1532).
//!
//! A step changes only PC, BR, the registers and park flags it names (at
//! most three operands), at most one data word (`EXCH`), the front of the
//! input stream (`IN_EXCH` forward) or the end of the output log
//! (`OUT_COMMIT` forward); it never changes the direction or program
//! memory. A [`Delta`] holds the old value of each of these, taken before
//! the step.

use crate::encoding::decode;
use crate::isa::{Instr, Operands};
use crate::machine::{Dir, Machine};
use crate::step::delta;

/// The one change a step can make apart from PC, BR and its operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    None,
    /// `EXCH` wrote data word `addr`, which was `old`.
    Mem {
        addr: u32,
        old: u32,
    },
    /// `IN_EXCH` took the front of the input into its first operand.
    In,
    /// `OUT_COMMIT` appended a word to the output log.
    Out,
}

/// What one step can change, as it was before the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Delta {
    pc: u32,
    br: u32,
    ops: Operands,
    regs: [u32; 3],
    park: [u32; 3],
    extra: Extra,
}

impl Delta {
    /// The undo record of the step `m` is about to take in its direction.
    pub(crate) fn capture(m: &Machine) -> Delta {
        let at = match m.dir {
            Dir::Forward => m.pc,
            Dir::Backward => m.pc.wrapping_sub(delta(m.br)),
        };
        let i = m
            .prog
            .get(at as usize)
            .map_or(Instr::Illegal, |&w| decode(w));
        let ops = i.operands();
        let (regs, park) = operand_values(ops, m);
        let extra = match (i, m.dir) {
            (Instr::Exch { a, .. }, _) if m.addr_ok(a) => Extra::Mem {
                addr: m.reg(a),
                old: m.mem[m.reg(a) as usize],
            },
            (Instr::In { .. }, Dir::Forward) => Extra::In,
            (Instr::Out { .. }, Dir::Forward) => Extra::Out,
            _ => Extra::None,
        };
        Delta {
            pc: m.pc,
            br: m.br,
            ops,
            regs,
            park,
            extra,
        }
    }

    /// Turn the machine after the step back into the machine before it.
    pub(crate) fn undo(&self, m: &mut Machine) {
        match self.extra {
            Extra::None => {}
            Extra::Mem { addr, old } => {
                if let Some(w) = m.mem.get_mut(addr as usize) {
                    *w = old;
                }
            }
            Extra::In => {
                let d = self.ops.first().map_or(0, |r| r.index());
                m.input.push_front(m.regs.get(d).copied().unwrap_or(0));
            }
            Extra::Out => {
                m.output.pop();
            }
        }
        for (k, r) in self.ops.iter().enumerate() {
            if let Some(x) = m.regs.get_mut(r.index()) {
                *x = self.regs[k];
            }
            if let Some(x) = m.park.get_mut(r.index()) {
                *x = self.park[k];
            }
        }
        m.pc = self.pc;
        m.br = self.br;
    }

    /// The PC before the step.
    pub(crate) fn pc(&self) -> u32 {
        self.pc
    }

    /// The data word the step writes, if any.
    pub(crate) fn addr(&self) -> Option<usize> {
        match self.extra {
            Extra::Mem { addr, .. } => Some(addr as usize),
            _ => None,
        }
    }

    /// The machine still holds every value the record took, apart from
    /// the input and output: true after a step that stopped and so must
    /// have changed nothing.
    pub(crate) fn unchanged(&self, m: &Machine) -> bool {
        let (regs, park) = operand_values(self.ops, m);
        let mem = match self.extra {
            Extra::Mem { addr, old } => m.mem.get(addr as usize) == Some(&old),
            _ => true,
        };
        m.pc == self.pc && m.br == self.br && regs == self.regs && park == self.park && mem
    }
}

/// The registers and park flags of `ops` in `m`; 0 past the end.
fn operand_values(ops: Operands, m: &Machine) -> ([u32; 3], [u32; 3]) {
    let (mut regs, mut park) = ([0; 3], [0; 3]);
    for (k, r) in ops.iter().enumerate() {
        regs[k] = m.regs.get(r.index()).copied().unwrap_or(0);
        park[k] = m.park.get(r.index()).copied().unwrap_or(0);
    }
    (regs, park)
}

/// `got` and `want` agree on everything the steps between them can make
/// differ: direction, PC, BR, registers, park flags, the ends of the input
/// and output, and the data words at `addrs`. The rest of data memory and
/// all of program memory only change through these, so they are compared
/// in full once, where the back run reaches the initial machine.
pub(crate) fn agree(got: &Machine, want: &Machine, addrs: [Option<usize>; 2]) -> bool {
    got.dir == want.dir
        && got.pc == want.pc
        && got.br == want.br
        && got.regs == want.regs
        && got.park == want.park
        && got.input.len() == want.input.len()
        && got.input.front() == want.input.front()
        && got.output.len() == want.output.len()
        && got.output.last() == want.output.last()
        && addrs
            .iter()
            .flatten()
            .all(|&a| got.mem.get(a) == want.mem.get(a))
}
