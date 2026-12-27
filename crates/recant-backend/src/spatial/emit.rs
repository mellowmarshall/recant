use super::layout::Ring;
use super::schedule::Issue;
use super::{SpatialBackendError, SpatialMemoryMap};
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
struct Code(Vec<Instr>);

impl Code {
    /// Materialize both halves in a clean register. A half-turn is its own
    /// inverse, so reversing the prefix also clears the register after use.
    fn constant(&mut self, d: Reg, value: u32, body: impl FnOnce(&mut Self)) {
        let start = self.0.len();
        let high = (value >> 16) as u16;
        let low = value as u16;
        if high != 0 {
            self.0.push(Instr::Xori { d, imm: high });
            self.0.push(Instr::Rotl {
                d,
                sh: Reg::from_bits(16),
            });
        }
        if low != 0 {
            self.0.push(Instr::Xori { d, imm: low });
        }
        let end = self.0.len();
        body(self);
        for i in (start..end).rev() {
            self.0.push(self.0[i]);
        }
    }

    fn at(&mut self, addr: usize, body: impl FnOnce(&mut Self, Reg)) {
        if addr == 0 {
            body(self, Reg::ZERO);
        } else {
            let a = Reg::from_bits(3);
            self.constant(a, addr as u32, |code| body(code, a));
        }
    }

    fn exchange(&mut self, d: Reg, addr: usize) {
        self.at(addr, |code, a| code.0.push(Instr::Exch { d, a }));
    }

    fn zero(&mut self, d: Reg) {
        self.0.extend([Instr::Parkz { d }, Instr::Wakez { d }]);
    }

    /// On success the high bits and the scratch register are both zero.
    /// PARKZ traps with TNull before an out-of-range value can be sent.
    fn width(&mut self, a: Reg, bits: u16) {
        if bits < 32 {
            let d = Reg::from_bits(2);
            self.0.push(Instr::Srlx {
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
            code.0.push(Instr::Mxor { d: check, a });
            code.zero(check);
            code.0.push(Instr::Exch { d: data, a });
        });
    }

    /// Local words always have a home in RAM. Only r1 (data), r2 (constant
    /// or guard) and r3 (address) are live inside an expansion.
    fn update(&mut self, addr: usize, body: impl FnOnce(&mut Self, Reg)) {
        let d = Reg::from_bits(1);
        self.exchange(d, addr);
        body(self, d);
        self.exchange(d, addr);
    }

    fn add(&mut self, d: Reg, imm: u32) {
        if sext16(imm as u16) == imm {
            self.0.push(Instr::Addi { d, imm: imm as u16 });
        } else {
            let s = Reg::from_bits(2);
            self.constant(s, imm, |code| code.0.push(Instr::Add { d, s }));
        }
    }

    fn assemble(
        self,
        memory: &SpatialMemoryMap,
        pops: Vec<Pop>,
    ) -> Result<Image, SpatialBackendError> {
        u32::try_from(self.0.len()).map_err(|_| SpatialBackendError::ProgramLimit)?;
        let header = format!(".mem {}\n", memory.words);
        let mut asm = header.clone();
        for instr in &self.0 {
            writeln!(asm, "{instr}").unwrap();
        }
        let program = assemble(&asm[header.len()..]).map_err(SpatialBackendError::Assembly)?;
        let words = program.machine.prog.to_vec();
        if words.len() != self.0.len()
            || words.iter().zip(self.0).any(|(&word, instr)| {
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
    order: &[Issue],
) -> Result<Image, SpatialBackendError> {
    use ChannelOp::*;
    let mut code = Code::default();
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
                    code.0.push(Instr::Mxor { d, a });
                    code.width(d, widths[&id]);
                    code.0.push(Instr::Mxor { d, a });
                });
            }
        }
    }
    for step in order {
        let base = memory.regions[&step.region].start;
        match step.op {
            Send { channel, reg } | Unrecv { channel, reg } => {
                code.move_word(base + reg, step.slot.unwrap(), widths[&channel]);
            }
            Recv { channel, .. } | Unsend { channel, .. } | Commit { channel } => {
                let addr = step.slot.unwrap();
                pops.push(Pop {
                    pc: code.0.len(),
                    channel,
                    addr,
                });
                let dst = match step.op {
                    Recv { reg, .. } | Unsend { reg, .. } => base + reg,
                    _ => receipts.get_mut(&channel).unwrap().next().unwrap(),
                };
                code.move_word(addr, dst, 32);
            }
            AddImm { reg, imm } => code.update(base + reg, |code, d| code.add(d, imm)),
            RotlImm { reg, bits } => code.update(base + reg, |code, d| {
                code.0.push(Instr::Rotl {
                    d,
                    sh: Reg::from_bits(bits),
                });
            }),
            XorReg { dst, src } => code.update(base + dst, |code, d| {
                code.at(base + src, |code, a| code.0.push(Instr::Mxor { d, a }));
            }),
            SwapReg { a, b } => {
                if a != b {
                    code.update(base + a, |code, d| code.exchange(d, base + b));
                }
            }
        }
    }
    code.0.push(Instr::Halt);
    code.assemble(memory, pops)
}
