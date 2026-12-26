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
mod ops;
mod patterns;
mod wide;

pub(crate) use patterns::{is_nonzero_eq, is_zero_eq, match_branch_ne};

use crate::op::{Op, extend_inverse};
use crate::regs::{Home, Layout};
use crate::spill::V;
use patterns::strip_xor_zero;
use recant_mir::ir::{Expr, Value};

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
    pub(crate) with_temp_calls: u32,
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
            with_temp_calls: 0,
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

    pub(crate) fn keep_peak_and_len(&self) -> (u32, usize) {
        let mut peak = 0u32;
        for o in &self.out {
            for &v in o.regs_small().iter() {
                if let V::Temp(j) = v {
                    peak = peak.max(j + 1);
                }
            }
        }
        let mut undo_len = 0usize;
        for o in &self.undo {
            undo_len += match o {
                Op::Addi(_, i16::MIN) => 2,
                Op::Mac(..) => 3,
                _ => 1,
            };
        }
        (peak, self.out.len() + undo_len)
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
        self.with_temp_calls = self.with_temp_calls.saturating_add(1);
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
}
