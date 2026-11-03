//! Register assignment for straight-line code, with reversible spilling.
//!
//! Selection ([`crate::select`]) names registers with [`V`]: r0, a store
//! variable by its position, the condition register, or the temporary at a
//! depth of its stack. [`assign`] gives each a PISA-T register for one
//! piece of straight-line code (a statement, or the code of a condition),
//! from the [`Layout`]:
//!
//! - **Direct.** When every variable the code names lives in a register
//!   and temporary j fits in r(first + j) ([`Layout::temp_regs`]: up to
//!   r29, or r28 in a spilled layout), each name maps to its register. In a registers-only layout this is the only way; code that
//!   does not fit is [`Error::TooManyTemporaries`].
//! - **Spilled.** Otherwise (a spilled layout only), the temporaries and
//!   the variables that live in the frame share the pool. A name gets a
//!   pool register when an operation needs it. When the pool is full, the
//!   name whose next use is furthest is moved out first (deterministic:
//!   the lowest register on a tie): a variable to its frame word, a
//!   temporary to the lowest free temporary slot. A variable goes back to
//!   its word after its last use; a temporary is 0 after its last use, so
//!   its register is simply free again.
//!
//! Every move is one `EXCH r, [r29]` between a register and a data word,
//! one of which is 0: nothing is copied, nothing is lost. r29 holds the
//! address; an `XORI r29, a ^ b` moves it from address a to b, and the code
//! ends with r29 at 0 again. So a piece of code starts and ends with every
//! pool register, r29 and every temporary slot 0, and every variable in its
//! home; run backward, its inverse does the same.

use crate::Error;
use crate::op::Op;
use crate::regs::{Home, Layout};
use recant_emu::isa::Reg;
use std::collections::BTreeMap;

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
    /// its first use and after its last).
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

/// The register `v` has in every piece of code, if it has a fixed one.
fn fixed(l: Layout, v: V) -> Option<Reg> {
    match v {
        V::Zero => Some(Reg::ZERO),
        V::Cond => Some(l.cond()),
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
        .all(|o| o.regs().iter().all(|v| direct(l, *v).is_some()));
    if fits {
        let ops = code
            .iter()
            .map(|o| o.map(|v| direct(l, v).unwrap_or(Reg::ZERO)))
            .collect();
        return Ok(Assigned { ops, slots: 0 });
    }
    if !l.is_spilled() {
        let need = code
            .iter()
            .flat_map(|o| o.regs())
            .filter_map(|v| match v {
                V::Temp(j) => Some(j + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        return Err(Error::TooManyTemporaries {
            vars: l.vars(),
            need,
        });
    }
    Ok(Spiller::new(code, l).run())
}

/// The state of a spilled assignment.
struct Spiller<'a> {
    code: &'a [Op<V>],
    l: Layout,
    /// The operations that name each pool name, in order.
    uses: BTreeMap<V, Vec<usize>>,
    /// What each pool register holds.
    held: Vec<(Reg, Option<V>)>,
    /// The slot of each temporary moved out.
    parked: BTreeMap<V, u32>,
    /// Which temporary slots hold a value.
    full: Vec<bool>,
    /// The address in r29.
    at: u32,
    out: Vec<Op>,
}

impl<'a> Spiller<'a> {
    fn new(code: &'a [Op<V>], l: Layout) -> Spiller<'a> {
        let mut uses: BTreeMap<V, Vec<usize>> = BTreeMap::new();
        for (k, o) in code.iter().enumerate() {
            for v in o.regs() {
                if fixed(l, v).is_none() {
                    let at = uses.entry(v).or_default();
                    if at.last() != Some(&k) {
                        at.push(k);
                    }
                }
            }
        }
        Spiller {
            code,
            l,
            uses,
            held: l.pool().into_iter().map(|r| (r, None)).collect(),
            parked: BTreeMap::new(),
            full: Vec::new(),
            at: 0,
            out: Vec::new(),
        }
    }

    /// The first use of `v` after operation `k`.
    fn next_use(&self, v: V, k: usize) -> Option<usize> {
        self.uses[&v].iter().copied().find(|u| *u > k)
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

    /// Move `v` out of pool register `p` (index into `held`).
    fn move_out(&mut self, p: usize, v: V) {
        let r = self.held[p].0;
        let a = match self.word(v) {
            Some(a) => a,
            None => {
                let s = self.full.iter().position(|f| !f).unwrap_or(self.full.len());
                if s == self.full.len() {
                    self.full.push(false);
                }
                self.full[s] = true;
                self.parked.insert(v, s as u32);
                self.l.slot(s as u32)
            }
        };
        self.exch(r, a);
        self.held[p].1 = None;
    }

    /// A pool register for `v` at operation `k`, moving out the held name
    /// used furthest ahead when none is free (never one of `keep`).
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
                    .max_by_key(|(p, h)| (far(*h), std::cmp::Reverse(*p)))
                    .expect("the pool holds more registers than an operation names");
                self.move_out(p, h);
                p
            }
        };
        let r = self.held[p].0;
        if let Some(a) = self.word(v) {
            self.exch(r, a);
        } else if let Some(s) = self.parked.remove(&v) {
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

    fn run(mut self) -> Assigned {
        for (k, o) in self.code.iter().enumerate() {
            let mut need: Vec<V> = o.regs();
            need.retain(|v| fixed(self.l, *v).is_none());
            need.dedup();
            for v in &need {
                if !self.held.iter().any(|(_, h)| *h == Some(*v)) {
                    self.take(*v, k, &need);
                }
            }
            let op = o.map(|v| self.reg(v));
            self.out.push(op);
            for v in need {
                if self.next_use(v, k).is_some() {
                    continue;
                }
                let p = self.held.iter().position(|(_, h)| *h == Some(v));
                match (p, self.word(v)) {
                    (Some(p), Some(_)) => self.move_out(p, v),
                    (Some(p), None) => self.held[p].1 = None,
                    (None, _) => {}
                }
            }
        }
        if self.at != 0 {
            self.out.push(Op::Xori(self.l.addr(), self.at as u16));
        }
        Assigned {
            ops: self.out,
            slots: self.full.len() as u32,
        }
    }
}
