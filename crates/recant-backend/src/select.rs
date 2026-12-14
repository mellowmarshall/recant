//! Instruction selection for updates and expressions (spec/lang/README.md,
//! the PISA-T column; spec/core/README.md for the rotation by a variable).
//!
//! Each function emits code that changes only its target register: `d ^=
//! e` ([`Sel::xor_into`]), `d += e` or `d -= e` ([`Sel::add_into`]), or a
//! rotation of `d` ([`Sel::rotate`]). `e` never reads `d` (core R-CHK, or
//! `d` is a fresh temporary). Every temporary is computed into a register
//! that holds 0, used, and uncomputed by the inverse of its code, so it
//! holds 0 again when the code ends.
//!
//! The code of each operation is its lowering rule's template
//! ([`crate::rules::RULES`]); this table says which rules each update
//! selects.
//!
//! | Update | Selection |
//! |---|---|
//! | `x += y`, `x -= y` | `add`, `sub` |
//! | `x += k`, `x -= k` | `addi` (±k) when ±k is in -32767..=32767 (nothing for 0) |
//! | `x += y * z`, `x -= y * z` | `mac`; `neg`, `mac`, `neg` |
//! | `x += a + b`, `x += a - b` | the two parts in turn (also for `-=`) |
//! | `x ^= y`, `x ^= k` | `xor`; `xori` (k < 2^16), else `xorhi` (k >> 16) then `xori` (k & 0xffff) |
//! | `x ^= a ^ b` | the two parts in turn |
//! | `x ^= y & z`, `y \| z`, `y < z` | `andx`, `orx`, `sltux` |
//! | `x ^= a & (y ^ u32::MAX)` (`patterns::match_andn`) | `xor x, a; andx x, a, y` (`a ^ (a & y)`, #760) |
//! | `x ^= (u ^ u32::MAX) & (y ^ u32::MAX)` | `xor x, u; xorhi`/`xori` (`u32::MAX`); `xor x, y; andx x, u, y` |
//! | `x ^= a \| b` (no bit can be 1 in both, `patterns::disjoint_or`) | as `x ^= a ^ b`: the two parts in turn |
//! | `x ^= y << k`, `y >> k` | `sllx`, `srlx` (k < 32; nothing for k ≥ 32) |
//! | `x ^= !y` | `not` (y <ᵤ 1, with a temporary w) |
//! | `x ^= a == b` | `u := a ^ b`, then as `!u` |
//! | `x ^= !!a`, `x ^= !(a == b)` | `sltux` with r0 as `a` (0 <ᵤ u) |
//! | `x rotl= k`, `x rotr= k` | `rotl`, `rotr` by k mod 32 (nothing for k mod 32 = 0) |
//! | `x rotl= e`, `x rotr= e` | `rotlv`, `rotrv` (temporary c) |
//! | `x ^= b ^ (c * (a ^ b))` (`c` boolean, unwrapping `!!`) | `cswap`, `xor`, `cswap` (distinct operands) |
//! | `x ^= (!!c) * y` (`c` non-boolean, distinct from `y`) | `cswap`, `xor`, `cswap` with zero temp |
//! | `x ^= c * y` (`c` boolean) | `m := c; neg m; andx x, m, y` |
//!
//! | `x <=> m[e]`, `x ^= m[e]` | `exch`, `mxor` when `e` is proven below `msize` (`flow::mem::proven`); else `exch-guarded`, `mxor-guarded` (the bounds guard, temporaries t and m) |
//! | `park x`, `parkz x`, `wake x`, `wakez x` | `park`, `parkz`, `wake`, `wakez` |
//! | `burn x` | `burn` (`BURN x; BURN w`, w a zero temporary) |
//!
//! An operand that is not a variable is computed into a temporary first;
//! any other `x += e` computes `e` into a temporary and adds it. A memory
//! address is computed as an operand.
//!
//! **Parked variables.** In a module that parks or wakes
//! ([`crate::regs::Layout::parks`]), a statement's or condition's code
//! names every variable in a register that it reads or writes (one in the
//! frame is never parked) on every path: PISA-T traps
//! (`TPark`) only on an instruction that names a parked register, and the
//! core stops (`SParked`) on a statement that reads or writes one. Code
//! that would not name one on every path ([`Op::named`]: `x += 0`, `x ^=
//! y << 32`, `x rotl= y`, whose `ROTL x` the clear bits of `y` skip)
//! starts with `XORI v, 0` for each such variable `v` ([`Sel::names`]).
//! A statement that stops does so before any effect (#347): code that
//! writes a variable before an instruction that names another one (`x +=
//! y + z`: `ADD x, y` before `ADD x, z`) starts with `XORI z, 0`, and
//! code that names one only before its last write (`y`) ends with `XORI
//! y, 0`, as a backward run meets that write first ([`Sel::finish`]).
//!
//! Registers are named with [`V`]; temporaries are a stack whose depth
//! names them. [`crate::spill::assign`] gives each name a PISA-T register.
//!
//! **Two modes.** [`Mode::Uncompute`] (the only mode of a registers-only
//! layout) uncomputes each temporary right after its use, so at most the
//! expression's depth of temporaries is live, but uncomputing a temporary
//! computes its operands' temporaries again: the code doubles with each
//! level of nesting. When more than its cap would be live, the selection
//! fails ([`Sel::finish`]). [`Mode::Keep`] (a spilled layout's fallback)
//! keeps every temporary to the end of the code, then runs the inverse of
//! every operation that wrote a temporary, in reverse order: each node is
//! computed once and uncomputed once, and the temporaries past the pool go
//! to the frame. Those operations read only variables and temporaries,
//! never the update's target or the condition register (core R-CHK), so
//! their inverse gives every temporary back its 0 and leaves the result.

mod arithmetic;
mod patterns;
mod wide;

pub(crate) use patterns::{is_nonzero_eq, is_zero_eq, match_branch_ne};

use crate::op::{Op, extend_inverse};
use crate::regs::{Home, Layout};
use crate::spill::V;
use patterns::{
    Andn, BoolAndLt, disjoint_or, imm, is_bool, is_neg_bool, match_andn, match_bool_and_lt,
    match_bool_mul, match_const_offset, match_eq_zero, match_select, strip_xor_zero,
    unwrap_bool_cond,
};
use recant_mir::ir::{BinOp, Expr, FlagOp, MemOp, ShiftOp, Value};

/// How the selector uncomputes temporaries (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Each right after its use, with at most `cap` live at once.
    Uncompute {
        /// The most temporaries live at once.
        cap: u32,
    },
    /// All at the end.
    Keep,
}

/// The selector: emits operations for one statement or condition.
pub struct Sel<'a> {
    mode: Mode,
    /// The temporaries live now.
    depth: u32,
    pub(crate) peak_depth: u32,
    pub(crate) used_with_temp: bool,
    /// Upper bound on emitted operations in [`Mode::Uncompute`] before giving up.
    max_ops: usize,
    /// More than the cap (or `max_ops`) were needed: the selection is given up.
    over: bool,
    reg: &'a dyn Fn(Value) -> V,
    out: Vec<Op<V>>,
    /// Nesting inside `with_temp` compute blocks in [`Mode::Keep`].
    in_compute: u32,
    /// Operations to undo at the end in [`Mode::Keep`].
    undo: Vec<Op<V>>,
    /// The variables the code must name ([`Sel::names`]).
    named: Vec<V>,
}

impl<'a> Sel<'a> {
    /// A selector in `mode` that reads value `v` from register `reg(v)`.
    pub fn new(reg: &'a dyn Fn(Value) -> V, mode: Mode) -> Sel<'a> {
        Sel {
            mode,
            depth: 0,
            peak_depth: 0,
            used_with_temp: false,
            max_ops: usize::MAX,
            over: false,
            reg,
            out: Vec::new(),
            in_compute: 0,
            undo: Vec::new(),
            named: Vec::new(),
        }
    }

    /// Abort [`Mode::Uncompute`] once its emitted operations exceed `max_ops`,
    /// preventing exponential code blowup on deep trees (e.g., 16-bit `bitreverse`).
    pub(crate) fn with_max_ops(mut self, max_ops: usize) -> Self {
        self.max_ops = max_ops;
        self
    }

    /// In a module where stop-discipline / park flags apply (`layout.stops()`,
    /// i.e. `Compiled::uses_memory()`), the code must name `d` and every
    /// variable `e` reads (module doc, Parked variables): [`Sel::finish`] adds
    /// `XORI v, 0` where it does not so a `TPark` stop precedes any register
    /// update. A variable in the frame is left out: it is never parked (a park
    /// or wake of one is refused), and its check would cost spill moves too.
    pub fn names(&mut self, layout: Layout, d: Option<V>, e: &Expr) {
        if !layout.stops() {
            return;
        }
        let parkable = |v: V| !matches!(v, V::Var(i) if matches!(layout.home(i), Home::Word(_)));
        if let Some(v) = d
            && parkable(v)
        {
            self.named.push(v);
        }
        e.each_value(&mut |v| {
            let r = (self.reg)(v);
            if parkable(r) {
                self.named.push(r);
            }
        });
    }

    /// The code: in [`Mode::Keep`] with the inverse of every operation that
    /// wrote a temporary after it. In [`Mode::Uncompute`], when more than
    /// the cap were live, the temporaries the code needs at that point
    /// (the cap + 1).
    pub fn finish(mut self) -> Result<Vec<Op<V>>, u32> {
        if let Mode::Uncompute { cap } = self.mode
            && self.over
        {
            return Err(cap + 1);
        }
        if self.mode == Mode::Keep {
            extend_inverse(&self.undo, &mut self.out);
        }
        if !self.named.is_empty() {
            let (first, last) = self.checks();
            self.out.extend(last);
            if !first.is_empty() {
                self.out.splice(0..0, first);
            }
        }
        Ok(self.out)
    }

    /// The `XORI v, 0` that go first and last (module doc, Parked
    /// variables), for each variable `v` [`Sel::names`] listed: one first
    /// when no operation up to the first that writes another variable
    /// names `v` (a forward run meets that one first), and one last when
    /// none from the last such operation on names it (a backward run meets
    /// that one first). With no such operation (`v` is the target, which
    /// is written only by an instruction that names it), one first when
    /// none names it.
    fn checks(&mut self) -> (Vec<Op<V>>, Vec<Op<V>>) {
        let (mut first, mut last): (Vec<Op<V>>, Vec<Op<V>>) = (Vec::new(), Vec::new());
        for v in std::mem::take(&mut self.named) {
            let named = |o: &Op<V>| o.named_small().contains(&v);
            let other = |o: &Op<V>| {
                matches!(o, Op::AssertZero(_))
                    || o.writes_small()
                        .iter()
                        .any(|&w| matches!(w, V::Var(_)) && w != v)
            };
            let upto = self
                .out
                .iter()
                .position(other)
                .map_or(self.out.len(), |i| i + 1);
            if !self.out[..upto].iter().chain(&first).any(named) {
                first.push(Op::Xori(v, 0));
            }
            if let Some(from) = self.out.iter().rposition(other)
                && !self.out[from..].iter().chain(&last).any(named)
            {
                last.push(Op::Xori(v, 0));
            }
        }
        (first, last)
    }

    fn push(&mut self, o: Op<V>) {
        if self.over {
            return;
        }
        self.out.push(o);
        if self.mode == Mode::Keep && self.in_compute > 0 {
            self.undo.push(o);
        } else if matches!(self.mode, Mode::Uncompute { .. }) && self.out.len() > self.max_ops {
            self.over = true;
        }
    }

    /// The next free temporary (it holds 0).
    fn alloc(&mut self) -> V {
        self.depth += 1;
        self.peak_depth = self.peak_depth.max(self.depth);
        if let Mode::Uncompute { cap } = self.mode {
            self.over |= self.depth > cap;
        }
        V::Temp(self.depth - 1)
    }

    /// Free the last temporary allocated (it holds 0 again).
    fn free(&mut self) {
        self.depth -= 1;
    }

    /// Compute into a fresh temporary with `compute`, run `then` on it, and
    /// uncompute it (in [`Mode::Keep`], at the end of the code).
    fn with_temp(&mut self, compute: impl FnOnce(&mut Self, V), then: impl FnOnce(&mut Self, V)) {
        if self.over {
            return;
        }
        self.used_with_temp = true;
        let t = self.alloc();
        if self.mode == Mode::Keep {
            self.in_compute += 1;
            compute(self, t);
            self.in_compute -= 1;
            then(self, t);
            return;
        }
        let start = self.out.len();
        compute(self, t);
        if self.over {
            return;
        }
        let end = self.out.len();
        then(self, t);
        if self.over {
            return;
        }
        let count = end - start;
        if self.out.len().saturating_add(count) > self.max_ops {
            self.over = true;
            return;
        }
        self.out.reserve(count);
        for i in (start..end).rev() {
            self.out[i].push_inverse(&mut self.out);
        }
        self.free();
    }

    /// Run `then` on a register holding the value of `e`: the variable's
    /// own register, or a temporary.
    fn with1(&mut self, e: &Expr, then: impl FnOnce(&mut Self, V)) {
        match strip_xor_zero(e) {
            Expr::Val(v) => then(self, (self.reg)(*v)),
            e => self.with_temp(|s, t| s.fresh(t, e), then),
        }
    }

    /// If `e` is a direct variable read, its register; `None` when [`Sel::with1`]
    /// allocates a fresh temporary.
    fn var_reg(&self, e: &Expr) -> Option<V> {
        match e {
            Expr::Val(v) => Some((self.reg)(*v)),
            _ => None,
        }
    }

    /// `t := e` for a register `t` that holds 0: a sum, difference or
    /// product is added into it, anything else exclusive-ored. A negation
    /// `0 - b` or constant offset `k + x` / `x + k` / `x - k` (for non-trivial
    /// `x` and `ADDI`-fitting `±k`) is computed into `t` and adjusted in place,
    /// saving a temporary and its uncompute.
    fn fresh(&mut self, t: V, e: &Expr) {
        if let Expr::Bin(BinOp::Sub, a, b) = e
            && matches!(a.as_ref(), Expr::Lit(0))
            && !matches!(
                b.as_ref(),
                Expr::Lit(_) | Expr::Val(_) | Expr::Bin(BinOp::Add | BinOp::Sub, ..)
            )
        {
            self.fresh(t, b);
            self.push(Op::Neg(t));
            return;
        }
        if let Some((x, i)) = match_const_offset(e) {
            self.fresh(t, x);
            if i != 0 {
                self.push(Op::Addi(t, i));
            }
            return;
        }
        match e {
            Expr::Bin(BinOp::Add | BinOp::Sub, ..) => self.add_into(t, e, false),
            Expr::Bin(BinOp::Mul, a, b) => {
                if !self.try_bool_mul(t, a, b) {
                    self.add_into(t, e, false);
                }
            }
            _ => self.xor_into(t, e),
        }
    }

    /// Lower `d ^= c * x` (or `d += c * x` when `d` is fresh zero) for a
    /// non-literal boolean factor `c` via `CSWAP` (for `!!`-wrapped non-bool
    /// `c` with distinct operands, or negated-bool `x`) or `NEG` + `ANDX`.
    /// Returns `false` when callers must fall back to `MAC`.
    fn try_bool_mul(&mut self, d: V, a: &Expr, b: &Expr) -> bool {
        let Some((c, sc, x)) = match_bool_mul(a, b) else {
            return false;
        };
        if !is_bool(sc) || is_neg_bool(x) {
            let (rc_v, ra_v) = (self.var_reg(sc), self.var_reg(x));
            if rc_v.is_none() || rc_v != ra_v {
                self.with1(sc, |s, rc| {
                    s.with1(x, |s, ra| {
                        let z = s.alloc();
                        debug_assert!(z != ra && rc != z && rc != ra);
                        s.push(Op::Cswap(z, ra, rc));
                        s.push(Op::Xor(d, z));
                        s.push(Op::Cswap(z, ra, rc));
                        s.free();
                    });
                });
                return true;
            }
        }
        if !is_neg_bool(x) {
            let cond = if is_bool(sc) { sc } else { c };
            self.with_temp(
                |s, m| {
                    s.fresh(m, cond);
                    s.push(Op::Neg(m));
                },
                |s, m| {
                    s.with1(x, |s, rx| s.push(Op::Andx(d, m, rx)));
                },
            );
            return true;
        }
        false
    }

    fn with2(&mut self, a: &Expr, b: &Expr, then: impl FnOnce(&mut Self, V, V)) {
        self.with1(a, |s, ra| s.with1(b, |s, rb| then(s, ra, rb)))
    }

    /// `d ^= k`.
    fn xor_lit(&mut self, d: V, k: u32) {
        let (hi, lo) = ((k >> 16) as u16, k as u16);
        if hi != 0 {
            self.push(Op::XorHi(d, hi));
        }
        if lo != 0 {
            self.push(Op::Xori(d, lo));
        }
    }

    /// `d ^= (u == 0)`, as `d ^= u <ᵤ 1`.
    fn not_into(&mut self, d: V, u: V) {
        let w = self.alloc();
        self.push(Op::Not(d, u, w));
        self.free();
    }

    /// `d ^= e`.
    pub fn xor_into(&mut self, d: V, e: &Expr) {
        match e {
            Expr::Lit(k) => self.xor_lit(d, *k),
            Expr::Val(v) => self.push(Op::Xor(d, (self.reg)(*v))),
            Expr::Bin(BinOp::Xor, a, b) => {
                if let Some((c, x, y)) = match_select(e) {
                    let (sc, sx, sy) = (unwrap_bool_cond(c), strip_xor_zero(x), strip_xor_zero(y));
                    if !matches!(sc, Expr::Lit(_)) && !matches!(sy, Expr::Lit(0)) {
                        let (rc_v, ra_v, rb_v) =
                            (self.var_reg(sc), self.var_reg(sx), self.var_reg(sy));
                        let diff = |u: Option<V>, v: Option<V>| u.is_none() || u != v;
                        if matches!(sx, Expr::Lit(0)) {
                            if diff(rc_v, rb_v) {
                                self.with1(sc, |s, rc| {
                                    s.with1(sy, |s, rb| {
                                        let z = s.alloc();
                                        debug_assert!(z != rb && rc != z && rc != rb);
                                        s.push(Op::Cswap(z, rb, rc));
                                        s.push(Op::Xor(d, rb));
                                        s.push(Op::Cswap(z, rb, rc));
                                        s.free();
                                    });
                                });
                                return;
                            }
                        } else if diff(ra_v, rb_v) && diff(rc_v, ra_v) && diff(rc_v, rb_v) {
                            self.with1(sc, |s, rc| {
                                s.with2(sx, sy, |s, ra, rb| {
                                    debug_assert!(ra != rb && rc != ra && rc != rb);
                                    s.push(Op::Cswap(ra, rb, rc));
                                    s.push(Op::Xor(d, rb));
                                    s.push(Op::Cswap(ra, rb, rc));
                                });
                            });
                            return;
                        }
                    }
                }
                self.xor_into(d, a);
                self.xor_into(d, b);
            }
            Expr::Bin(BinOp::And, a, b) => match match_bool_and_lt(a, b) {
                Some(BoolAndLt::Direct(x, bool_s)) => {
                    self.with2(x, bool_s, |s, rx, rb| s.push(Op::Sltux(d, rx, rb)));
                }
                Some(BoolAndLt::Eq(u, v, bool_s)) => {
                    self.with_temp(
                        |s, t| s.zero_diff(t, u, v),
                        |s, t| s.with1(bool_s, |s, rb| s.push(Op::Sltux(d, t, rb))),
                    );
                }
                None => match match_andn(a, b) {
                    Some(Andn::One(other, y)) => self.with2(other, y, |s, ra, ry| {
                        s.push(Op::Xor(d, ra));
                        s.push(Op::Andx(d, ra, ry));
                    }),
                    Some(Andn::Both(x, y)) => self.with2(x, y, |s, rx, ry| {
                        s.push(Op::Xor(d, rx));
                        s.xor_lit(d, u32::MAX);
                        s.push(Op::Xor(d, ry));
                        s.push(Op::Andx(d, rx, ry));
                    }),
                    None => self.with2(a, b, |s, ra, rb| s.push(Op::Andx(d, ra, rb))),
                },
            },
            Expr::Bin(BinOp::Or, a, b) if disjoint_or(a, b) => {
                self.xor_into(d, a);
                self.xor_into(d, b);
            }
            Expr::Bin(op @ (BinOp::Or | BinOp::Lt), a, b) => {
                let op = *op;
                self.with2(a, b, |s, ra, rb| {
                    s.push(match op {
                        BinOp::Or => Op::Orx(d, ra, rb),
                        _ => Op::Sltux(d, ra, rb),
                    });
                });
            }
            Expr::Bin(BinOp::Eq, a, b) => match match_eq_zero(a, b) {
                Some(other) => self.with1(other, |s, u| s.not_into(d, u)),
                None => self.with_temp(|s, u| s.zero_diff(u, a, b), |s, u| s.not_into(d, u)),
            },
            Expr::Bin(BinOp::Mul, a, b) => {
                if !self.try_bool_mul(d, a, b) {
                    self.with_temp(
                        |s, t| s.add_into(t, e, false),
                        |s, t| {
                            s.push(Op::Xor(d, t));
                        },
                    );
                }
            }
            Expr::Bin(BinOp::Add | BinOp::Sub, ..) => {
                self.with_temp(
                    |s, t| s.fresh(t, e),
                    |s, t| {
                        s.push(Op::Xor(d, t));
                    },
                );
            }
            Expr::Bin(op, a, b) => self.with2(a, b, |s, a, b| {
                if op.is_shift() {
                    s.variable_shift(d, *op, a, b);
                } else {
                    s.divide(d, *op, a, b);
                }
            }),
            Expr::Not(a) => self.xor_not(d, a),
            Expr::Wide(lane, args) => self.wide(d, *lane, args),
            Expr::Shift(op, a, k) => {
                if *k < 32 {
                    let (left, sh) = (*op == ShiftOp::Left, *k);
                    self.with1(a, |s, ra| {
                        s.push(Op::Shift { d, a: ra, left, sh });
                    });
                } else if a.can_assert() {
                    self.with1(a, |_, _| ());
                }
            }
        }
    }

    /// `u ^= a ^ b` (`u` holds 0, so it becomes `a ^ b`, 0 exactly when
    /// `a == b`).
    fn xor_diff(&mut self, u: V, a: &Expr, b: &Expr) {
        self.xor_into(u, a);
        self.xor_into(u, b)
    }

    /// Populate fresh zero temp `u` with a value that is 0 iff `a == b`.
    /// When one side is a non-zero high-half literal `k` and the other is
    /// non-literal, computes `ROTL(other ^ lo, 16) ^ hi`, saving `ROTR u, 16`
    /// and its inverse since rotation preserves zero.
    fn zero_diff(&mut self, u: V, a: &Expr, b: &Expr) {
        match (strip_xor_zero(a), strip_xor_zero(b)) {
            (Expr::Lit(k1), Expr::Lit(k2)) => self.xor_lit(u, k1 ^ k2),
            (Expr::Lit(k), other) | (other, Expr::Lit(k)) if *k >> 16 != 0 => {
                let (hi, lo) = ((*k >> 16) as u16, *k as u16);
                self.xor_into(u, other);
                if lo != 0 {
                    self.push(Op::Xori(u, lo));
                }
                self.push(Op::Rot {
                    d: u,
                    left: true,
                    sh: 16,
                });
                self.push(Op::Xori(u, hi));
            }
            _ => self.xor_diff(u, a, b),
        }
    }

    /// `d ^= !a`.
    fn xor_not(&mut self, d: V, a: &Expr) {
        let nonzero = |s: &mut Self, u: V| {
            s.push(Op::Sltux(d, V::Zero, u));
        };
        match a {
            Expr::Not(z) => match unwrap_bool_cond(z) {
                u if is_bool(u) => self.xor_into(d, u),
                u => self.with1(u, nonzero),
            },
            Expr::Bin(BinOp::Eq, x, y) if is_bool(x) && is_bool(y) => self.xor_diff(d, x, y),
            Expr::Bin(BinOp::Eq, x, y) => match match_eq_zero(x, y) {
                Some(other) => self.with1(other, nonzero),
                None => self.with_temp(|s, u| s.zero_diff(u, x, y), nonzero),
            },
            _ => self.with1(a, |s, u| s.not_into(d, u)),
        }
    }

    /// `d += e` (`neg` false) or `d -= e` (`neg` true).
    pub fn add_into(&mut self, d: V, e: &Expr, neg: bool) {
        let add = move |s: &mut Self, t: V| {
            s.push(match neg {
                true => Op::Sub(d, t),
                false => Op::Add(d, t),
            });
        };
        match e {
            Expr::Lit(k) => {
                let v = if neg { k.wrapping_neg() } else { *k };
                match imm(v) {
                    Some(0) => {}
                    Some(i) => self.push(Op::Addi(d, i)),
                    None => {
                        let k = *k;
                        self.with_temp(
                            |s, t| {
                                s.xor_lit(t, k);
                            },
                            add,
                        )
                    }
                }
            }
            Expr::Val(v) => add(self, (self.reg)(*v)),
            Expr::Bin(BinOp::Add, a, b) => {
                self.add_into(d, a, neg);
                self.add_into(d, b, neg);
            }
            Expr::Bin(BinOp::Sub, a, b) => {
                self.add_into(d, a, neg);
                self.add_into(d, b, !neg);
            }
            Expr::Bin(BinOp::Mul, a, b) => self.with2(a, b, |s, ra, rb| {
                if neg {
                    s.push(Op::Neg(d));
                }
                s.push(Op::Mac(d, ra, rb));
                if neg {
                    s.push(Op::Neg(d));
                }
            }),
            _ => self.with_temp(|s, t| s.xor_into(t, e), add),
        }
    }

    /// `d <=> m[e]` or `d ^= m[e]` (`op`), behind the bounds guard against
    /// `msize` unless `guard` is `None` (the address is proven below it).
    pub fn mem(&mut self, op: MemOp, d: V, e: &Expr, guard: Option<u16>) {
        self.with1(e, |s, a| match guard {
            Some(k) => {
                let t = s.alloc();
                let m = s.alloc();
                s.push(Op::Guarded { op, d, a, t, m, k });
                s.free();
                s.free();
            }
            None => s.push(match op {
                MemOp::Exch => Op::Exch(d, a),
                MemOp::Xor => Op::Mxor(d, a),
            }),
        })
    }

    /// The `Flag` instruction `op` on `d` (a burn's second `BURN` on a
    /// zero temporary).
    pub fn flag(&mut self, op: FlagOp, d: V) {
        let w = match op {
            FlagOp::Burn => self.alloc(),
            _ => V::Zero,
        };
        self.push(Op::Flag(op, d, w));
        if op == FlagOp::Burn {
            self.free();
        }
    }
}
