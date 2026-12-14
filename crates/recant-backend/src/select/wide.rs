#![doc = "The 64-bit lane operations of R-MIR. A quotient or remainder lane is a restoring division on lane pairs, 64 steps unrolled as the 32-bit division's 32, checked before and after as that one is; a high product lane is its tree of 32-bit operations on 16-bit digits, selected as any other expression."]

use super::Sel;
use crate::op::{Op, inverse};
use crate::spill::V;
use recant_mir::ir::{BinOp, Expr, Lane, ShiftOp, WideOp};

type Pair = [V; 2];

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}

fn add(a: Expr, b: Expr) -> Expr {
    bin(BinOp::Add, a, b)
}

fn mul(a: Expr, b: Expr) -> Expr {
    bin(BinOp::Mul, a, b)
}

fn less(a: Expr, b: Expr) -> Expr {
    bin(BinOp::Lt, a, b)
}

fn high16(a: Expr) -> Expr {
    Expr::Shift(ShiftOp::Right, Box::new(a), 16)
}

fn low16(a: Expr) -> Expr {
    bin(BinOp::And, a, Expr::Lit(0xffff))
}

fn high32(x: &Expr, y: &Expr) -> Expr {
    let (xl, xh, yl, yh) = (
        low16(x.clone()),
        high16(x.clone()),
        low16(y.clone()),
        high16(y.clone()),
    );
    let middle = add(mul(xh.clone(), yl.clone()), high16(mul(xl.clone(), yl)));
    let carry = high16(add(mul(xl, yh.clone()), low16(middle.clone())));
    add(add(mul(xh, yh), high16(middle)), carry)
}

fn sum_carry(parts: [Expr; 3]) -> (Expr, Expr) {
    let [a, b, c] = parts;
    let ab = add(a, b.clone());
    let abc = add(ab.clone(), c.clone());
    let carry = add(less(ab, b), less(abc.clone(), c));
    (abc, carry)
}

fn sub_pair([x0, x1]: [Expr; 2], [y0, y1]: [Expr; 2]) -> [Expr; 2] {
    let borrow = less(x0.clone(), y0.clone());
    [
        bin(BinOp::Sub, x0, y0),
        bin(BinOp::Sub, bin(BinOp::Sub, x1, y1), borrow),
    ]
}

fn unsigned_high([a0, a1, b0, b1]: &[Expr; 4]) -> [Expr; 2] {
    let (_, middle) = sum_carry([
        high32(a0, b0),
        mul(a0.clone(), b1.clone()),
        mul(a1.clone(), b0.clone()),
    ]);
    let (lo, low_carry) = sum_carry([mul(a1.clone(), b1.clone()), high32(a0, b1), high32(a1, b0)]);
    let lo_sum = add(lo.clone(), middle.clone());
    let hi = add(add(high32(a1, b1), low_carry), less(lo_sum.clone(), middle));
    [lo_sum, hi]
}

pub(crate) fn high_product(lane: Lane, args: &[Expr; 4]) -> Expr {
    let mut high = unsigned_high(args);
    if lane.op == WideOp::SMulHi {
        let [a0, a1, b0, b1] = args;
        let mask = |top: &Expr| {
            bin(
                BinOp::Sub,
                Expr::Lit(0),
                Expr::Shift(ShiftOp::Right, Box::new(top.clone()), 31),
            )
        };
        let and = |x: &Expr, m: &Expr| bin(BinOp::And, x.clone(), m.clone());
        let (ma, mb) = (mask(a1), mask(b1));
        high = sub_pair(high, [and(b0, &ma), and(b1, &ma)]);
        high = sub_pair(high, [and(a0, &mb), and(a1, &mb)]);
    }
    let [lo, hi] = high;
    if lane.hi { hi } else { lo }
}

impl Sel<'_> {
    pub(super) fn wide(&mut self, d: V, lane: Lane, args: &[Expr; 4]) {
        if !lane.op.is_partial() {
            self.xor_into(d, &high_product(lane, args));
            return;
        }
        let [a0, a1, b0, b1] = args;
        self.with2(a0, a1, |s, a0, a1| {
            s.with2(b0, b1, |s, b0, b1| {
                s.divide_pair(d, lane, [a0, a1], [b0, b1])
            })
        });
    }

    fn shift_pair(&mut self, d: Pair, a: Pair, left: bool, i: u32) {
        let (near, far) = if left { (0, 1) } else { (1, 0) };
        let shift = |s: &mut Self, d, a, sh| match sh {
            0 => s.push(Op::Xor(d, a)),
            _ => s.push(Op::Shift { d, a, left, sh }),
        };
        if i >= 32 {
            shift(self, d[far], a[near], i - 32);
            return;
        }
        shift(self, d[0], a[0], i);
        shift(self, d[1], a[1], i);
        if i > 0 {
            self.push(Op::Shift {
                d: d[far],
                a: a[near],
                left: !left,
                sh: 32 - i,
            });
        }
    }

    fn negate_pair_if(&mut self, p: Pair, cond: V, work: Pair) {
        self.push(Op::Cswap(work[0], p[0], cond));
        self.push(Op::Cswap(work[1], p[1], cond));
        let zero = self.alloc();
        self.push(Op::Neg(work[0]));
        self.push(Op::Neg(work[1]));
        self.not_into(zero, work[0]);
        self.push(Op::Add(work[1], zero));
        self.push(Op::Addi(work[1], -1));
        self.not_into(zero, work[0]);
        self.free();
        self.push(Op::Cswap(work[0], p[0], cond));
        self.push(Op::Cswap(work[1], p[1], cond));
    }

    fn check_pair(&mut self, a: Pair, b: Pair, signed: bool) {
        let start = self.out.len();
        let bad = self.alloc();
        let any = self.alloc();
        self.push(Op::Orx(any, b[0], b[1]));
        self.not_into(bad, any);
        let mut temps = 2;
        if signed {
            let [top, low, ones, ma, mb] = [(); 5].map(|_| self.alloc());
            self.push(Op::Xor(top, a[1]));
            self.xor_lit(top, 0x8000_0000);
            self.push(Op::Orx(low, top, a[0]));
            self.push(Op::Andx(ones, b[0], b[1]));
            self.xor_lit(ones, u32::MAX);
            self.not_into(ma, low);
            self.not_into(mb, ones);
            self.push(Op::Andx(bad, ma, mb));
            temps += 5;
        }
        let undo = inverse(&self.out[start..]);
        self.push(Op::AssertZero(bad));
        for op in undo {
            self.push(op);
        }
        for _ in 0..temps {
            self.free();
        }
    }

    fn step(
        &mut self,
        i: u32,
        [r, v, q]: [Pair; 3],
        [flag, work, borrow]: [V; 3],
        [w, s]: [Pair; 2],
    ) {
        self.shift_pair(w, r, false, i);
        let start = self.out.len();
        let [x, eq, lo] = [(); 3].map(|_| self.alloc());
        self.push(Op::Xor(x, w[1]));
        self.push(Op::Xor(x, v[1]));
        self.not_into(eq, x);
        self.push(Op::Sltux(lo, w[0], v[0]));
        let undo = inverse(&self.out[start..]);
        self.push(Op::Sltux(flag, w[1], v[1]));
        self.push(Op::Andx(flag, eq, lo));
        for op in undo {
            self.push(op);
        }
        (0..3).for_each(|_| self.free());
        self.push(Op::Xori(flag, 1));
        self.shift_pair(w, r, false, i);
        self.shift_pair(s, v, true, i);
        self.push(Op::Cswap(w[0], s[0], flag));
        self.push(Op::Cswap(w[1], s[1], flag));
        self.push(Op::Sltux(borrow, r[0], w[0]));
        self.push(Op::Sub(r[0], w[0]));
        self.push(Op::Sub(r[1], w[1]));
        self.push(Op::Sub(r[1], borrow));
        self.xor_lit(w[0], u32::MAX);
        self.push(Op::Sltux(borrow, w[0], r[0]));
        self.xor_lit(w[0], u32::MAX);
        self.push(Op::Cswap(w[0], s[0], flag));
        self.push(Op::Cswap(w[1], s[1], flag));
        self.shift_pair(s, v, true, i);
        let (lane, bit) = (q[(i / 32) as usize], i % 32);
        self.push(Op::Shift {
            d: lane,
            a: flag,
            left: true,
            sh: bit,
        });
        self.push(Op::Shift {
            d: work,
            a: lane,
            left: true,
            sh: 31 - bit,
        });
        self.push(Op::Shift {
            d: flag,
            a: work,
            left: false,
            sh: 31,
        });
        self.push(Op::Shift {
            d: work,
            a: lane,
            left: true,
            sh: 31 - bit,
        });
    }

    fn divide_pair(&mut self, d: V, lane: Lane, a: Pair, b: Pair) {
        let signed = lane.op.is_signed();
        self.check_pair(a, b, signed);
        let start = self.out.len();
        let mut pair = || [self.alloc(), self.alloc()];
        let [r, v, q, w, s] = [(); 5].map(|_| pair());
        let [flag, work, borrow, sign_a, sign_b] = [(); 5].map(|_| self.alloc());
        for k in 0..2 {
            self.push(Op::Xor(r[k], a[k]));
            self.push(Op::Xor(v[k], b[k]));
        }
        if signed {
            self.push(Op::Shift {
                d: sign_a,
                a: a[1],
                left: false,
                sh: 31,
            });
            self.push(Op::Shift {
                d: sign_b,
                a: b[1],
                left: false,
                sh: 31,
            });
            self.negate_pair_if(r, sign_a, w);
            self.negate_pair_if(v, sign_b, w);
        }
        for i in (0..64).rev() {
            self.step(i, [r, v, q], [flag, work, borrow], [w, s]);
        }
        let quotient = lane.op == WideOp::Div || lane.op == WideOp::SDiv;
        let result = if quotient { q } else { r };
        if signed {
            if quotient {
                self.push(Op::Xor(sign_a, sign_b));
            }
            self.negate_pair_if(result, sign_a, w);
        }
        let undo = inverse(&self.out[start..]);
        self.push(Op::Xor(d, result[usize::from(lane.hi)]));
        for op in undo {
            self.push(op);
        }
        (0..15).for_each(|_| self.free());
        self.check_pair(a, b, signed);
    }
}
