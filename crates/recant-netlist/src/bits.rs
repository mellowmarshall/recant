//! The bit-level expansion of R-MIR word updates into a [`Graph`]: a
//! straight-line procedure (one block, `begin … end`) of updates, swaps, and
//! acyclic procedure calls (`call` / `uncall`).
//!
//! - `x ^= e`: one XOR per bit.
//! - `x += e`: a ripple-carry adder for `width <= 4` and a Kogge-Stone
//!   parallel-prefix adder for `width > 4` ([`crate::prefix::add`]); the carry
//!   out of the top bit is not built (words wrap).
//! - `x -= e`: `x + ¬e + 1` on the same adder (the complement is free).
//! - `x rotl= k`, `x rotr= k` with a literal `k`, and `e << k`, `e >> k`:
//!   wiring, no gates.
//! - Expressions: literals (constant bits, folded), values, `+ - ^ & |`,
//!   logical `!` (`a == 0`), `==`, unsigned `<`, and constant shifts.
//!
//! **Width.** The netlist computes the low `width` bits of every word
//! (`1..=32`). For `+ - ^ & |` and `<<` these are exactly the low bits of
//! R-MIR's 32-bit results; a rotation, right shift, `!`, `==`, or `<` inspects
//! high bits, so it needs `width` = 32 ([`expand_with`] refuses it otherwise),
//! except when its operand(s) satisfy `narrow` (every bit from `width` up is 0
//! in R-MIR, e.g. a literal `< 2^width`, an AND with one, a right shift of
//! one, or a Boolean `!`/`==`/`<` result).

use std::collections::HashMap;

use recant_mir::invert;
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Link, Proc, ShiftOp, UpdateOp, Value};

use crate::gates::{Bit, Graph};
use crate::prefix;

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
/// below `2^width`, an AND with such a word, its right shift, or a 1-bit
/// Boolean (`!`, `==`, `<`) result.
fn narrow(e: &Expr, width: usize) -> bool {
    match e {
        Expr::Lit(v) => width >= 32 || v >> width == 0,
        Expr::Bin(BinOp::And, a, b) => narrow(a, width) || narrow(b, width),
        Expr::Shift(ShiftOp::Right, a, _) => narrow(a, width),
        Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, _, _) => width >= 1,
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
    procs: &'a [Proc],
    stack: &'a mut Vec<usize>,
    width: usize,
    words: HashMap<Value, Word>,
}

impl Expand<'_> {
    fn full(&self, what: &str) -> Result<(), String> {
        if self.width == 32 {
            Ok(())
        } else {
            Err(format!("{what} inspects high bits: it needs width 32"))
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<Word, String> {
        Ok(match e {
            Expr::Lit(v) => (0..self.width)
                .map(|i| Bit::Const(v >> i & 1 == 1))
                .collect(),
            Expr::Val(v) => self.words.get(v).ok_or(format!("{v:?} not live"))?.clone(),
            Expr::Bin(op, a_expr, b_expr) => {
                if matches!(op, BinOp::Eq | BinOp::Lt)
                    && !(narrow(a_expr, self.width) && narrow(b_expr, self.width))
                {
                    let what = match op {
                        BinOp::Eq => "equality",
                        _ => "unsigned less-than",
                    };
                    self.full(what)?;
                }
                let (a, b) = (self.expr(a_expr)?, self.expr(b_expr)?);
                let g = &mut *self.g;
                let each = |g: &mut Graph, f: fn(&mut Graph, Bit, Bit) -> Bit| -> Word {
                    a.iter().zip(&b).map(|(x, y)| f(g, *x, *y)).collect()
                };
                match op {
                    BinOp::Add => prefix::add(g, &a, &b, false),
                    BinOp::Sub => {
                        prefix::add(g, &a, &b.iter().map(|x| !*x).collect::<Word>(), true)
                    }
                    BinOp::Xor => each(g, Graph::xor),
                    BinOp::And => each(g, Graph::and),
                    BinOp::Or => each(g, Graph::or),
                    BinOp::Eq => prefix::equal(g, &a, &b),
                    BinOp::Lt => prefix::less_than(g, &a, &b),
                    BinOp::Mul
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
            Expr::Not(a) => {
                if !narrow(a, self.width) {
                    self.full("logical not")?;
                }
                let bits = self.expr(a)?;
                prefix::is_zero(self.g, &bits)
            }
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
                            UpdateOp::Add => prefix::add(self.g, &h, &k, false),
                            UpdateOp::Sub => {
                                let nk: Word = k.iter().map(|x| !*x).collect();
                                prefix::add(self.g, &h, &nk, true)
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
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let callee = self
                    .procs
                    .get(*proc)
                    .ok_or_else(|| format!("unknown procedure index {proc}"))?;
                if self.stack.contains(proc) {
                    return Err(format!(
                        "recursive call to `{}` is not expanded",
                        callee.name
                    ));
                }
                let mut arg_words = Vec::with_capacity(args.len());
                for v in args.iter() {
                    let w = self
                        .words
                        .remove(&v)
                        .ok_or_else(|| format!("{v:?} not live at call to `{}`", callee.name))?;
                    arg_words.push(w);
                }
                self.stack.push(*proc);
                let out = match dir {
                    Dir::Forward => expand_inner(
                        self.g, callee, self.procs, self.stack, self.width, arg_words,
                    ),
                    Dir::Backward => {
                        let inv = invert::proc(callee);
                        expand_inner(self.g, &inv, self.procs, self.stack, self.width, arg_words)
                    }
                };
                self.stack.pop();
                let out = out?;
                if out.len() != results.len() {
                    return Err(format!(
                        "{}: {} results for {} values",
                        callee.name,
                        out.len(),
                        results.len()
                    ));
                }
                for (dst, w) in results.iter().zip(out) {
                    self.words.insert(dst, w);
                }
            }
            Instr::Mem { .. } => return Err("memory accesses are not expanded".into()),
            Instr::Flag { .. } => return Err("park flags are not expanded".into()),
        }
        Ok(())
    }
}

fn expand_inner(
    g: &mut Graph,
    p: &Proc,
    procs: &[Proc],
    stack: &mut Vec<usize>,
    width: usize,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    if width == 0 || width > 32 {
        return Err(format!("width {width} is out of range 1..=32"));
    }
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
        procs,
        stack,
        width,
        words: head.iter().zip(start).collect(),
    };
    for i in &b.body {
        x.instr(i)?;
    }
    tail.iter()
        .map(|v| {
            x.words
                .remove(&v)
                .ok_or(format!("{v:?} not live at the end"))
        })
        .collect()
}

/// Expand `p` (one block, `begin(…) … end(…)`) at `width` bits on the
/// words `start` (one per store variable) with no procedure table; the words
/// at its end.
pub fn expand(
    g: &mut Graph,
    p: &Proc,
    width: usize,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    expand_with(g, p, &[], width, start)
}

/// Expand `p` at `width` bits (`1..=32`) on `start`, resolving acyclic
/// `call` and `uncall` instructions against `procs`.
pub fn expand_with(
    g: &mut Graph,
    p: &Proc,
    procs: &[Proc],
    width: usize,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    let mut stack = Vec::new();
    expand_inner(g, p, procs, &mut stack, width, start)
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
