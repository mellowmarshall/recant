//! Register assignment for straight-line code, with reversible spilling.
//!
//! Selection ([`crate::select`]) names registers with [`V`]: r0, a store
//! variable by its position, the condition register, or the temporary at a
//! depth of its stack. [`assign`] gives each a PISA-T register for one
//! piece of straight-line code (a standalone statement, or the code of a
//! condition), and [`assign_stretch`] runs the same Belady-OPT pool allocator
//! across a contiguous straight-line stretch of body statements in a spilled
//! layout (#632), keeping hot spilled variables in pool registers and `r29`
//! live across adjacent statements while flushing cleanly at stretch
//! boundaries (`t.body(k)`, `Call`, `Flag`, guarded `Mem`, and body end).
//!
//! - **Direct.** When every variable the code names lives in a register
//!   and temporary j fits in r(first + j) ([`Layout::temp_regs`]: up to
//!   r29, or r28 in a spilled layout), each name maps to its register. In a
//!   registers-only layout this is the only way; code that does not fit is
//!   [`Error::TooManyTemporaries`].
//! - **Spilled.** Otherwise (a spilled layout only), the temporaries and
//!   the variables that live in the frame share the pool. A name gets a
//!   pool register when an operation needs it. When the pool is full, the
//!   name whose next use is furthest is moved out first (deterministic:
//!   preferring a variable already at `r29`, then the lowest register on a
//!   tie): a variable to its frame word, a temporary to the lowest free
//!   temporary slot. A variable goes back to its word after its last use
//!   in the stretch; when multiple dead variables flush after an operation,
//!   the one matching `r29` flushes first to avoid a redundant `XORI r29`. A
//!   temporary is 0 after its last use within its statement, so its register
//!   is simply free again.
//!
//! **Entry zeros** (#782). A stretch may start with a set of variables
//! known to be 0 ([`crate::zeros`]). Such a variable's frame word is 0,
//! so while it stays 0 its load and its store skip the `EXCH`: its pool
//! register and its word are both 0 already. It is dropped from the set
//! right after the first operation of a statement that writes it names
//! it (it is in that operation's `keep`, so it cannot be evicted before),
//! and at the end of every statement that writes it. Evicting a held zero
//! variable costs nothing, so it is evicted first.
//!
//! **Exit zeros** (#786). A statement may be a cancel ([`crate::cancel`]):
//! its variable is 0 again at its end. The variable is not flushed when
//! it goes dead in that statement (other names are evicted first; when
//! none is left, it is moved out as usual). At the statement's end it is
//! 0 again: its register is freed with no `EXCH` when the stretch does
//! not use it again, else it stays held as a zero variable.
//!
//! Every move is one `EXCH r, [r29]` between a register and a data word,
//! one of which is 0: nothing is copied, nothing is lost. r29 holds the
//! address; an `XORI r29, a ^ b` moves it from address a to b, and the
//! stretch ends with r29 at 0 again. So each stretch starts and ends with
//! every pool register, r29 and every temporary slot 0, and every variable
//! in its home; run backward, its inverse does the same.

use crate::Error;
use crate::op::{Op, SmallRegs};
use crate::regs::{Home, Layout};
use recant_emu::isa::Reg;
use std::collections::{BTreeMap, BTreeSet};

/// A register as selection names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum V {
    /// r0, which reads 0.
    Zero,
    /// The home of store variable `i` (0-based).
    Var(usize),
    /// The condition register.
    Cond,
    /// The temporary at depth `j` of selection's stack (it holds 0 before
    /// its first use and after its last within its statement).
    Temp(u32),
}

/// Assigned code: the operations, and the temporary slots it uses.
#[derive(Debug)]
pub struct Assigned {
    /// The operations on PISA-T registers.
    pub ops: Vec<Op>,
    /// The temporary slots used (slots 0..`slots`).
    pub slots: u32,
}

/// The result of [`assign_stretch`].
pub(crate) struct AssignedStretch {
    /// The assigned PISA-T operations for each statement, in order.
    pub(crate) ops: Vec<Vec<Op>>,
    /// The temporary slots used across the stretch (slots 0..`slots`).
    pub(crate) slots: u32,
}

/// The register `v` has in every piece of code, if it has a fixed one.
fn fixed(l: Layout, v: V) -> Option<Reg> {
    match v {
        V::Zero => Some(Reg::ZERO),
        // a scratch layout has no condition register: code that names one
        // does not fit it (#1046)
        V::Cond => (!l.is_scratch()).then(|| l.cond()),
        V::Var(i) => match l.home(i) {
            Home::Reg(r) => Some(r),
            Home::Word(_) => None,
        },
        V::Temp(_) => None,
    }
}

/// The register `v` has in direct assignment, if it has one.
fn direct(l: Layout, v: V) -> Option<Reg> {
    match v {
        V::Temp(j) => (j < l.temp_regs()).then(|| Reg::from_bits(l.first_temp() + j)),
        _ => fixed(l, v),
    }
}

/// Give every register of `code` a PISA-T register (module doc).
pub fn assign(code: &[Op<V>], l: Layout) -> Result<Assigned, Error> {
    let fits = code
        .iter()
        .all(|o| o.regs_small().iter().all(|v| direct(l, *v).is_some()));
    if fits {
        let ops = code
            .iter()
            .map(|o| o.map(|v| direct(l, v).unwrap_or(Reg::ZERO)))
            .collect();
        return Ok(Assigned { ops, slots: 0 });
    }
    if !l.is_spilled() {
        let mut need = 0u32;
        for o in code {
            for &v in o.regs_small().iter() {
                if let V::Temp(j) = v {
                    need = need.max(j.saturating_add(1));
                }
            }
        }
        return Err(Error::TooManyTemporaries {
            vars: l.vars(),
            need,
        });
    }
    let compacted = compact_sparse_temps(code);
    let stmt = [compacted.as_deref().unwrap_or(code)];
    let mut sp = Spiller::new(&stmt, l);
    let empty: [Vec<usize>; 1] = [Vec::new()];
    sp.writes = &empty;
    sp.rezero = &empty;
    let mut a = sp.run();
    Ok(Assigned {
        ops: a.ops.pop().unwrap_or_default(),
        slots: a.slots,
    })
}

fn compact_sparse_temps(code: &[Op<V>]) -> Option<Vec<Op<V>>> {
    let limit = code.len().saturating_mul(4).min(u32::MAX as usize);
    let sparse = code.iter().any(|o| {
        o.regs_small()
            .iter()
            .any(|&v| matches!(v, V::Temp(t) if (t as usize) >= limit))
    });
    if !sparse {
        return None;
    }
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for o in code {
        for &v in o.regs_small().iter() {
            if let V::Temp(t) = v {
                let next = map.len() as u32;
                map.entry(t).or_insert(next);
            }
        }
    }
    Some(
        code.iter()
            .map(|o| {
                o.map(|v| match v {
                    V::Temp(t) => map.get(&t).copied().map_or(V::Zero, V::Temp),
                    other => other,
                })
            })
            .collect(),
    )
}

/// Assign PISA-T registers across a contiguous straight-line stretch of body
/// statements in a spilled layout (module doc): `zero` is the variables 0
/// at its start, `writes[s]` the variables statement `s` writes and
/// `rezero[s]` the variable it makes 0 again (a cancel), if any.
pub(crate) fn assign_stretch(
    stmts: &[Vec<Op<V>>],
    l: Layout,
    zero: &[usize],
    (writes, rezero): (&[Vec<usize>], &[Vec<usize>]),
) -> AssignedStretch {
    debug_assert!(l.is_spilled());
    debug_assert_eq!(stmts.len(), writes.len());
    debug_assert_eq!(stmts.len(), rezero.len());
    let mut sp = Spiller::new(stmts, l);
    sp.live_zero = zero.iter().copied().collect();
    sp.writes = writes;
    sp.rezero = rezero;
    sp.run()
}

/// The state of a spilled assignment across one or more statements.
struct Spiller<'a, S: AsRef<[Op<V>]>> {
    stmts: &'a [S],
    l: Layout,
    /// Global op indices for each spilled variable `V::Var(i)`.
    var_uses: BTreeMap<usize, Vec<usize>>,
    /// Per-statement global op indices for each temporary `V::Temp(t)`.
    temp_uses: Vec<Vec<Vec<usize>>>,
    /// Maps global op index `k` to its owning statement index `s`.
    stmt_of_op: Vec<usize>,
    /// Last statement index containing any non-fixed `V` (`None` if all direct).
    last_spilled_stmt: Option<usize>,
    /// What each pool register holds.
    held: Vec<(Reg, Option<V>)>,
    /// The slot of each temporary moved out (within the current statement).
    parked: Vec<Option<u32>>,
    /// Which temporary slots hold a value.
    full: Vec<bool>,
    /// The address in r29.
    at: u32,
    out: Vec<Op>,
    /// The variables still 0 (module doc, Entry zeros).
    live_zero: BTreeSet<usize>,
    /// The variables each statement writes.
    writes: &'a [Vec<usize>],
    /// The variable each statement makes 0 again (module doc, Exit zeros).
    rezero: &'a [Vec<usize>],
    /// The statement being assigned.
    cur: usize,
}

impl<'a, S: AsRef<[Op<V>]>> Spiller<'a, S> {
    fn new(stmts: &'a [S], l: Layout) -> Spiller<'a, S> {
        let mut var_uses: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut temp_uses: Vec<Vec<Vec<usize>>> = Vec::with_capacity(stmts.len());
        let total_ops: usize = stmts.iter().map(|ops| ops.as_ref().len()).sum();
        let mut stmt_of_op: Vec<usize> = Vec::with_capacity(total_ops);
        let mut last_spilled_stmt: Option<usize> = None;
        let mut k = 0usize;
        for (s, ops) in stmts.iter().enumerate() {
            let mut t_uses: Vec<Vec<usize>> = Vec::new();
            for o in ops.as_ref() {
                stmt_of_op.push(s);
                for &v in o.regs_small().iter() {
                    if fixed(l, v).is_none() {
                        last_spilled_stmt = Some(s);
                        match v {
                            V::Var(i) => {
                                let at = var_uses.entry(i).or_default();
                                if at.last() != Some(&k) {
                                    at.push(k);
                                }
                            }
                            V::Temp(t) => {
                                let idx = t as usize;
                                if t_uses.len() <= idx {
                                    t_uses.resize_with(idx + 1, Vec::new);
                                }
                                let at = &mut t_uses[idx];
                                if at.last() != Some(&k) {
                                    at.push(k);
                                }
                            }
                            V::Zero | V::Cond => {}
                        }
                    }
                }
                k += 1;
            }
            temp_uses.push(t_uses);
        }
        Spiller {
            stmts,
            l,
            var_uses,
            temp_uses,
            stmt_of_op,
            last_spilled_stmt,
            held: l.pool().into_iter().map(|r| (r, None)).collect(),
            parked: Vec::new(),
            full: Vec::new(),
            at: 0,
            out: Vec::new(),
            live_zero: BTreeSet::new(),
            writes: &[],
            rezero: &[],
            cur: 0,
        }
    }

    /// The first use of `v` after global operation `k` in this stretch.
    fn next_use(&self, v: V, k: usize) -> Option<usize> {
        match v {
            V::Temp(t) => {
                let s = self.stmt_of_op[k];
                let list = self.temp_uses[s].get(t as usize)?;
                let pos = list.partition_point(|&u| u <= k);
                list.get(pos).copied()
            }
            V::Var(i) => {
                let list = self.var_uses.get(&i)?;
                let pos = list.partition_point(|&u| u <= k);
                list.get(pos).copied()
            }
            V::Zero | V::Cond => None,
        }
    }

    /// `EXCH r, [a]`, with r29 moved to `a` first.
    fn exch(&mut self, r: Reg, a: u32) {
        if self.at != a {
            self.out.push(Op::Xori(self.l.addr(), (self.at ^ a) as u16));
            self.at = a;
        }
        self.out.push(Op::Exch(r, self.l.addr()));
    }

    /// The frame word of a variable in the frame.
    fn word(&self, v: V) -> Option<u32> {
        match v {
            V::Var(i) => match self.l.home(i) {
                Home::Word(a) => Some(a),
                Home::Reg(_) => None,
            },
            _ => None,
        }
    }

    /// Is `v` a variable still 0 (module doc, Entry zeros)?
    fn is_zero(&self, v: V) -> bool {
        matches!(v, V::Var(i) if self.live_zero.contains(&i))
    }

    /// Is `v` the variable the current statement makes 0 again (module
    /// doc, Exit zeros)?
    fn is_reserved(&self, v: V) -> bool {
        matches!(v, V::Var(i) if self.rezero.get(self.cur).is_some_and(|z| z.contains(&i)))
    }

    /// Move `v` out of pool register `p` (index into `held`).
    fn move_out(&mut self, p: usize, v: V) {
        let r = self.held[p].0;
        if self.is_zero(v) {
            // its register and its word are both 0 still
            self.held[p].1 = None;
            return;
        }
        let a = match self.word(v) {
            Some(a) => a,
            None => {
                let s = self.full.iter().position(|f| !f).unwrap_or(self.full.len());
                if s == self.full.len() {
                    self.full.push(false);
                }
                self.full[s] = true;
                if let V::Temp(t) = v {
                    let idx = t as usize;
                    if self.parked.len() <= idx {
                        self.parked.resize(idx + 1, None);
                    }
                    self.parked[idx] = Some(s as u32);
                }
                self.l.slot(s as u32)
            }
        };
        self.exch(r, a);
        self.held[p].1 = None;
    }

    /// A pool register for `v` at global operation `k`, moving out the held
    /// name used furthest ahead when none is free (never one of `keep`).
    fn take(&mut self, v: V, k: usize, keep: &[V]) -> usize {
        let p = match self.held.iter().position(|(_, h)| h.is_none()) {
            Some(p) => p,
            None => {
                let far = |h: V| self.next_use(h, k).unwrap_or(usize::MAX);
                let (p, h) = self
                    .held
                    .iter()
                    .enumerate()
                    .filter_map(|(p, (_, h))| h.filter(|h| !keep.contains(h)).map(|h| (p, h)))
                    .max_by_key(|(p, h)| {
                        (
                            self.is_zero(*h),
                            !self.is_reserved(*h),
                            far(*h),
                            self.word(*h) == Some(self.at),
                            std::cmp::Reverse(*p),
                        )
                    })
                    .expect("the pool holds more registers than an operation names");
                self.move_out(p, h);
                p
            }
        };
        let r = self.held[p].0;
        if self.is_zero(v) {
            // its register and its word are both 0 already
        } else if let Some(a) = self.word(v) {
            self.exch(r, a);
        } else if let V::Temp(t) = v
            && let Some(slot) = self.parked.get_mut(t as usize)
            && let Some(s) = slot.take()
        {
            self.exch(r, self.l.slot(s));
            self.full[s as usize] = false;
        }
        self.held[p].1 = Some(v);
        p
    }

    fn reg(&self, v: V) -> Reg {
        match fixed(self.l, v) {
            Some(r) => r,
            None => self
                .held
                .iter()
                .find(|(_, h)| *h == Some(v))
                .map_or(Reg::ZERO, |(r, _)| *r),
        }
    }

    fn restore_store_homes(&mut self) {
        for p in 0..self.held.len() {
            if let Some(v @ V::Var(_)) = self.held[p].1 {
                self.move_out(p, v);
            }
        }
    }

    fn run(mut self) -> AssignedStretch {
        let mut all_ops = Vec::with_capacity(self.stmts.len());
        let mut k = 0usize;
        for (s, ops) in self.stmts.iter().enumerate() {
            self.cur = s;
            for o in ops.as_ref() {
                if matches!(o, Op::AssertZero(_)) {
                    self.restore_store_homes();
                }
                let mut need = SmallRegs::empty(V::Zero);
                for &v in o.regs_small().iter() {
                    if fixed(self.l, v).is_none() && !need.contains(&v) {
                        need.push(v);
                    }
                }
                // Load unheld operands; if one is already at `self.at`, load it
                // first to avoid a redundant `XORI r29`.
                let mut missing = SmallRegs::empty(V::Zero);
                for &v in need.iter() {
                    if !self.held.iter().any(|(_, h)| *h == Some(v)) {
                        missing.push(v);
                    }
                }
                if let Some(pos) = missing.iter().position(|v| self.word(*v) == Some(self.at)) {
                    let first = missing.remove(pos);
                    self.take(first, k, &need);
                }
                for &v in missing.iter() {
                    self.take(v, k, &need);
                }
                let op = o.map(|v| self.reg(v));
                self.out.push(op);
                // a written variable is no longer 0 once an operation
                // names it (module doc, Entry zeros)
                if !self.live_zero.is_empty() {
                    let writes = o.writes_small();
                    for &v in o.regs_small().iter() {
                        if let V::Var(i) = v
                            && (self.writes[s].contains(&i) || writes.contains(&v))
                        {
                            self.live_zero.remove(&i);
                        }
                    }
                }
                // Flush dead operands: drop dead temporaries immediately, then
                // flush the dead spilled variable matching `self.at` first.
                let mut dead_vars = SmallRegs::empty(V::Zero);
                for &v in need.iter() {
                    if self.next_use(v, k).is_some() || self.is_reserved(v) {
                        continue;
                    }
                    if self.word(v).is_some() {
                        dead_vars.push(v);
                    } else if let Some(p) = self.held.iter().position(|(_, h)| *h == Some(v)) {
                        self.held[p].1 = None;
                    }
                }
                if let Some(pos) = dead_vars
                    .iter()
                    .position(|v| self.word(*v) == Some(self.at))
                {
                    let first = dead_vars.remove(pos);
                    if let Some(p) = self.held.iter().position(|(_, h)| *h == Some(first)) {
                        self.move_out(p, first);
                    }
                }
                for &v in dead_vars.iter() {
                    if let Some(p) = self.held.iter().position(|(_, h)| *h == Some(v)) {
                        self.move_out(p, v);
                    }
                }
                k += 1;
            }
            if !self.live_zero.is_empty() {
                for i in &self.writes[s] {
                    self.live_zero.remove(i);
                }
            }
            // a cancel's variable is 0 again (module doc, Exit zeros)
            for &i in &self.rezero[s] {
                self.live_zero.insert(i);
                let later = self
                    .var_uses
                    .get(&i)
                    .is_some_and(|u| u.iter().any(|&u| u >= k));
                if let Some(p) = self.held.iter().position(|(_, h)| *h == Some(V::Var(i)))
                    && !later
                {
                    self.held[p].1 = None;
                }
            }
            debug_assert!(self.parked.iter().all(|s| s.is_none()));
            debug_assert!(
                self.held
                    .iter()
                    .all(|(_, h)| !matches!(h, Some(V::Temp(_))))
            );
            debug_assert!(self.full.iter().all(|f| !*f));
            if Some(s) == self.last_spilled_stmt {
                debug_assert!(self.held.iter().all(|(_, h)| h.is_none()));
                if self.at != 0 {
                    self.out.push(Op::Xori(self.l.addr(), self.at as u16));
                    self.at = 0;
                }
            }
            all_ops.push(std::mem::take(&mut self.out));
        }
        AssignedStretch {
            ops: all_ops,
            slots: self.full.len() as u32,
        }
    }
}
