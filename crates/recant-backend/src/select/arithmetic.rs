use super::Sel;
use crate::op::{Op, inverse};
use crate::spill::V;
use recant_mir::ir::{BinOp, Expr, UpdateOp};

impl Sel<'_> {
    fn shift_bits(&mut self, d: V, a: V, left: bool, sh: u32) {
        self.push(Op::Shift { d, a, left, sh });
    }

    fn xor_bit(&mut self, d: V, a: V, bit: u32, scratch: V) {
        self.shift_bits(scratch, a, true, 31 - bit);
        self.shift_bits(d, scratch, false, 31);
        self.shift_bits(scratch, a, true, 31 - bit);
    }

    pub(super) fn variable_shift(&mut self, d: V, op: BinOp, a: V, count: V) {
        let start = self.out.len();
        let wide = self.alloc();
        let bit = self.alloc();
        let work = self.alloc();
        let candidate = self.alloc();
        let fill = self.alloc();
        let unchanged = self.alloc();
        self.shift_bits(wide, count, false, 5);
        let mut prev = a;
        for i in 0..5 {
            let n = 1 << i;
            let next = self.alloc();
            let start = self.out.len();
            self.shift_bits(candidate, prev, op == BinOp::Shl, n);
            if op == BinOp::Sar {
                self.shift_bits(bit, prev, false, 31);
                self.xor_lit(fill, u32::MAX << (32 - n));
                self.push(Op::Mac(candidate, bit, fill));
                self.xor_lit(fill, u32::MAX << (32 - n));
                self.shift_bits(bit, prev, false, 31);
            }
            let prep = self.out[start..].to_vec();
            self.xor_bit(bit, count, i, work);
            self.push(Op::Xor(unchanged, prev));
            self.push(Op::Cswap(candidate, unchanged, bit));
            self.push(Op::Xor(next, unchanged));
            self.push(Op::Cswap(candidate, unchanged, bit));
            self.push(Op::Xor(unchanged, prev));
            self.xor_bit(bit, count, i, work);
            for op in inverse(&prep) {
                self.push(op);
            }
            prev = next;
        }
        if op == BinOp::Sar {
            self.shift_bits(bit, a, false, 31);
            self.push(Op::Sub(fill, bit));
            self.shift_bits(bit, a, false, 31);
        }
        self.push(Op::Cswap(fill, prev, wide));
        self.copy_uncompute(d, prev, start, 11);
    }

    fn copy_uncompute(&mut self, d: V, result: V, start: usize, temporaries: usize) {
        let prep = inverse(&self.out[start..]);
        self.push(Op::Xor(d, result));
        for op in prep {
            self.push(op);
        }
        for _ in 0..temporaries {
            self.free();
        }
    }

    fn neg_if(&mut self, d: V, cond: V, work: V) {
        self.push(Op::Cswap(work, d, cond));
        self.push(Op::Neg(work));
        self.push(Op::Cswap(work, d, cond));
    }

    fn division_check(&mut self, a: V, b: V, signed: bool) {
        let bad = self.alloc();
        self.not_into(bad, b);
        self.push(Op::AssertZero(bad));
        self.not_into(bad, b);
        if signed {
            let da = self.alloc();
            let db = self.alloc();
            let ma = self.alloc();
            let mb = self.alloc();
            let start = self.out.len();
            self.push(Op::Xor(da, a));
            self.push(Op::Xor(db, b));
            self.xor_lit(da, 0x8000_0000);
            self.xor_lit(db, u32::MAX);
            self.not_into(ma, da);
            self.not_into(mb, db);
            self.push(Op::Andx(bad, ma, mb));
            let prep = inverse(&self.out[start..]);
            self.push(Op::AssertZero(bad));
            for op in prep {
                self.push(op);
            }
            for _ in 0..4 {
                self.free();
            }
        }
        self.free();
    }

    pub(super) fn divide(&mut self, d: V, op: BinOp, a: V, b: V) {
        let signed = matches!(op, BinOp::SDiv | BinOp::SRem);
        let quotient = matches!(op, BinOp::Div | BinOp::SDiv);
        self.division_check(a, b, signed);
        let start = self.out.len();
        let r = self.alloc();
        let q = self.alloc();
        let divisor = self.alloc();
        let flag = self.alloc();
        let work = self.alloc();
        let delta = self.alloc();
        let sign_a = self.alloc();
        let sign_b = self.alloc();
        self.push(Op::Xor(r, a));
        self.push(Op::Xor(divisor, b));
        if signed {
            self.shift_bits(sign_a, a, false, 31);
            self.shift_bits(sign_b, b, false, 31);
            self.neg_if(r, sign_a, work);
            self.neg_if(divisor, sign_b, work);
        }
        for i in (0..32).rev() {
            self.shift_bits(work, r, false, i);
            self.push(Op::Sltux(flag, work, divisor));
            self.push(Op::Xori(flag, 1));
            self.shift_bits(work, r, false, i);
            self.shift_bits(delta, divisor, true, i);
            self.push(Op::Cswap(work, delta, flag));
            self.push(Op::Sub(r, work));
            self.push(Op::Cswap(work, delta, flag));
            self.shift_bits(delta, divisor, true, i);
            self.shift_bits(q, flag, true, i);
            self.xor_bit(flag, q, i, work);
        }
        let result = if quotient { q } else { r };
        if signed {
            if quotient {
                self.push(Op::Xor(sign_a, sign_b));
            }
            self.neg_if(result, sign_a, work);
        }
        self.copy_uncompute(d, result, start, 8);
        self.division_check(a, b, signed);
    }
    /// The update `d := d op e`.
    pub fn update(&mut self, op: UpdateOp, d: V, e: &Expr) {
        if e.can_assert() {
            self.with_temp(
                |s, t| s.fresh(t, e),
                |s, t| match op {
                    UpdateOp::Xor => s.push(Op::Xor(d, t)),
                    UpdateOp::Add => s.push(Op::Add(d, t)),
                    UpdateOp::Sub => s.push(Op::Sub(d, t)),
                    UpdateOp::Rotl | UpdateOp::Rotr => s.rotate_reg(d, t, op == UpdateOp::Rotl),
                },
            );
            return;
        }
        match op {
            UpdateOp::Add => self.add_into(d, e, false),
            UpdateOp::Sub => self.add_into(d, e, true),
            UpdateOp::Xor => self.xor_into(d, e),
            UpdateOp::Rotl => self.rotate(d, e, true),
            UpdateOp::Rotr => self.rotate(d, e, false),
        }
    }

    /// Rotate `d` left (`left`) or right by the low 5 bits of `e`.
    pub fn rotate(&mut self, d: V, e: &Expr, left: bool) {
        if let Expr::Lit(k) = e {
            if k & 31 != 0 {
                self.push(Op::Rot {
                    d,
                    left,
                    sh: k & 31,
                });
            }
            return;
        }
        self.with1(e, |s, a| s.rotate_reg(d, a, left));
    }

    fn rotate_reg(&mut self, d: V, a: V, left: bool) {
        let c = self.alloc();
        self.push(Op::RotV { d, a, c, left });
        self.free();
    }
}
