use super::{
    Comparison, LawId, Op, Op::*, OptLawError::*, Policy, Program, REGISTERS, Result, State,
    schedule,
};
use std::collections::BTreeMap;

#[doc = "Concrete result. Transfer logs retain the pop order of each FIFO."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Execution {
    #[doc = "Physical state after execution."]
    pub state: State,
    #[doc = "All received, unsent and committed words."]
    pub transfers: BTreeMap<usize, Vec<u32>>,
    #[doc = "Actual issue order before any projection."]
    pub order: Vec<(usize, Op)>,
}

impl Execution {
    fn step(&mut self, p: &Program, r: usize, op: Op) -> Result<()> {
        let regs = self.state.registers.get_mut(&r).unwrap();
        match op {
            AddImm(a, k) => regs[a] = regs[a].wrapping_add(k),
            XorReg(a, b) => regs[a] ^= regs[b],
            SwapReg(a, b) => regs.swap(a, b),
            Send(c, a) | Unrecv(c, a) => {
                let q = self.state.queues.get_mut(&c).unwrap();
                if q.len() >= p.channels[&c].capacity {
                    return Err(Bound("FIFO overflow"));
                }
                let word = std::mem::take(&mut regs[a]);
                if matches!(op, Send(..)) {
                    q.push_back(word);
                } else {
                    q.push_front(word);
                }
            }
            Recv(c, _) | Unsend(c, _) | Commit(c) => {
                let q = self.state.queues.get_mut(&c).unwrap();
                let word = if matches!(op, Unsend(..)) {
                    q.pop_back()
                } else {
                    q.pop_front()
                }
                .ok_or(Invalid("FIFO underflow"))?;
                if let Recv(_, a) | Unsend(_, a) = op {
                    if regs[a] != 0 {
                        return Err(Dirty(r, a));
                    }
                    regs[a] = word;
                } else {
                    self.state.receipts.push((c, word));
                }
                self.transfers.entry(c).or_default().push(word);
            }
            _ => return Err(Invalid("unexpanded frame")),
        }
        Ok(())
    }
}

#[doc = "Run a finite program or its inverse. Failed guards leave the caller state intact."]
pub fn execute(p: &Program, input: &State, policy: Policy, backward: bool) -> Result<Execution> {
    p.validate()?;
    input.validate(p)?;
    let inverse;
    let p = if backward {
        inverse = p.inverse()?;
        &inverse
    } else {
        p
    };
    let sizes = input.queues.iter().map(|(&c, q)| (c, q.len())).collect();
    let order = schedule::plan(p, policy, sizes).complete()?;
    let mut run = Execution {
        state: input.clone(),
        transfers: BTreeMap::new(),
        order: Vec::new(),
    };
    for &(r, op) in &order {
        for lane in op.lanes() {
            run.step(p, r, lane)?;
        }
    }
    run.order = order;
    Ok(run)
}

impl Comparison {
    fn project(&self, mut state: State) -> Result<State> {
        if let Some(relay) = self.relay
            && (state.registers.remove(&relay.region) != Some([0; REGISTERS])
                || !state
                    .queues
                    .remove(&relay.input)
                    .is_some_and(|q| q.is_empty()))
        {
            return Err(Refused("live relay boundary"));
        }
        Ok(state)
    }

    fn input(&self, state: &State) -> Result<State> {
        state.validate(&self.original)?;
        if state.queues.values().any(|q| !q.is_empty()) {
            return Err(Refused("resident tokens"));
        }
        self.project(state.clone())
    }

    fn same(&self, a: &Execution, b: &Execution) -> Result<()> {
        let mut logs = a.transfers.clone();
        if let Some(relay) = self.relay
            && logs.remove(&relay.input).as_ref() != logs.get(&relay.output)
        {
            return Err(Mismatch("relay changed transfer order or data"));
        }
        if self.project(a.state.clone())? != b.state || logs != b.transfers {
            return Err(Mismatch("observable trace"));
        }
        Ok(())
    }

    #[doc = "Compare state, transfers and receipts, then require exact recovery or joint horizon refusal."]
    pub fn check(&self, state: &State, forward: Policy, backward: Policy) -> Result<()> {
        let projected = self.input(state)?;
        let a = execute(&self.original, state, forward, false)?;
        let b = execute(&self.rewritten, &projected, forward, false)?;
        self.same(&a, &b)?;
        self.undo(state, &projected, &a, &b, backward)
    }

    fn undo(
        &self,
        state: &State,
        projected: &State,
        a: &Execution,
        b: &Execution,
        backward: Policy,
    ) -> Result<()> {
        let undo_a = execute(&self.original, &a.state, backward, true);
        let undo_b = execute(&self.rewritten, &b.state, backward, true);
        if self.original.commits() && matches!((&undo_a, &undo_b), (Err(Horizon), Err(Horizon))) {
            return Ok(());
        }
        let (a, b) = (undo_a?, undo_b?);
        if a.state != *state || b.state != *projected {
            return Err(Mismatch("uncomputation"));
        }
        self.same(&a, &b)
    }

    #[doc = "Require an enabled source and an actual state difference or candidate execution failure."]
    pub fn distinguishes(&self, state: &State, policy: Policy) -> Result<bool> {
        let projected = self.input(state)?;
        let a = execute(&self.original, state, policy, false)?;
        match execute(&self.rewritten, &projected, policy, false) {
            Ok(b) => Ok(self.project(a.state)? != b.state),
            Err(Deadlock | Dirty(..)) => Ok(true),
            Err(e) => Err(e),
        }
    }
}

fn samples() -> impl Iterator<Item = (u32, u32)> {
    let grid = (0..8).flat_map(|x| (0..8).map(move |y| (x, y)));
    let edges = [
        (u32::MAX, 0),
        (0, u32::MAX),
        (u32::MAX, u32::MAX),
        (1 << 31, 1),
    ];
    let mut seed = 0x13_2028_u32;
    let mut word = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    grid.chain(edges)
        .chain((0..32).map(move |_| (word(), word())))
}

#[doc = "Run an exhaustive three-bit input grid, u32 boundaries and seeded words under all policy pairs."]
pub fn run_oracle() -> Result<BTreeMap<LawId, usize>> {
    let mut counts = BTreeMap::new();
    for law in LawId::ALL {
        let pair = law.comparison()?;
        let mut input = State::zeroed(&pair.original)?;
        for (x, y) in samples() {
            input.registers.insert(0, [x, y, x.rotate_left(11), !y]);
            let projected = pair.input(&input)?;
            let mut reference = None;
            for forward in Policy::ALL {
                let a = execute(&pair.original, &input, forward, false)?;
                let b = execute(&pair.rewritten, &projected, forward, false)?;
                pair.same(&a, &b)?;
                if let Some(first) = &reference {
                    pair.same(first, &b)?;
                }
                for backward in Policy::ALL {
                    pair.undo(&input, &projected, &a, &b, backward)?;
                    *counts.entry(law).or_default() += 1;
                }
                reference.get_or_insert(a);
            }
        }
    }
    Ok(counts)
}
