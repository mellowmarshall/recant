use super::LiftError;
use crate::Lifted;
use recant_mir::ir::{BinOp, Expr, Instr, ShiftOp, UpdateOp, Value};
use recant_mir::spatial::ChannelOp::{self, AddImm, RotlImm, XorReg};
use std::collections::BTreeMap;
use std::ops::Range;

pub(crate) struct Circuit {
    pub ops: Vec<ChannelOp>,
    pub words: usize,
    slots: BTreeMap<Value, usize>,
}

impl Circuit {
    pub fn compile(lift: &Lifted, name: &str) -> Result<Self, LiftError> {
        let refused = || LiftError::Unsupported(name.to_owned());
        let [block] = lift.module.main.blocks.as_slice() else {
            return Err(refused());
        };
        if lift.memory.is_some() || !lift.panics.is_empty() || !lift.module.procs.is_empty() {
            return Err(refused());
        }
        let mut circuit = Self {
            ops: Vec::new(),
            words: lift.module.vars.len(),
            slots: block.head.values().iter().zip(0..).collect(),
        };
        for instr in &block.body {
            let Instr::Update { op, src, dst, e } = instr else {
                return Err(refused());
            };
            let reg = circuit.slots[src];
            circuit
                .update(reg, *op, e, lift.module.vars.len())
                .ok_or_else(refused)?;
            circuit.slots.insert(*dst, reg);
        }
        if block
            .tail
            .values()
            .iter()
            .enumerate()
            .any(|(i, v)| circuit.slots[&v] != i)
        {
            return Err(refused());
        }
        Ok(circuit)
    }

    fn update(&mut self, reg: usize, op: UpdateOp, e: &Expr, tmp: usize) -> Option<()> {
        use UpdateOp::*;
        match (op, e) {
            (Xor, _) => self.xor(reg, e, tmp)?,
            (Add | Sub, Expr::Lit(k)) => self.ops.push(AddImm {
                reg,
                imm: if op == Add { *k } else { k.wrapping_neg() },
            }),
            (Add | Sub, Expr::Val(v)) => self.accumulate(reg, self.slots[v], tmp, op == Sub),
            (Rotl | Rotr, Expr::Lit(k)) => {
                self.rotate(reg, if op == Rotl { *k } else { k.wrapping_neg() })
            }
            _ => return None,
        }
        (self.ops.len() <= super::lower::MAX_STEPS).then_some(())
    }

    fn rotate(&mut self, reg: usize, bits: u32) {
        let bits = bits % 32;
        if bits != 0 {
            self.ops.push(RotlImm { reg, bits });
        }
    }

    fn copy_and_undo(&mut self, start: usize, dst: usize, src: usize) {
        let end = self.ops.len();
        self.ops.push(XorReg { dst, src });
        self.undo(start..end);
    }

    fn undo(&mut self, range: Range<usize>) {
        for i in range.rev() {
            self.ops
                .push(self.ops[i].invert().expect("local reversible gate"));
        }
    }

    fn xor(&mut self, dst: usize, e: &Expr, tmp: usize) -> Option<()> {
        use BinOp::*;
        let start = self.ops.len();
        match e {
            Expr::Val(v) => self.ops.push(XorReg {
                dst,
                src: self.slots[v],
            }),
            Expr::Lit(imm) => {
                self.words = self.words.max(tmp + 1);
                self.ops.push(AddImm {
                    reg: tmp,
                    imm: *imm,
                });
                self.copy_and_undo(start, dst, tmp);
            }
            Expr::Bin(Xor, a, b) => {
                self.xor(dst, a, tmp)?;
                self.xor(dst, b, tmp)?;
            }
            Expr::Bin(And, a, b) => match (&**a, &**b) {
                (value, Expr::Lit(k)) | (Expr::Lit(k), value) => {
                    self.masked(dst, value, *k, 0, tmp)?
                }
                _ => return None,
            },
            Expr::Bin(op @ (Add | Sub), a, b) => {
                let (value, rhs) = match (&**a, &**b) {
                    (lit @ Expr::Lit(_), value) if *op == Add => (value, lit),
                    args => args,
                };
                self.words = self.words.max(tmp + 1);
                self.xor(tmp, value, tmp + 1)?;
                match rhs {
                    Expr::Lit(k) => self.ops.push(AddImm {
                        reg: tmp,
                        imm: if *op == Add { *k } else { k.wrapping_neg() },
                    }),
                    Expr::Val(v) => self.accumulate(tmp, self.slots[v], tmp + 1, *op == Sub),
                    _ => return None,
                }
                self.copy_and_undo(start, dst, tmp);
            }
            Expr::Shift(op, value, bits) if *bits < 32 => {
                let (mask, rotate) = match op {
                    ShiftOp::Left => (u32::MAX >> bits, *bits),
                    ShiftOp::Right => (u32::MAX << bits, bits.wrapping_neg()),
                };
                self.masked(dst, value, mask, rotate, tmp)?;
            }
            Expr::Bin(Or, a, b) => {
                let (Expr::Shift(ShiftOp::Left, x, l), Expr::Shift(ShiftOp::Right, y, r)) =
                    (&**a, &**b)
                else {
                    return None;
                };
                if x != y || l.checked_add(*r) != Some(32) {
                    return None;
                }
                self.masked(dst, x, u32::MAX, *l, tmp)?;
            }
            _ => return None,
        }
        (self.ops.len() <= super::lower::MAX_STEPS).then_some(())
    }

    /// Adding bit 30 toggles that bit and carries its previous value into
    /// bit 31. Cancel the unchanged bits and remove the fixed toggle.
    fn bit(&mut self, src: usize, i: u32, dst: usize, position: u32) {
        let shift = 30u32.wrapping_sub(i);
        self.rotate(src, shift);
        self.ops.push(XorReg { dst, src });
        self.ops.push(AddImm {
            reg: dst,
            imm: 1 << 30,
        });
        self.ops.push(XorReg { dst, src });
        self.rotate(src, shift.wrapping_neg());
        self.ops.push(AddImm {
            reg: dst,
            imm: 3 << 30,
        });
        self.rotate(dst, position.wrapping_add(1));
    }

    /// The spatial AST adder's conditional double. For a zero bit the
    /// complement conjugates the first addition into a subtraction.
    fn conditional_double(&mut self, reg: usize, bit: usize, imm: u32) {
        let flip = XorReg { dst: reg, src: bit };
        self.ops.extend([
            AddImm {
                reg: bit,
                imm: u32::MAX,
            },
            flip,
            AddImm { reg, imm },
            flip,
            AddImm { reg: bit, imm: 1 },
            AddImm { reg, imm },
        ]);
    }

    /// Bits 1 through 31 contribute even increments. For the units bit,
    /// compute the carry first, using bit 2 of (a + 2b + 1) for bits a,b.
    fn accumulate(&mut self, dst: usize, src: usize, tmp: usize, subtract: bool) {
        self.words = self.words.max(tmp + 3);
        let start = self.ops.len();
        self.bit(src, 0, tmp, 0);
        let units = start..self.ops.len();
        let carry = self.ops.len();
        self.bit(dst, 0, tmp + 1, 1);
        self.ops.push(XorReg {
            dst: tmp + 1,
            src: tmp,
        });
        self.ops.push(AddImm {
            reg: tmp + 1,
            imm: 1,
        });
        self.bit(tmp + 1, 2, tmp + 2, 0);
        let setup = carry..self.ops.len();
        self.conditional_double(dst, tmp + 2, 1);
        self.undo(setup);
        self.ops.push(XorReg { dst, src: tmp });
        self.undo(units);
        for i in 1..32 {
            let begin = self.ops.len();
            self.bit(src, i, tmp, 0);
            let setup = begin..self.ops.len();
            self.conditional_double(dst, tmp, 1 << (i - 1));
            self.undo(setup);
        }
        if subtract {
            self.ops[start..].reverse();
            for op in &mut self.ops[start..] {
                *op = op.invert().expect("local reversible gate");
            }
        }
    }

    fn masked(
        &mut self,
        dst: usize,
        value: &Expr,
        mut mask: u32,
        rotate: u32,
        tmp: usize,
    ) -> Option<()> {
        if let Expr::Shift(op, inner, k) = value
            && *k < 32
        {
            let (bits, kept) = match op {
                ShiftOp::Left => (*k, mask >> k),
                ShiftOp::Right => (k.wrapping_neg(), mask << k),
            };
            return self.masked(dst, inner, kept, rotate.wrapping_add(bits), tmp);
        }
        let start = self.ops.len();
        let (src, t) = if let Expr::Val(v) = value {
            (self.slots[v], tmp)
        } else {
            self.xor(tmp, value, tmp + 1)?;
            (tmp, tmp + 1)
        };
        let end = self.ops.len();
        self.words = self.words.max(t + 1);
        if mask.count_ones() > 16 {
            let copy = self.ops.len();
            self.ops.push(XorReg { dst: t, src });
            self.rotate(t, rotate);
            self.copy_and_undo(copy, dst, t);
            mask = !mask;
        }
        while mask != 0 {
            let i = mask.trailing_zeros();
            mask &= mask - 1;
            let copy = self.ops.len();
            self.bit(src, i, t, rotate.wrapping_add(i));
            self.copy_and_undo(copy, dst, t);
        }
        self.undo(start..end);
        (self.ops.len() <= super::lower::MAX_STEPS).then_some(())
    }
}
