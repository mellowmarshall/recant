//! Execution statistics for `--stats`: completed steps, the instruction
//! family of each, park pressure, the data words a run changed, and the
//! words it wrote to the output log.

use std::collections::BTreeSet;

use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::{LIVE, Machine};
use recant_emu::trace::step_pc;

use crate::cli_json::Obj;

/// An instruction family. The order is the order of [`FAMILIES`].
#[derive(Clone, Copy)]
enum Family {
    Alu,
    Shift,
    Branch,
    Memory,
    Swap,
    Park,
    Io,
    Burn,
    Control,
}

/// Every family, in output order.
const FAMILIES: [Family; 9] = [
    Family::Alu,
    Family::Shift,
    Family::Branch,
    Family::Memory,
    Family::Swap,
    Family::Park,
    Family::Io,
    Family::Burn,
    Family::Control,
];

impl Family {
    fn name(self) -> &'static str {
        match self {
            Family::Alu => "alu",
            Family::Shift => "shift",
            Family::Branch => "branch",
            Family::Memory => "memory",
            Family::Swap => "swap",
            Family::Park => "park",
            Family::Io => "io",
            Family::Burn => "burn",
            Family::Control => "control",
        }
    }

    /// The family of `i`. `HALT` and illegal words never complete a step,
    /// so `control` counts stay 0; they are listed to keep the match whole.
    fn of(i: Instr) -> Family {
        match i {
            Instr::Add { .. }
            | Instr::Sub { .. }
            | Instr::Xor { .. }
            | Instr::Neg { .. }
            | Instr::Addi { .. }
            | Instr::Xori { .. }
            | Instr::Andx { .. }
            | Instr::Orx { .. }
            | Instr::Mac { .. }
            | Instr::Sltux { .. } => Family::Alu,
            Instr::Sllx { .. } | Instr::Srlx { .. } | Instr::Rotl { .. } | Instr::Rotr { .. } => {
                Family::Shift
            }
            Instr::Bnz { .. }
            | Instr::Cbnz { .. }
            | Instr::Bgtz { .. }
            | Instr::Cbgtz { .. }
            | Instr::Bra { .. }
            | Instr::Cbra { .. }
            | Instr::Swapbr { .. } => Family::Branch,
            Instr::Exch { .. } | Instr::Mxor { .. } => Family::Memory,
            Instr::Swap { .. } | Instr::Cswap { .. } => Family::Swap,
            Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. } => {
                Family::Park
            }
            Instr::In { .. } | Instr::Out { .. } => Family::Io,
            Instr::Burn { .. } => Family::Burn,
            Instr::Halt | Instr::Illegal => Family::Control,
        }
    }
}

/// The number of registers whose park flag is not [`LIVE`].
fn parked(m: &Machine) -> usize {
    m.park.iter().filter(|&&f| f != LIVE).count()
}

/// Statistics of one run.
pub struct Stats {
    steps: u64,
    ops: [u64; FAMILIES.len()],
    peak_parked: usize,
    final_parked: usize,
    mem_touched: BTreeSet<usize>,
    output_words: usize,
}

impl Stats {
    /// Statistics of a run that starts from `m`.
    pub fn new(m: &Machine) -> Stats {
        let p = parked(m);
        Stats {
            steps: 0,
            ops: [0; FAMILIES.len()],
            peak_parked: p,
            final_parked: p,
            mem_touched: BTreeSet::new(),
            output_words: 0,
        }
    }

    /// Count one completed step from `before` to `after`.
    pub fn record(&mut self, before: &Machine, after: &Machine) {
        self.steps += 1;
        let instr = before
            .prog
            .get(step_pc(before) as usize)
            .map_or(Instr::Illegal, |&w| decode(w));
        self.ops[Family::of(instr) as usize] += 1;
        self.final_parked = parked(after);
        self.peak_parked = self.peak_parked.max(self.final_parked);
        let changed = before.mem.iter().zip(&after.mem).enumerate();
        self.mem_touched
            .extend(changed.filter(|(_, (x, y))| x != y).map(|(k, _)| k));
        self.output_words += after.output.len().saturating_sub(before.output.len());
    }

    fn ops(&self) -> impl Iterator<Item = (&'static str, u64)> + '_ {
        FAMILIES.iter().map(|f| (f.name(), self.ops[*f as usize]))
    }

    /// The text block headed `title`.
    pub fn human(&self, title: &str) -> String {
        let ops: Vec<String> = self.ops().map(|(n, c)| format!("{n}={c}")).collect();
        format!(
            "{title}:\n  steps: {}\n  ops: {}\n  peak_parked: {}\n  final_parked: {}\n  mem_touched: {}\n  output_words: {}\n",
            self.steps,
            ops.join(" "),
            self.peak_parked,
            self.final_parked,
            self.mem_touched.len(),
            self.output_words
        )
    }

    /// The JSON object.
    pub fn json(&self) -> String {
        let ops = self.ops().fold(Obj::default(), |o, (n, c)| o.raw(n, c));
        Obj::default()
            .raw("steps", self.steps)
            .raw("ops", ops.end())
            .raw("peak_parked", self.peak_parked)
            .raw("final_parked", self.final_parked)
            .raw("mem_touched", self.mem_touched.len())
            .raw("output_words", self.output_words)
            .end()
    }
}
