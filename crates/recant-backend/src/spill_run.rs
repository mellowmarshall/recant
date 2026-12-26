use crate::op::{Op, SmallRegs};
use crate::regs::{Home, Layout, MAX_POOL};
use crate::spill::{Assigned, V, fixed};
use recant_emu::isa::Reg;
use recant_mir::ids::IdMap;
use std::rc::Rc;

pub(crate) enum StretchOps {
    Shared(Rc<Vec<Op<V>>>),
    Owned(Vec<Op<V>>),
}

impl AsRef<[Op<V>]> for StretchOps {
    #[inline]
    fn as_ref(&self) -> &[Op<V>] {
        match self {
            StretchOps::Shared(rc) => rc.as_slice(),
            StretchOps::Owned(v) => v.as_slice(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SmallWrites {
    vars: [usize; 2],
    len: u8,
}

impl SmallWrites {
    #[inline]
    pub(crate) const fn empty() -> Self {
        Self {
            vars: [0; 2],
            len: 0,
        }
    }

    #[inline]
    pub(crate) const fn one(a: usize) -> Self {
        Self {
            vars: [a, 0],
            len: 1,
        }
    }

    #[inline]
    pub(crate) const fn two(a: usize, b: usize) -> Self {
        Self {
            vars: [a, b],
            len: 2,
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[usize] {
        &self.vars[..usize::from(self.len)]
    }

    #[inline]
    pub(crate) fn contains(&self, x: usize) -> bool {
        self.as_slice().contains(&x)
    }
}

pub(crate) struct StretchStmt {
    pub(crate) index: usize,
    pub(crate) ops: StretchOps,
    pub(crate) writes: SmallWrites,
    pub(crate) rezero: Option<usize>,
}

pub(crate) struct AssignedStretch {
    pub(crate) ops: Vec<Op>,
    pub(crate) ends: Vec<usize>,
    pub(crate) slots: u32,
}

struct VarSlot {
    word: u32,
    uses: Vec<usize>,
    cursor: usize,
}

struct Spiller {
    l: Layout,
    var_map: IdMap<usize, usize>,
    var_slots: Vec<VarSlot>,
    cur_temp_uses: Vec<(Vec<usize>, usize)>,
    last_spilled_stmt: Option<usize>,
    held: [(Reg, Option<V>); MAX_POOL as usize],
    held_len: usize,
    parked: Vec<Option<u32>>,
    full: Vec<bool>,
    at: u32,
    out: Vec<Op>,
    live_zero: Vec<usize>,
    cur_rezero: Option<usize>,
}

impl Spiller {
    fn new_from_slices<S: AsRef<[Op<V>]>>(stmts: &[S], l: Layout, zero: &[usize]) -> Spiller {
        let mut var_map: IdMap<usize, usize> = IdMap::default();
        let mut var_slots: Vec<VarSlot> = Vec::new();
        let mut last_spilled_stmt: Option<usize> = None;
        let mut total_ops = 0usize;
        let mut k = 0usize;
        for (s, ops) in stmts.iter().enumerate() {
            let slice = ops.as_ref();
            total_ops += slice.len();
            for o in slice {
                for &v in o.regs_small().iter() {
                    match v {
                        V::Var(i) => {
                            if let Home::Word(word) = l.home(i) {
                                last_spilled_stmt = Some(s);
                                let idx = *var_map.entry(i).or_insert_with(|| {
                                    let id = var_slots.len();
                                    var_slots.push(VarSlot {
                                        word,
                                        uses: Vec::new(),
                                        cursor: 0,
                                    });
                                    id
                                });
                                let uses = &mut var_slots[idx].uses;
                                if uses.last() != Some(&k) {
                                    uses.push(k);
                                }
                            }
                        }
                        V::Temp(_) => {
                            last_spilled_stmt = Some(s);
                        }
                        V::Zero | V::Cond => {}
                    }
                }
                k += 1;
            }
        }
        let mut held = [(Reg::ZERO, None); MAX_POOL as usize];
        let first = l.first_temp();
        let mut held_len = 0usize;
        for r in first..crate::regs::LAST_FREE {
            held[held_len] = (Reg::from_bits(r), None);
            held_len += 1;
        }
        let mut live_zero = zero.to_vec();
        live_zero.sort_unstable();
        live_zero.dedup();
        Spiller {
            l,
            var_map,
            var_slots,
            cur_temp_uses: Vec::new(),
            last_spilled_stmt,
            held,
            held_len,
            parked: Vec::new(),
            full: Vec::new(),
            at: 0,
            out: Vec::with_capacity(total_ops.saturating_mul(2)),
            live_zero,
            cur_rezero: None,
        }
    }

    fn build_stmt_temps(&mut self, ops: &[Op<V>], base_k: usize) {
        for (uses, cur) in &mut self.cur_temp_uses {
            uses.clear();
            *cur = 0;
        }
        for (off, o) in ops.iter().enumerate() {
            let k = base_k + off;
            for &v in o.regs_small().iter() {
                if let V::Temp(t) = v {
                    let idx = t as usize;
                    if self.cur_temp_uses.len() <= idx {
                        self.cur_temp_uses
                            .resize_with(idx + 1, || (Vec::new(), 0usize));
                    }
                    let uses = &mut self.cur_temp_uses[idx].0;
                    if uses.last() != Some(&k) {
                        uses.push(k);
                    }
                }
            }
        }
    }

    #[inline]
    fn next_use(&mut self, v: V, k: usize) -> Option<usize> {
        match v {
            V::Temp(t) => {
                let (uses, cur) = self.cur_temp_uses.get_mut(t as usize)?;
                while *cur < uses.len() && uses[*cur] <= k {
                    *cur += 1;
                }
                uses.get(*cur).copied()
            }
            V::Var(i) => {
                let &id = self.var_map.get(&i)?;
                let slot = &mut self.var_slots[id];
                while slot.cursor < slot.uses.len() && slot.uses[slot.cursor] <= k {
                    slot.cursor += 1;
                }
                slot.uses.get(slot.cursor).copied()
            }
            V::Zero | V::Cond => None,
        }
    }

    #[inline]
    fn exch(&mut self, r: Reg, a: u32) {
        if self.at != a {
            self.out.push(Op::Xori(self.l.addr(), (self.at ^ a) as u16));
            self.at = a;
        }
        self.out.push(Op::Exch(r, self.l.addr()));
    }

    #[inline]
    fn word(&self, v: V) -> Option<u32> {
        match v {
            V::Var(i) => self.var_map.get(&i).map(|&id| self.var_slots[id].word),
            _ => None,
        }
    }

    #[inline]
    fn is_zero(&self, v: V) -> bool {
        !self.live_zero.is_empty()
            && matches!(v, V::Var(i) if self.live_zero.binary_search(&i).is_ok())
    }

    #[inline]
    fn is_reserved(&self, v: V) -> bool {
        matches!((v, self.cur_rezero), (V::Var(i), Some(r)) if i == r)
    }

    fn move_out(&mut self, p: usize, v: V) {
        let r = self.held[p].0;
        if self.is_zero(v) {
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

    fn take(&mut self, v: V, k: usize, keep: &[V]) -> usize {
        let held_len = self.held_len;
        let p = match self.held[..held_len].iter().position(|(_, h)| h.is_none()) {
            Some(p) => p,
            None => {
                type EvictKey = (bool, bool, usize, bool, std::cmp::Reverse<usize>);
                let mut best: Option<(usize, V, EvictKey)> = None;
                for p in 0..held_len {
                    let Some(h) = self.held[p].1 else {
                        continue;
                    };
                    if keep.contains(&h) {
                        continue;
                    }
                    let far = self.next_use(h, k).unwrap_or(usize::MAX);
                    let key = (
                        self.is_zero(h),
                        !self.is_reserved(h),
                        far,
                        self.word(h) == Some(self.at),
                        std::cmp::Reverse(p),
                    );
                    if best.as_ref().is_none_or(|b| key >= b.2) {
                        best = Some((p, h, key));
                    }
                }
                let (p, h, _) =
                    best.expect("the pool holds more registers than an operation names");
                self.move_out(p, h);
                p
            }
        };
        let r = self.held[p].0;
        if self.is_zero(v) {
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

    #[inline]
    fn reg(&self, v: V) -> Reg {
        match fixed(self.l, v) {
            Some(r) => r,
            None => self.held[..self.held_len]
                .iter()
                .find(|(_, h)| *h == Some(v))
                .map_or(Reg::ZERO, |(r, _)| *r),
        }
    }

    fn restore_store_homes(&mut self) {
        for p in 0..self.held_len {
            if let Some(v @ V::Var(_)) = self.held[p].1 {
                self.move_out(p, v);
            }
        }
    }

    fn run_stmt(
        &mut self,
        s: usize,
        ops: &[Op<V>],
        writes: SmallWrites,
        rezero: Option<usize>,
        k: &mut usize,
    ) {
        self.cur_rezero = rezero;
        self.build_stmt_temps(ops, *k);
        for o in ops {
            if matches!(o, Op::AssertZero(_)) {
                self.restore_store_homes();
            }
            let mut need = SmallRegs::empty(V::Zero);
            for &v in o.regs_small().iter() {
                if fixed(self.l, v).is_none() && !need.contains(&v) {
                    need.push(v);
                }
            }
            let mut missing = SmallRegs::empty(V::Zero);
            for &v in need.iter() {
                if !self.held[..self.held_len]
                    .iter()
                    .any(|(_, h)| *h == Some(v))
                {
                    missing.push(v);
                }
            }
            if let Some(pos) = missing.iter().position(|v| self.word(*v) == Some(self.at)) {
                let first = missing.remove(pos);
                self.take(first, *k, &need);
            }
            for &v in missing.iter() {
                self.take(v, *k, &need);
            }
            let op = o.map(|v| self.reg(v));
            self.out.push(op);
            if !self.live_zero.is_empty() {
                let op_writes = o.writes_small();
                for &v in o.regs_small().iter() {
                    if let V::Var(i) = v
                        && (writes.contains(i) || op_writes.contains(&v))
                        && let Ok(pos) = self.live_zero.binary_search(&i)
                    {
                        self.live_zero.remove(pos);
                    }
                }
            }
            let mut dead_vars = SmallRegs::empty(V::Zero);
            for &v in need.iter() {
                if self.next_use(v, *k).is_some() || self.is_reserved(v) {
                    continue;
                }
                if self.word(v).is_some() {
                    dead_vars.push(v);
                } else if let Some(p) = self.held[..self.held_len]
                    .iter()
                    .position(|(_, h)| *h == Some(v))
                {
                    self.held[p].1 = None;
                }
            }
            if let Some(pos) = dead_vars
                .iter()
                .position(|v| self.word(*v) == Some(self.at))
            {
                let first = dead_vars.remove(pos);
                if let Some(p) = self.held[..self.held_len]
                    .iter()
                    .position(|(_, h)| *h == Some(first))
                {
                    self.move_out(p, first);
                }
            }
            for &v in dead_vars.iter() {
                if let Some(p) = self.held[..self.held_len]
                    .iter()
                    .position(|(_, h)| *h == Some(v))
                {
                    self.move_out(p, v);
                }
            }
            *k += 1;
        }
        if !self.live_zero.is_empty() {
            for &i in writes.as_slice() {
                if let Ok(pos) = self.live_zero.binary_search(&i) {
                    self.live_zero.remove(pos);
                }
            }
        }
        if let Some(i) = rezero {
            if let Err(pos) = self.live_zero.binary_search(&i) {
                self.live_zero.insert(pos, i);
            }
            let later = self
                .var_map
                .get(&i)
                .is_some_and(|&id| self.var_slots[id].uses.last().is_some_and(|&u| u >= *k));
            if let Some(p) = self.held[..self.held_len]
                .iter()
                .position(|(_, h)| *h == Some(V::Var(i)))
                && !later
            {
                self.held[p].1 = None;
            }
        }
        debug_assert!(self.parked.iter().all(|s| s.is_none()));
        debug_assert!(
            self.held[..self.held_len]
                .iter()
                .all(|(_, h)| !matches!(h, Some(V::Temp(_))))
        );
        debug_assert!(self.full.iter().all(|f| !*f));
        if Some(s) == self.last_spilled_stmt {
            debug_assert!(self.held[..self.held_len].iter().all(|(_, h)| h.is_none()));
            if self.at != 0 {
                self.out.push(Op::Xori(self.l.addr(), self.at as u16));
                self.at = 0;
            }
        }
    }
}

pub(crate) fn run_single(code: &[Op<V>], l: Layout) -> Assigned {
    let stmt = [code];
    let mut sp = Spiller::new_from_slices(&stmt, l, &[]);
    let mut k = 0usize;
    sp.run_stmt(0, code, SmallWrites::empty(), None, &mut k);
    Assigned {
        ops: sp.out,
        slots: sp.full.len() as u32,
    }
}

pub(crate) fn run_stretch(stmts: &[StretchStmt], l: Layout, zero: &[usize]) -> AssignedStretch {
    debug_assert!(l.is_spilled());
    let mut var_refs: Vec<&[Op<V>]> = Vec::with_capacity(stmts.len());
    for st in stmts {
        var_refs.push(st.ops.as_ref());
    }
    let mut sp = Spiller::new_from_slices(&var_refs, l, zero);
    let mut ends = Vec::with_capacity(stmts.len());
    let mut k = 0usize;
    for (s, st) in stmts.iter().enumerate() {
        sp.run_stmt(s, st.ops.as_ref(), st.writes, st.rezero, &mut k);
        ends.push(sp.out.len());
    }
    AssignedStretch {
        ops: sp.out,
        ends,
        slots: sp.full.len() as u32,
    }
}
