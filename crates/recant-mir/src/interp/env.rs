use super::{Act, Cell, Stop};
use crate::ids::IdMap;
use crate::ir::{Value, Values};

pub(super) enum Env {
    Dense {
        slots: Vec<Option<Cell>>,
        live: usize,
    },
    Sparse(IdMap<Value, Cell>),
}

impl Env {
    pub(super) fn new(cap: Option<usize>, hint: usize) -> Self {
        match cap {
            Some(n) => Self::Dense {
                slots: vec![None; n],
                live: 0,
            },
            None => Self::Sparse(IdMap::with_capacity_and_hasher(hint, Default::default())),
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Dense { live, .. } => *live == 0,
            Self::Sparse(m) => m.is_empty(),
        }
    }

    #[inline]
    pub(super) fn get(&self, v: Value) -> Option<Cell> {
        match self {
            Self::Dense { slots, .. } => slots.get(v.0 as usize).and_then(|c| *c),
            Self::Sparse(m) => m.get(&v).copied(),
        }
    }

    #[inline]
    pub(super) fn take(&mut self, v: Value) -> Result<Cell, Stop> {
        match self {
            Self::Dense { slots, live } => {
                let cell = slots
                    .get_mut(v.0 as usize)
                    .and_then(Option::take)
                    .ok_or(Stop::Check)?;
                *live -= 1;
                Ok(cell)
            }
            Self::Sparse(m) => m.remove(&v).ok_or(Stop::Check),
        }
    }

    #[inline]
    pub(super) fn put(&mut self, v: Value, w: Cell) -> Result<(), Stop> {
        match self {
            Self::Dense { slots, live } => {
                let idx = v.0 as usize;
                if idx >= slots.len() {
                    slots.resize(idx + 1, None);
                }
                if slots[idx].replace(w).is_some() {
                    return Err(Stop::Check);
                }
                *live += 1;
                Ok(())
            }
            Self::Sparse(m) => match m.insert(v, w) {
                None => Ok(()),
                Some(_) => Err(Stop::Check),
            },
        }
    }

    pub(super) fn for_each(&self, mut f: impl FnMut(Value, Cell)) {
        match self {
            Self::Dense { slots, .. } => {
                for (i, c) in slots.iter().enumerate() {
                    if let Some(c) = c {
                        f(Value(i as u32), *c);
                    }
                }
            }
            Self::Sparse(m) => {
                for (&v, &c) in m {
                    f(v, c);
                }
            }
        }
    }
}

impl<'c, 'm> Act<'c, 'm> {
    #[inline]
    pub(super) fn take(&mut self, v: Value) -> Result<Cell, Stop> {
        self.env.take(v)
    }

    #[inline]
    pub(super) fn put(&mut self, v: Value, w: Cell) -> Result<(), Stop> {
        self.env.put(v, w)
    }

    pub(super) fn for_each_live(&self, mut f: impl FnMut(Value, Cell)) {
        if let Some(pairs) = &self.info.block_touched[self.block] {
            let head = self.p.blocks[self.block].head.values();
            let mut pi = 0;
            for (st_idx, &cell) in self.scratch.iter().enumerate() {
                if pi < pairs.len() && pairs[pi].0 == st_idx {
                    pi += 1;
                    continue;
                }
                let link_slot = match &self.info.active_slots {
                    Some((slots, _)) => slots[st_idx],
                    None => st_idx,
                };
                f(head.at(link_slot), cell);
            }
        }
        self.env.for_each(f);
    }

    pub(super) fn take_link(&mut self, vs: &Values) -> Result<(), Stop> {
        if let Some(pairs) = &self.info.block_touched[self.block] {
            let expected = match &self.info.active_slots {
                Some((slots, is_active)) => {
                    if vs.len() != is_active.len() {
                        return Err(Stop::Check);
                    }
                    slots.len()
                }
                None => vs.len(),
            };
            if self.scratch.len() != expected {
                return Err(Stop::Check);
            }
            for (&(st_idx, _), v) in pairs.iter().zip(vs.pick(pairs.iter().map(|p| p.1))) {
                self.scratch[st_idx] = self.env.take(v)?;
            }
            return Ok(());
        }
        self.scratch.clear();
        match &self.info.active_slots {
            Some((slots, is_active)) => {
                if vs.len() != is_active.len() {
                    return Err(Stop::Check);
                }
                self.scratch.reserve(slots.len());
                for v in vs.pick(slots.iter().copied()) {
                    self.scratch.push(self.env.take(v)?);
                }
            }
            None => {
                self.scratch.reserve(vs.len());
                for v in vs {
                    self.scratch.push(self.env.take(v)?);
                }
            }
        }
        Ok(())
    }

    pub(super) fn put_link(&mut self, vs: &Values) -> Result<(), Stop> {
        if let Some(pairs) = &self.info.block_touched[self.block] {
            let expected = match &self.info.active_slots {
                Some((slots, is_active)) => {
                    if vs.len() != is_active.len() {
                        return Err(Stop::Check);
                    }
                    slots.len()
                }
                None => vs.len(),
            };
            if self.scratch.len() != expected {
                return Err(Stop::Check);
            }
            for (&(st_idx, _), v) in pairs.iter().zip(vs.pick(pairs.iter().map(|p| p.1))) {
                self.env.put(v, self.scratch[st_idx])?;
            }
            return Ok(());
        }
        match &self.info.active_slots {
            Some((slots, is_active)) => {
                if vs.len() != is_active.len() || slots.len() != self.scratch.len() {
                    return Err(Stop::Check);
                }
                for (v, w) in vs.pick(slots.iter().copied()).zip(self.scratch.drain(..)) {
                    self.env.put(v, w)?;
                }
            }
            None => self.put_from_scratch(vs)?,
        }
        Ok(())
    }

    pub(super) fn put_from_scratch(&mut self, vs: &Values) -> Result<(), Stop> {
        if vs.len() != self.scratch.len() {
            return Err(Stop::Check);
        }
        for (v, w) in vs.iter().zip(self.scratch.drain(..)) {
            self.env.put(v, w)?;
        }
        Ok(())
    }

    pub(super) fn put_selected(
        &mut self,
        results: &Values,
        slots: &[usize],
        ws: Vec<Cell>,
    ) -> Result<(), Stop> {
        if slots.len() != ws.len() {
            return Err(Stop::Check);
        }
        for (&s, w) in slots.iter().zip(ws) {
            let v = results.get(s).ok_or(Stop::Check)?;
            self.env.put(v, w)?;
        }
        Ok(())
    }

    pub(super) fn prepare_call(
        &mut self,
        callee_active: &'c Option<(Vec<usize>, Vec<bool>)>,
        args: &Values,
        results: &'m Values,
    ) -> Result<Vec<Cell>, Stop> {
        match callee_active {
            None => {
                self.scratch.clear();
                self.scratch.reserve(args.len());
                for v in args {
                    self.scratch.push(self.env.take(v)?);
                }
                self.waiting = results;
                self.waiting_slots = None;
                Ok(std::mem::take(&mut self.scratch))
            }
            Some((slots, is_active)) => {
                if args.len() != is_active.len() || results.len() != is_active.len() {
                    return Err(Stop::Check);
                }
                let mut active_ws = Vec::with_capacity(slots.len());
                self.scratch.clear();
                self.scratch.reserve(args.len() - slots.len());
                for (s, v) in args.iter().enumerate() {
                    let cell = self.env.take(v)?;
                    if is_active[s] {
                        active_ws.push(cell);
                    } else {
                        self.scratch.push(cell);
                    }
                }
                let mut pass = self.scratch.drain(..);
                for (s, r) in results.iter().enumerate() {
                    if !is_active[s]
                        && let Some(cell) = pass.next()
                    {
                        self.env.put(r, cell)?;
                    }
                }
                self.waiting = results;
                self.waiting_slots = Some(slots);
                Ok(active_ws)
            }
        }
    }
}
