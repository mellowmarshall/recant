use super::{LawId, MAX_CAPACITY, Op, Op::*, OptLawError::*, Program, Result, schedule};

#[doc = "A rewrite site in a finite program. Every queue must start empty."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rewrite {
    #[doc = "Fuse successive pairs of sends and receives. An odd final lane stays scalar."]
    Coalesce(usize),
    #[doc = "Remove this clean forwarding island."]
    ContractRelay(usize),
    #[doc = "Swap the instructions at (region, index) and its successor."]
    RetimeSwap(usize, usize),
}

#[doc = "An original and its candidate with the exact boundary projection."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comparison {
    pub(super) original: Program,
    pub(super) rewritten: Program,
    pub(super) relay: Option<Relay>,
}

impl Comparison {
    #[doc = "The validated source program."]
    pub fn original(&self) -> &Program {
        &self.original
    }

    #[doc = "The candidate program on its own topology."]
    pub fn rewritten(&self) -> &Program {
        &self.rewritten
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Relay {
    pub region: usize,
    pub input: usize,
    pub output: usize,
}

fn fuse(ops: &mut Vec<Op>, channel: usize, sending: bool) -> Result<()> {
    let sites: Vec<_> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| op.channel() == Some(channel))
        .map(|(i, _)| i)
        .collect();
    if sites.len() < 2
        || sites
            .iter()
            .any(|&i| !matches!(ops[i], Send(..) | Recv(..)))
    {
        return Err(Refused("two-lane stream required"));
    }
    let (frames, _) = sites.as_chunks::<2>();
    for &[i, j] in frames.iter().rev() {
        if j != i + 1 {
            return Err(Refused("nonconsecutive lanes"));
        }
        ops[i] = match (ops[i], ops[j]) {
            (Send(_, a), Send(_, b)) if sending && a != b => SendPair(channel, [a, b]),
            (Recv(_, a), Recv(_, b)) if !sending && a != b => RecvPair(channel, [a, b]),
            _ => return Err(Refused("lane direction or register hazard")),
        };
        ops.remove(j);
    }
    Ok(())
}

fn contract(p: &mut Program, r: usize) -> Result<Relay> {
    let ops = p.regions.get(&r).ok_or(Refused("unknown relay"))?;
    let [Recv(input, _), Send(output, _), ..] = ops[..] else {
        return Err(Refused("relay endpoints"));
    };
    if !ops.chunks(2).all(|pair| {
        matches!(pair, [Recv(i, a), Send(o, b)]
        if *i == input && *o == output && a == b)
    }) {
        return Err(Refused("stateful relay"));
    }
    let upstream = p.channels[&input];
    let downstream = p.channels[&output];
    if upstream.src == downstream.dst
        || p.channels
            .values()
            .filter(|c| c.src == r || c.dst == r)
            .count()
            != 2
    {
        return Err(Refused("relay topology"));
    }
    let depth = upstream.capacity + downstream.capacity;
    if depth > MAX_CAPACITY {
        return Err(Bound("contracted depth"));
    }
    p.regions.remove(&r);
    p.channels.remove(&input);
    let direct = p.channels.get_mut(&output).unwrap();
    direct.src = upstream.src;
    direct.capacity = depth;
    for op in p.regions.get_mut(&upstream.src).unwrap() {
        match op {
            Send(c, _) | SendPair(c, _) if *c == input => *c = output,
            _ => {}
        }
    }
    Ok(Relay {
        region: r,
        input,
        output,
    })
}

fn commute(p: &mut Program, r: usize, i: usize) -> Result<()> {
    let ops = p.regions.get_mut(&r).ok_or(Refused("unknown island"))?;
    let Some(&[a, b, ..]) = ops.get(i..) else {
        return Err(Refused("missing adjacent pair"));
    };
    if matches!(a, Commit(_)) || matches!(b, Commit(_)) {
        return Err(Refused("commit fence"));
    }
    if a.channel().is_some() && a.channel() == b.channel() {
        return Err(Refused("shared channel"));
    }
    if a.registers().iter().any(|reg| b.registers().contains(reg)) {
        return Err(Refused("shared register"));
    }
    ops.swap(i, i + 1);
    Ok(())
}

impl Rewrite {
    #[doc = "Validate structural guards and scheduling for both directions before accepting."]
    pub fn apply(self, p: &Program) -> Result<Comparison> {
        p.validate()?;
        let mut q = p.clone();
        let mut relay = None;
        let retime = matches!(self, Self::RetimeSwap(..));
        if !retime && p.commits() {
            return Err(Refused("cross-horizon stream"));
        }
        match self {
            Self::Coalesce(c) => {
                let ch = p.channels.get(&c).ok_or(Refused("unknown stream"))?;
                if ch.capacity < 2 {
                    return Err(Refused("frame capacity"));
                }
                fuse(q.regions.get_mut(&ch.src).unwrap(), c, true)?;
                fuse(q.regions.get_mut(&ch.dst).unwrap(), c, false)?;
            }
            Self::ContractRelay(r) => relay = Some(contract(&mut q, r)?),
            Self::RetimeSwap(r, i) => commute(&mut q, r, i)?,
        }
        q.validate()?;
        schedule::check_orders(p, &q, retime)?;
        if !p.commits() {
            schedule::check_orders(&p.inverse()?, &q.inverse()?, retime)?;
        }
        Ok(Comparison {
            original: p.clone(),
            rewritten: q,
            relay,
        })
    }
}

#[doc = "Deliberately invalid transformations used as negative controls."]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum BrokenRewrite {
    #[doc = "Move a read ahead of a write."]
    Raw,
    #[doc = "Move a write ahead of a read."]
    War,
    #[doc = "Reverse two writes to a common destination."]
    Waw,
    #[doc = "Exchange sends on the same edge."]
    SameChannel,
    #[doc = "Exchange a receipt and a receive."]
    CommitFence,
    #[doc = "Discard arithmetic on the relayed word."]
    StatefulRelay,
    #[doc = "Remove a credit needed to break a wait cycle."]
    Undersize,
}

impl BrokenRewrite {
    #[doc = "Complete catalog of faults."]
    pub const ALL: [Self; 7] = [
        Self::Raw,
        Self::War,
        Self::Waw,
        Self::SameChannel,
        Self::CommitFence,
        Self::StatefulRelay,
        Self::Undersize,
    ];

    #[doc = "Build the faulty program without relaxing any sound rewrite predicate."]
    pub fn comparison(self) -> Result<Comparison> {
        let original = super::catalog::negative(self);
        original.validate()?;
        let mut rewritten = original.clone();
        let mut relay = None;
        match self {
            Self::StatefulRelay => {
                rewritten.regions.get_mut(&1).unwrap().remove(1);
                relay = Some(contract(&mut rewritten, 1)?);
            }
            Self::Undersize => rewritten.channels.get_mut(&0).unwrap().capacity = 1,
            _ => {
                let r = usize::from(self == Self::CommitFence);
                rewritten.regions.get_mut(&r).unwrap().swap(0, 1);
            }
        }
        rewritten.validate()?;
        Ok(Comparison {
            original,
            rewritten,
            relay,
        })
    }
}

impl LawId {
    #[doc = "Canonical input and guarded transform for this law."]
    pub fn comparison(self) -> Result<Comparison> {
        let (p, rule) = super::catalog::positive(self);
        rule.apply(&p)
    }
}
