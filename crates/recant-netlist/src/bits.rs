//! The bit-level expansion of R-MIR procedures into a [`Graph`]: word updates,
//! swaps, acyclic procedure calls (`call` / `uncall`), statically total
//! `if c then t else f fi d` diamonds (including desugared `assert` and
//! `local`/`delocal`), and statically constant-folded bounded loops
//! ([`crate::control`]).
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
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Proc, ShiftOp, UpdateOp, Value};

use crate::control;
use crate::gates::{Bit, Graph, MAX_NODES};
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
pub(crate) fn narrow(e: &Expr, width: usize) -> bool {
    match e {
        Expr::Lit(v) => width >= 32 || v >> width == 0,
        Expr::Bin(BinOp::And, a, b) => narrow(a, width) || narrow(b, width),
        Expr::Shift(ShiftOp::Right, a, _) => narrow(a, width),
        Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, _, _) => true,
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

pub(crate) struct ExpandCtx<'a> {
    pub(crate) g: &'a mut Graph,
    procs: &'a [Proc],
    stack: Vec<usize>,
    width: usize,
    pub(crate) block_steps: usize,
    add_cancel: HashMap<(Word, Word), Word>,
    sub_cancel: HashMap<(Word, Word), Word>,
}

impl ExpandCtx<'_> {
    fn full(&self, what: &str) -> Result<(), String> {
        if self.width == 32 {
            Ok(())
        } else {
            Err(format!("{what} inspects high bits: it needs width 32"))
        }
    }

    fn word_add(&mut self, a: &[Bit], b: &[Bit]) -> Word {
        let key = (a.to_vec(), b.to_vec());
        if let Some(orig) = self.add_cancel.get(&key) {
            return orig.clone();
        }
        let sum = prefix::add(self.g, a, b, false);
        self.sub_cancel
            .insert((sum.clone(), b.to_vec()), a.to_vec());
        self.sub_cancel
            .insert((sum.clone(), a.to_vec()), b.to_vec());
        sum
    }

    fn word_sub(&mut self, a: &[Bit], b: &[Bit]) -> Word {
        let key = (a.to_vec(), b.to_vec());
        if let Some(orig) = self.sub_cancel.get(&key) {
            return orig.clone();
        }
        let nb: Word = b.iter().map(|x| !*x).collect();
        let diff = prefix::add(self.g, a, &nb, true);
        self.add_cancel
            .insert((diff.clone(), b.to_vec()), a.to_vec());
        self.add_cancel
            .insert((b.to_vec(), diff.clone()), a.to_vec());
        diff
    }

    pub(crate) fn check_nodes(&self) -> Result<(), String> {
        if self.g.nodes.len() > MAX_NODES {
            Err(format!("netlist exceeded {MAX_NODES} gate nodes"))
        } else {
            Ok(())
        }
    }

    pub(crate) fn eval_cond(
        &mut self,
        words: &HashMap<Value, Word>,
        e: &Expr,
        what: &str,
    ) -> Result<Bit, String> {
        if !narrow(e, self.width) {
            self.full(what)?;
        }
        let w = self.eval_expr(words, e)?;
        let bit = prefix::or_tree(self.g, &w);
        self.check_nodes()?;
        Ok(bit)
    }

    fn eval_expr(&mut self, words: &HashMap<Value, Word>, e: &Expr) -> Result<Word, String> {
        Ok(match e {
            Expr::Lit(v) => (0..self.width)
                .map(|i| Bit::Const(v >> i & 1 == 1))
                .collect(),
            Expr::Val(v) => words.get(v).ok_or(format!("{v:?} not live"))?.clone(),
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
                let (a, b) = (
                    self.eval_expr(words, a_expr)?,
                    self.eval_expr(words, b_expr)?,
                );
                match op {
                    BinOp::Add => self.word_add(&a, &b),
                    BinOp::Sub => self.word_sub(&a, &b),
                    BinOp::Xor => a.iter().zip(&b).map(|(x, y)| self.g.xor(*x, *y)).collect(),
                    BinOp::And => a.iter().zip(&b).map(|(x, y)| self.g.and(*x, *y)).collect(),
                    BinOp::Or => a.iter().zip(&b).map(|(x, y)| self.g.or(*x, *y)).collect(),
                    BinOp::Eq => prefix::equal(self.g, &a, &b),
                    BinOp::Lt => prefix::less_than(self.g, &a, &b),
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
                shift(&self.eval_expr(words, a)?, *op, *k)
            }
            Expr::Not(a) => {
                if !narrow(a, self.width) {
                    self.full("logical not")?;
                }
                let bits = self.eval_expr(words, a)?;
                prefix::is_zero(self.g, &bits)
            }
            Expr::Wide(..) => return Err("a 64-bit lane operation is not expanded".into()),
        })
    }

    pub(crate) fn step_instr(
        &mut self,
        words: &mut HashMap<Value, Word>,
        i: &Instr,
    ) -> Result<(), String> {
        match i {
            Instr::Update { op, dst, src, e } => {
                let h = words.remove(src).ok_or(format!("{src:?} not live"))?;
                let out = match op {
                    UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor => {
                        let k = self.eval_expr(words, e)?;
                        match op {
                            UpdateOp::Add => self.word_add(&h, &k),
                            UpdateOp::Sub => self.word_sub(&h, &k),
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
                words.insert(*dst, out);
            }
            Instr::Swap { dst, src } => {
                let a = words.remove(&src.0).ok_or("swap of a dead value")?;
                let b = words.remove(&src.1).ok_or("swap of a dead value")?;
                words.insert(dst.0, b);
                words.insert(dst.1, a);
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
                    let w = words
                        .remove(&v)
                        .ok_or_else(|| format!("{v:?} not live at call to `{}`", callee.name))?;
                    arg_words.push(w);
                }
                self.stack.push(*proc);
                let out = match dir {
                    Dir::Forward => control::expand_proc(self, callee, arg_words),
                    Dir::Backward => {
                        let inv = invert::proc(callee);
                        control::expand_proc(self, &inv, arg_words)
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
                    words.insert(dst, w);
                }
            }
            Instr::Mem { .. } => return Err("memory accesses are not expanded".into()),
            Instr::Flag { .. } => return Err("park flags are not expanded".into()),
        }
        self.check_nodes()
    }
}

/// Expand `p` at `width` bits (`1..=32`) on `start` (one word per store
/// variable) with no procedure table; the words at its end.
pub fn expand(
    g: &mut Graph,
    p: &Proc,
    width: usize,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    expand_with(g, p, &[], width, start)
}

/// Expand `p` at `width` bits (`1..=32`) on `start`, resolving acyclic
/// `call`/`uncall` instructions against `procs`, statically total `if`
/// diamonds, and statically constant-folded bounded loops.
pub fn expand_with(
    g: &mut Graph,
    p: &Proc,
    procs: &[Proc],
    width: usize,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    if width == 0 || width > 32 {
        return Err(format!("width {width} is out of range 1..=32"));
    }
    let mut ctx = ExpandCtx {
        g,
        procs,
        stack: Vec::new(),
        width,
        block_steps: 0,
        add_cancel: HashMap::new(),
        sub_cancel: HashMap::new(),
    };
    control::expand_proc(&mut ctx, p, start)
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
