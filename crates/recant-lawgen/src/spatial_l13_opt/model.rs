use super::{OptLawError::*, Result};
use std::collections::{BTreeMap, VecDeque};

#[doc = "Global limit in scalar operations, including both lanes of each frame."]
pub const MAX_OPS: usize = 64;
#[doc = "Maximum number of independently scheduled islands."]
pub const MAX_REGIONS: usize = 8;
#[doc = "Maximum number of directed edges."]
pub const MAX_CHANNELS: usize = 8;
#[doc = "Maximum number of words per edge, including a contracted path."]
pub const MAX_CAPACITY: usize = 8;
#[doc = "Local u32 register count."]
pub const REGISTERS: usize = 4;

#[doc = "A directed single-producer, single-consumer FIFO."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    #[doc = "Producer region."]
    pub src: usize,
    #[doc = "Consumer region."]
    pub dst: usize,
    #[doc = "Link depth in words."]
    pub capacity: usize,
}

#[doc = "Transfer operands are (channel, register). A frame issues both lanes atomically."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    #[doc = "Move a register to the tail."]
    Send(usize, usize),
    #[doc = "Move the head to a clean register."]
    Recv(usize, usize),
    #[doc = "Move the tail to a clean register."]
    Unsend(usize, usize),
    #[doc = "Move a register to the head."]
    Unrecv(usize, usize),
    #[doc = "Add modulo 2^32."]
    AddImm(usize, u32),
    #[doc = "XOR the second register into the first."]
    XorReg(usize, usize),
    #[doc = "Exchange distinct registers."]
    SwapReg(usize, usize),
    #[doc = "Consume a head word and record an irreversible receipt."]
    Commit(usize),
    #[doc = "Append two words in lane order."]
    SendPair(usize, [usize; 2]),
    #[doc = "Consume two words in lane order."]
    RecvPair(usize, [usize; 2]),
    #[doc = "Undo a send frame, last lane first."]
    UnsendPair(usize, [usize; 2]),
    #[doc = "Undo a receive frame, last lane first."]
    UnrecvPair(usize, [usize; 2]),
}

use Op::*;

impl Op {
    #[doc = "The inverse has the same operands, except for modular negation."]
    pub fn inverse(self) -> Result<Self> {
        Ok(match self {
            Send(c, a) => Unsend(c, a),
            Recv(c, a) => Unrecv(c, a),
            Unsend(c, a) => Send(c, a),
            Unrecv(c, a) => Recv(c, a),
            SendPair(c, a) => UnsendPair(c, a),
            RecvPair(c, a) => UnrecvPair(c, a),
            UnsendPair(c, a) => SendPair(c, a),
            UnrecvPair(c, a) => RecvPair(c, a),
            AddImm(a, k) => AddImm(a, k.wrapping_neg()),
            XorReg(..) | SwapReg(..) => self,
            Commit(_) => return Err(Horizon),
        })
    }

    pub(super) fn lanes(self) -> Vec<Self> {
        match self {
            SendPair(c, [a, b]) => vec![Send(c, a), Send(c, b)],
            RecvPair(c, [a, b]) => vec![Recv(c, a), Recv(c, b)],
            UnsendPair(c, [a, b]) => vec![Unsend(c, b), Unsend(c, a)],
            UnrecvPair(c, [a, b]) => vec![Unrecv(c, b), Unrecv(c, a)],
            _ => vec![self],
        }
    }

    pub(super) fn registers(self) -> Vec<usize> {
        match self {
            Send(_, a) | Recv(_, a) | Unsend(_, a) | Unrecv(_, a) | AddImm(a, _) => vec![a],
            XorReg(a, b) | SwapReg(a, b) => vec![a, b],
            SendPair(_, r) | RecvPair(_, r) | UnsendPair(_, r) | UnrecvPair(_, r) => r.to_vec(),
            Commit(_) => vec![],
        }
    }

    pub(super) fn channel(self) -> Option<usize> {
        match self {
            Send(c, _)
            | Recv(c, _)
            | Unsend(c, _)
            | Unrecv(c, _)
            | Commit(c)
            | SendPair(c, _)
            | RecvPair(c, _)
            | UnsendPair(c, _)
            | UnrecvPair(c, _) => Some(c),
            _ => None,
        }
    }

    pub(super) fn pushes(self) -> bool {
        matches!(self, Send(..) | SendPair(..) | Unrecv(..) | UnrecvPair(..))
    }
}

#[doc = "Region and channel identifiers remain stable when a relay is removed."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Program {
    #[doc = "Ordered instruction stream of each island."]
    pub regions: BTreeMap<usize, Vec<Op>>,
    #[doc = "Named SPSC edges."]
    pub channels: BTreeMap<usize, Channel>,
}

impl Program {
    #[doc = "Check bounds before copying or scheduling any untrusted program."]
    pub fn validate(&self) -> Result<()> {
        if !(1..=MAX_REGIONS).contains(&self.regions.len()) {
            return Err(Bound("regions"));
        }
        if self.channels.len() > MAX_CHANNELS {
            return Err(Bound("channels"));
        }
        for ch in self.channels.values() {
            if !(1..=MAX_CAPACITY).contains(&ch.capacity) {
                return Err(Bound("capacity"));
            }
            if ch.src == ch.dst
                || ![ch.src, ch.dst]
                    .iter()
                    .all(|r| self.regions.contains_key(r))
            {
                return Err(Invalid("channel endpoints"));
            }
        }
        let mut count = 0;
        let mut flows = BTreeMap::new();
        for (&region, ops) in &self.regions {
            if ops.len() > MAX_OPS {
                return Err(Bound("operations"));
            }
            for &op in ops {
                let lanes = op.lanes();
                count += lanes.len();
                if count > MAX_OPS {
                    return Err(Bound("operations"));
                }
                let regs = op.registers();
                if regs.iter().any(|&r| r >= REGISTERS) || matches!(&regs[..], [a,b] if a == b) {
                    return Err(Invalid("register operands"));
                }
                let Some(c) = op.channel() else { continue };
                let ch = self.channels.get(&c).ok_or(Invalid("unknown channel"))?;
                let reverse = matches!(lanes[0], Unsend(..) | Unrecv(..));
                let producer = op.pushes() != reverse;
                if region != if producer { ch.src } else { ch.dst } {
                    return Err(Invalid("transfer endpoint"));
                }
                let (dir, balance) = flows.entry(c).or_insert((reverse, 0_i32));
                if *dir != reverse {
                    return Err(Invalid("mixed channel directions"));
                }
                *balance += if op.pushes() { 1 } else { -1 } * lanes.len() as i32;
            }
        }
        if flows.values().any(|&(_, n)| n != 0) {
            return Err(Invalid("unbalanced FIFO"));
        }
        Ok(())
    }

    pub(super) fn inverse(&self) -> Result<Self> {
        let mut p = self.clone();
        for ops in p.regions.values_mut() {
            ops.reverse();
            for op in ops {
                *op = op.inverse()?;
            }
        }
        Ok(p)
    }

    pub(super) fn commits(&self) -> bool {
        self.regions
            .values()
            .flatten()
            .any(|op| matches!(op, Commit(_)))
    }
}

#[doc = "A concrete boundary state with per-channel FIFO contents and ordered receipts."]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct State {
    #[doc = "One register file per region."]
    pub registers: BTreeMap<usize, [u32; REGISTERS]>,
    #[doc = "Queue fronts are the oldest words."]
    pub queues: BTreeMap<usize, VecDeque<u32>>,
    #[doc = "Irreversible outputs in issue order."]
    pub receipts: Vec<(usize, u32)>,
}

impl State {
    #[doc = "Construct an empty state for a well-formed topology."]
    pub fn zeroed(p: &Program) -> Result<Self> {
        p.validate()?;
        Ok(Self {
            registers: p.regions.keys().map(|&r| (r, [0; REGISTERS])).collect(),
            queues: p.channels.keys().map(|&c| (c, VecDeque::new())).collect(),
            receipts: Vec::new(),
        })
    }

    pub(super) fn validate(&self, p: &Program) -> Result<()> {
        if self.registers.keys().ne(p.regions.keys()) || self.queues.keys().ne(p.channels.keys()) {
            return Err(Invalid("state shape"));
        }
        if self.receipts.len() > MAX_OPS
            || self
                .queues
                .iter()
                .any(|(c, q)| q.len() > p.channels[c].capacity)
        {
            return Err(Bound("state"));
        }
        if !self.receipts.is_empty() {
            return Err(Horizon);
        }
        Ok(())
    }
}
