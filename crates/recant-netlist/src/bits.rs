//! The bit-level expansion of R-MIR word updates into a [`Graph`]: a
//! straight-line procedure (one block, `begin … end`) of updates and swaps.
//!
//! - `x ^= e`: one XOR per bit.
//! - `x += e`: a ripple-carry adder, bit `i`: `p = x_i ⊕ e_i`,
//!   `s_i = p ⊕ c_i`, `c_{i+1} = p ? c_i : x_i` (when `p` is 0, `x_i = e_i`
//!   is the carry); bit 0 takes `c_1 = x_0 ∧ e_0`, and the carry out of the
//!   top bit is not built (words wrap).
//! - `x -= e`: `x + ¬e + 1` on the same adder (the complement is free; bit
//!   0 takes `c_1 = x_0 ∨ ¬e_0`).
//! - `x rotl= k`, `x rotr= k` with a literal `k`, and `e << k`, `e >> k`:
//!   wiring, no gates.
//! - Expressions: literals (constant bits, folded), values, `+ - ^ & |`
//!   and constant shifts.
//!
//! **Width.** The netlist computes the low `width` bits of every word.
//! For `+ - ^ & |` and `<<` these are exactly the low bits of R-MIR's
//! 32-bit results; a rotation or a right shift moves high bits down, so it
//! needs `width` = 32 ([`expand`] refuses it otherwise), but for a right
//! shift of a word whose bits from `width` up are 0 (`narrow`: an AND
//! with a literal below `2^width`, as `(x & 15) >> 3` at 4 bits, #1086).

use std::collections::HashMap;

use recant_mir::ir::{BinOp, Expr, Instr, Link, Proc, ShiftOp, UpdateOp, Value};

use crate::gates::{Bit, Graph};

/// A word: its low bits, bit 0 first.
pub type Word = Vec<Bit>;

/// A ripple-carry sum `x + y + cin` (`width` bits, no carry out).
pub fn ripple(g: &mut Graph, x: &[Bit], y: &[Bit], cin: bool) -> Word {
    let mut out = Vec::with_capacity(x.len());
    let mut c = Bit::Const(cin);
    for i in 0..x.len() {
        let p = g.xor(x[i], y[i]);
        out.push(g.xor(p, c));
        if i + 1 < x.len() {
            c = if i == 0 {
                if cin {
                    g.or(x[0], y[0])
                } else {
                    g.and(x[0], y[0])
                }
            } else {
                g.mux(p, c, x[i])
            };
        }
    }
    out
}

/// `x` turned left by `k` (bit `i` moves to bit `i + k`).
pub fn rotl(x: &[Bit], k: usize) -> Word {
    let n = x.len();
    (0..n).map(|i| x[(i + n - k % n) % n]).collect()
}

/// Whether every bit of `e` from `width` up is 0 in R-MIR: a literal
/// below `2^width`, an AND with such a word, or its right shift.
fn narrow(e: &Expr, width: usize) -> bool {
    match e {
        Expr::Lit(v) => width >= 32 || v >> width == 0,
        Expr::Bin(BinOp::And, a, b) => narrow(a, width) || narrow(b, width),
        Expr::Shift(ShiftOp::Right, a, _) => narrow(a, width),
        _ => false,
    }
}

fn shift(x: &[Bit], op: ShiftOp, k: u32) -> Word {
    let n = x.len();
    let k = k as usize;
    (0..n)
        .map(|i| match op {
            ShiftOp::Left if i >= k => x[i - k],
            ShiftOp::Right if i + k < n => x[i + k],
            _ => Bit::Const(false),
        })
        .collect()
}

struct Expand<'a> {
    g: &'a mut Graph,
    width: usize,
    words: HashMap<Value, Word>,
}

impl Expand<'_> {
    fn full(&self, what: &str) -> Result<(), String> {
        if self.width == 32 {
            Ok(())
        } else {
            Err(format!("{what} moves high bits down: it needs width 32"))
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<Word, String> {
        Ok(match e {
            Expr::Lit(v) => (0..self.width)
                .map(|i| Bit::Const(v >> i & 1 == 1))
                .collect(),
            Expr::Val(v) => self.words.get(v).ok_or(format!("{v:?} not live"))?.clone(),
            Expr::Bin(op, a, b) => {
                let (a, b) = (self.expr(a)?, self.expr(b)?);
                let g = &mut *self.g;
                let each = |g: &mut Graph, f: fn(&mut Graph, Bit, Bit) -> Bit| -> Word {
                    a.iter().zip(&b).map(|(x, y)| f(g, *x, *y)).collect()
                };
                match op {
                    BinOp::Add => ripple(g, &a, &b, false),
                    BinOp::Sub => ripple(g, &a, &b.iter().map(|x| !*x).collect::<Word>(), true),
                    BinOp::Xor => each(g, Graph::xor),
                    BinOp::And => each(g, Graph::and),
                    BinOp::Or => each(g, Graph::or),
                    BinOp::Eq
                    | BinOp::Lt
                    | BinOp::Mul
                    | BinOp::Shl
                    | BinOp::Shr
                    | BinOp::Sar
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::SDiv
                    | BinOp::SRem => {
                        return Err(format!("operator {op:?} is not expanded"));
                    }
                }
            }
            Expr::Shift(op, a, k) => {
                if *op == ShiftOp::Right && !narrow(a, self.width) {
                    self.full("a right shift")?;
                }
                shift(&self.expr(a)?, *op, *k)
            }
            Expr::Not(_) => return Err("logical not is not expanded".into()),
            Expr::Wide(..) => return Err("a 64-bit lane operation is not expanded".into()),
        })
    }

    fn instr(&mut self, i: &Instr) -> Result<(), String> {
        match i {
            Instr::Update { op, dst, src, e } => {
                let h = self.words.remove(src).ok_or(format!("{src:?} not live"))?;
                let out = match op {
                    UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor => {
                        let k = self.expr(e)?;
                        match op {
                            UpdateOp::Add => ripple(self.g, &h, &k, false),
                            UpdateOp::Sub => {
                                let nk: Word = k.iter().map(|x| !*x).collect();
                                ripple(self.g, &h, &nk, true)
                            }
                            _ => h.iter().zip(&k).map(|(x, y)| self.g.xor(*x, *y)).collect(),
                        }
                    }
                    UpdateOp::Rotl | UpdateOp::Rotr => {
                        self.full("a rotation")?;
                        let Expr::Lit(k) = e else {
                            return Err("a rotation by a variable amount is not wiring".into());
                        };
                        let k = (k & 31) as usize;
                        rotl(&h, if *op == UpdateOp::Rotl { k } else { 32 - k })
                    }
                };
                self.words.insert(*dst, out);
            }
            Instr::Swap { dst, src } => {
                let a = self.words.remove(&src.0).ok_or("swap of a dead value")?;
                let b = self.words.remove(&src.1).ok_or("swap of a dead value")?;
                self.words.insert(dst.0, b);
                self.words.insert(dst.1, a);
            }
            Instr::Call { .. } => return Err("calls are not expanded".into()),
            Instr::Mem { .. } => return Err("memory accesses are not expanded".into()),
            Instr::Flag { .. } => return Err("park flags are not expanded".into()),
        }
        Ok(())
    }
}

/// Expand `p` (one block, `begin(…) … end(…)`) at `width` bits on the
/// words `start` (one per store variable); the words at its end.
pub fn expand(
    g: &mut Graph,
    p: &Proc,
    width: usize,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    let [b] = p.blocks.as_slice() else {
        return Err(format!("{}: {} blocks, not one", p.name, p.blocks.len()));
    };
    let (Link::Ends(head), Link::Ends(tail)) = (&b.head, &b.tail) else {
        return Err(format!("{}: not a straight-line block", p.name));
    };
    if head.len() != start.len() {
        return Err(format!(
            "{}: {} words for {} values",
            p.name,
            start.len(),
            head.len()
        ));
    }
    let mut x = Expand {
        g,
        width,
        words: head.iter().copied().zip(start).collect(),
    };
    for i in &b.body {
        x.instr(i)?;
    }
    tail.iter()
        .map(|v| {
            x.words
                .remove(v)
                .ok_or(format!("{v:?} not live at the end"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(g: &mut Graph, var: usize, w: usize) -> Word {
        (0..w).map(|i| g.input(var, i)).collect()
    }

    fn value(w: &[Bit], vals: &[bool]) -> u32 {
        w.iter()
            .enumerate()
            .map(|(i, b)| u32::from(b.value(vals)) << i)
            .sum()
    }

    /// The adder and the subtractor at 4 bits on every pair, and the
    /// rotations and shifts as wiring.
    #[test]
    fn ripple_adds_and_subtracts_and_wiring_moves_bits() {
        let mut g = Graph::default();
        let (x, y) = (word(&mut g, 0, 4), word(&mut g, 1, 4));
        let sum = ripple(&mut g, &x, &y, false);
        let ny: Word = y.iter().map(|b| !*b).collect();
        let diff = ripple(&mut g, &x, &ny, true);
        for a in 0..16u32 {
            for b in 0..16u32 {
                let vals = g.eval(&|v, i| [a, b][v] >> i & 1 == 1);
                assert_eq!(value(&sum, &vals), (a + b) & 15, "{a} + {b}");
                assert_eq!(value(&diff, &vals), a.wrapping_sub(b) & 15, "{a} - {b}");
            }
        }
        let mut g = Graph::default();
        let x = word(&mut g, 0, 32);
        let v = 0x8000_0001u32;
        let vals = g.eval(&|_, i| v >> i & 1 == 1);
        assert_eq!(value(&rotl(&x, 7), &vals), v.rotate_left(7));
        assert_eq!(value(&shift(&x, ShiftOp::Right, 25), &vals), v >> 25);
        assert_eq!(value(&shift(&x, ShiftOp::Left, 7), &vals), v << 7);
    }
}
