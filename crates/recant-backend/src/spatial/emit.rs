use super::layout::Ring;
use super::schedule::Issue;
use super::{SpatialBackendError, SpatialMemoryMap};
use crate::spatial_opt::emit as opt;
use recant_emu::asm::assemble;
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Reg, sext16};
use recant_mir::spatial::{ChannelId, ChannelOp, SpatialProgram};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Observe a pop in EXCH-RAM immediately before the first instruction of
/// the operation. The word may be overwritten by the next use of the slot.
#[derive(Clone, Debug)]
pub(super) struct Pop {
    pub pc: usize,
    pub channel: ChannelId,
    pub addr: usize,
}

pub(super) struct Image {
    pub asm: String,
    pub words: Vec<u32>,
    pub pops: Vec<Pop>,
}

#[derive(Default)]
pub(crate) struct Code {
    pub(crate) ops: Vec<Instr>,
    pub(crate) slots: BTreeMap<usize, Reg>,
}

impl Code {
    /// Materialize both halves in a clean register. A half-turn is its own
    /// inverse, so reversing the prefix also clears the register after use.
    pub(crate) fn materialize(&mut self, d: Reg, value: u32) {
        let high = (value >> 16) as u16;
        let low = value as u16;
        if high != 0 {
            self.ops.push(Instr::Xori { d, imm: high });
            self.ops.push(Instr::Rotl {
                d,
                sh: Reg::from_bits(16),
            });
        }
        if low != 0 {
            self.ops.push(Instr::Xori { d, imm: low });
        }
    }

    pub(crate) fn constant(&mut self, d: Reg, value: u32, body: impl FnOnce(&mut Self)) {
        let start = self.ops.len();
        self.materialize(d, value);
        let end = self.ops.len();
        body(self);
        self.uncompute(start..end);
    }

    pub(crate) fn uncompute(&mut self, prefix: std::ops::Range<usize>) {
        for i in prefix.rev() {
            self.ops.push(self.ops[i]);
        }
    }

    fn at(&mut self, addr: usize, body: impl FnOnce(&mut Self, Reg)) {
        if addr == 0 {
            body(self, Reg::ZERO);
        } else if let Some(&a) = self.slots.get(&addr) {
            body(self, a);
        } else {
            let a = Reg::from_bits(3);
            self.constant(a, addr as u32, |code| body(code, a));
        }
    }

    pub(crate) fn exchange(&mut self, d: Reg, addr: usize) {
        self.at(addr, |code, a| code.ops.push(Instr::Exch { d, a }));
    }

    fn zero(&mut self, d: Reg) {
        self.ops.extend([Instr::Parkz { d }, Instr::Wakez { d }]);
    }

    /// On success the high bits and the scratch register are both zero.
    /// PARKZ traps with TNull before an out-of-range value can be sent.
    fn width(&mut self, a: Reg, bits: u16) {
        if bits < 32 {
            let d = Reg::from_bits(2);
            self.ops.push(Instr::Srlx {
                d,
                a,
                sh: Reg::from_bits(u32::from(bits)),
            });
            self.zero(d);
        }
    }

    fn move_word(&mut self, src: usize, dst: usize, bits: u16) {
        let data = Reg::from_bits(1);
        let check = Reg::from_bits(2);
        self.exchange(data, src);
        self.width(data, bits);
        self.at(dst, |code, a| {
            code.ops.push(Instr::Mxor { d: check, a });
            code.zero(check);
            code.ops.push(Instr::Exch { d: data, a });
        });
    }

    /// A direct local update borrows r1 (data), r2 (constant or guard)
    /// and r3 (address) and restores them before the next expansion.
    fn update(&mut self, addr: usize, body: impl FnOnce(&mut Self, Reg)) {
        let d = Reg::from_bits(1);
        self.exchange(d, addr);
        body(self, d);
        self.exchange(d, addr);
    }

    pub(crate) fn add(&mut self, d: Reg, imm: u32) {
        if sext16(imm as u16) == imm {
            self.ops.push(Instr::Addi { d, imm: imm as u16 });
        } else {
            let s = Reg::from_bits(2);
            self.constant(s, imm, |code| code.ops.push(Instr::Add { d, s }));
        }
    }

    pub(crate) fn local(&mut self, base: usize, op: ChannelOp) {
        use ChannelOp::*;
        match op {
            AddImm { reg, imm } => self.update(base + reg, |code, d| code.add(d, imm)),
            RotlImm { reg, bits } => self.update(base + reg, |code, d| {
                code.ops.push(Instr::Rotl {
                    d,
                    sh: Reg::from_bits(bits),
                });
            }),
            XorReg { dst, src } => self.update(base + dst, |code, d| {
                code.at(base + src, |code, a| code.ops.push(Instr::Mxor { d, a }));
            }),
            SwapReg { a, b } => {
                if a != b {
                    self.update(base + a, |code, d| code.exchange(d, base + b));
                }
            }
            _ => unreachable!("FIFO operation in local block"),
        }
    }

    fn assemble(
        self,
        memory: &SpatialMemoryMap,
        pops: Vec<Pop>,
    ) -> Result<Image, SpatialBackendError> {
        u32::try_from(self.ops.len()).map_err(|_| SpatialBackendError::ProgramLimit)?;
        let header = format!(".mem {}\n", memory.words);
        let mut asm = header.clone();
        for instr in &self.ops {
            writeln!(asm, "{instr}").unwrap();
        }
        let program = assemble(&asm[header.len()..]).map_err(SpatialBackendError::Assembly)?;
        let words = program.machine.prog.to_vec();
        if words.len() != self.ops.len()
            || words.iter().zip(self.ops).any(|(&word, instr)| {
                instr == Instr::Illegal
                    || instr.is_horizon()
                    || decode(word) != instr
                    || encode(instr) != word
            })
        {
            return Err(SpatialBackendError::Encoding);
        }
        Ok(Image { asm, words, pops })
    }
}

pub(super) fn emit(
    p: &SpatialProgram,
    memory: &SpatialMemoryMap,
    rings: &BTreeMap<ChannelId, Ring>,
    mut order: &[Issue],
    optimized: bool,
) -> Result<Image, SpatialBackendError> {
    use ChannelOp::*;
    let mut code = Code::default();
    if optimized {
        opt::cache_slots(&mut code, order);
    }
    let prefix = code.ops.len();
    let mut start = prefix;
    let mut pops = Vec::new();
    let mut receipts = memory.receipts.clone();
    let widths: BTreeMap<_, _> = p
        .topology
        .channels
        .iter()
        .map(|c| (c.id, c.word_bits))
        .collect();
    for (&id, ring) in rings {
        if widths[&id] < 32 {
            for addr in memory.channels[&id].clone().take(ring.len) {
                code.at(addr, |code, a| {
                    let d = Reg::from_bits(1);
                    code.ops.push(Instr::Mxor { d, a });
                    code.width(d, widths[&id]);
                    code.ops.push(Instr::Mxor { d, a });
                });
            }
        }
    }
    while let Some((step, rest)) = order.split_first() {
        let base = memory.regions[&step.region].start;
        if optimized && step.slot.is_none() {
            let count = opt::locals(&mut code, base, order);
            order = &order[count..];
            continue;
        }
        order = rest;
        match step.op {
            Send { channel, reg } | Unrecv { channel, reg } => {
                code.move_word(base + reg, step.slot.unwrap(), widths[&channel]);
            }
            Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
                let addr = step.slot.unwrap();
                if optimized {
                    opt::compact(&mut code.ops, start);
                    start = code.ops.len();
                }
                pops.push(Pop {
                    pc: code.ops.len(),
                    channel,
                    addr,
                });
                let dst = match step.op {
                    Recv { reg, .. } | Unsend { reg, .. } => base + reg,
                    _ => receipts.get_mut(&channel).unwrap().next().unwrap(),
                };
                code.move_word(addr, dst, 32);
                if optimized && matches!(step.op, Commit { .. }) {
                    opt::compact(&mut code.ops, start);
                    start = code.ops.len();
                }
            }
            op => code.local(base, op),
        }
    }
    if optimized {
        opt::compact(&mut code.ops, start);
        code.uncompute(0..prefix);
    }
    code.ops.push(Instr::Halt);
    code.assemble(memory, pops)
}
