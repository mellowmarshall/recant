use super::{Op, OptLawError::*, Program, Result};
use std::collections::BTreeMap;

#[doc = "Deterministic tie breaks for ready region heads."]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Policy {
    #[doc = "Next local clock edge, with periods assigned in region order."]
    ClockDriven,
    #[doc = "Rotate the first eligible region after each issue."]
    RoundRobin,
    #[doc = "Prefer the lowest region identifier."]
    Priority,
    #[doc = "Drain consumers first, breaking ties in reverse order."]
    Adversarial,
}

impl Policy {
    #[doc = "All policies used by both proof and replay."]
    pub const ALL: [Self; 4] = [
        Self::ClockDriven,
        Self::RoundRobin,
        Self::Priority,
        Self::Adversarial,
    ];
}

pub(super) type Step = (usize, Op);

#[derive(Default)]
pub(super) struct Plan {
    pub steps: Vec<Step>,
    pub blocked: Vec<Step>,
}

impl Plan {
    pub fn complete(self) -> Result<Vec<Step>> {
        if self.blocked.is_empty() {
            Ok(self.steps)
        } else {
            Err(Deadlock)
        }
    }
}

pub(super) fn plan(p: &Program, policy: Policy, mut sizes: BTreeMap<usize, usize>) -> Plan {
    let mut result = Plan::default();
    let n = p.regions.len();
    let mut pc = vec![0; n];
    let mut cursor = 0;
    let mut time = 0;
    loop {
        let mut ready = Vec::new();
        result.blocked.clear();
        for (i, (&r, ops)) in p.regions.iter().enumerate() {
            let Some(&op) = ops.get(pc[i]) else { continue };
            if let Some(c) = op.channel() {
                let len = sizes.entry(c).or_default();
                let available = if op.pushes() {
                    p.channels[&c].capacity - *len
                } else {
                    *len
                };
                if available < op.lanes().len() {
                    result.blocked.push((r, op));
                    continue;
                }
            }
            let period = i + 1;
            let key = match policy {
                Policy::ClockDriven => ((time / period + 1) * period, n - i),
                Policy::RoundRobin => (0, (i + n - cursor) % n),
                Policy::Priority => (0, i),
                Policy::Adversarial => (usize::from(op.pushes()), n - i),
            };
            ready.push((key, i, r, op));
        }
        let Some(((tick, _), i, r, op)) = ready.into_iter().min_by_key(|entry| entry.0) else {
            return result;
        };
        time = tick;
        cursor = (i + 1) % n;
        pc[i] += 1;
        if let Some(c) = op.channel() {
            let size = sizes.entry(c).or_default();
            let words = op.lanes().len();
            if op.pushes() {
                *size += words;
            } else {
                *size -= words;
            }
        }
        result.steps.push((r, op));
    }
}

#[derive(Ord, PartialOrd, Eq, PartialEq)]
enum Resource {
    Register(usize, usize),
    Fifo(usize),
    Fence,
}

fn dependence(order: Vec<Step>) -> BTreeMap<Resource, Vec<(usize, Step)>> {
    let mut history: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let mut epoch = 0;
    for (r, op) in order {
        let event = (epoch, (r, op));
        for a in op.registers() {
            history
                .entry(Resource::Register(r, a))
                .or_default()
                .push(event);
        }
        if let Some(c) = op.channel() {
            history.entry(Resource::Fifo(c)).or_default().push(event);
        }
        if matches!(op, Op::Commit(_)) {
            history.entry(Resource::Fence).or_default().push(event);
            epoch += 1;
        }
    }
    history
}

pub(super) fn check_orders(a: &Program, b: &Program, retime: bool) -> Result<()> {
    for policy in Policy::ALL {
        let left = plan(a, policy, BTreeMap::new()).complete()?;
        let right = plan(b, policy, BTreeMap::new()).complete()?;
        if retime && dependence(left) != dependence(right) {
            return Err(Refused("dependent event order"));
        }
    }
    Ok(())
}
