//! Execution statistics for `--stats`: completed steps, the instruction
//! family of each, park pressure, the data words a run changed, and the
//! words it wrote to the output log.

use recant_emu::encoding::decode;
use recant_emu::family::{FAMILIES, Family};
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{LIVE, Machine};
use recant_emu::trace::step_pc;

use crate::cli_json::Obj;

/// The number of registers whose park flag is not [`LIVE`].
fn parked(m: &Machine) -> usize {
    m.park.iter().filter(|&&f| f != LIVE).count()
}

#[derive(Clone, Copy)]
enum Effect {
    None,
    Exch { addr: usize, prev: u32 },
    Park { reg: Reg, was_parked: bool },
    Out { prev_len: usize },
}

#[derive(Clone, Copy)]
pub struct StepCapture {
    family: Family,
    effect: Effect,
}

impl StepCapture {
    pub fn of(m: &Machine) -> StepCapture {
        let instr = m
            .prog
            .get(step_pc(m) as usize)
            .map_or(Instr::Illegal, |&w| decode(w));
        let family = Family::of(instr);
        let effect = match instr {
            Instr::Exch { a, .. } if m.exists(a) => {
                let addr = m.reg(a) as usize;
                m.mem
                    .get(addr)
                    .copied()
                    .map_or(Effect::None, |prev| Effect::Exch { addr, prev })
            }
            Instr::Park { d } | Instr::Wake { d } | Instr::Parkz { d } | Instr::Wakez { d } => {
                Effect::Park {
                    reg: d,
                    was_parked: m.park_flag(d) != LIVE,
                }
            }
            Instr::Out { .. } => Effect::Out {
                prev_len: m.output.len(),
            },
            _ => Effect::None,
        };
        StepCapture { family, effect }
    }
}

/// Statistics of one run.
pub struct Stats {
    steps: u64,
    ops: [u64; FAMILIES.len()],
    peak_parked: usize,
    final_parked: usize,
    mem_seen: Vec<u64>,
    mem_touched: usize,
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
            mem_seen: vec![0; m.mem.len().div_ceil(64)],
            mem_touched: 0,
            output_words: 0,
        }
    }

    fn touch_mem(&mut self, addr: usize) {
        if let Some(slot) = self.mem_seen.get_mut(addr / 64) {
            let bit = 1u64 << (addr % 64);
            if *slot & bit == 0 {
                *slot |= bit;
                self.mem_touched += 1;
            }
        }
    }

    pub fn commit(&mut self, step: StepCapture, after: &Machine) {
        self.steps += 1;
        self.ops[step.family as usize] += 1;
        match step.effect {
            Effect::None => {}
            Effect::Exch { addr, prev } => {
                if after.mem.get(addr).is_some_and(|&w| w != prev) {
                    self.touch_mem(addr);
                }
            }
            Effect::Park { reg, was_parked } => {
                let now_parked = after.park_flag(reg) != LIVE;
                if !was_parked && now_parked {
                    self.final_parked += 1;
                    self.peak_parked = self.peak_parked.max(self.final_parked);
                } else if was_parked && !now_parked {
                    self.final_parked -= 1;
                }
            }
            Effect::Out { prev_len } => {
                self.output_words += after.output.len().saturating_sub(prev_len);
            }
        }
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
            self.mem_touched,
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
            .raw("mem_touched", self.mem_touched)
            .raw("output_words", self.output_words)
            .end()
    }
}
