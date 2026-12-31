#![doc = "Polarity-aware fixed-point commuting inverse gate cancellation for R4LAL-2W useful-op counting."]

use std::collections::HashMap;

use crate::optical::RevGate;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CanonGate {
    Not(usize),
    Cnot(usize, usize),
    Toffoli(usize, usize, usize),
    Swap(usize, usize),
    Fredkin(usize, usize, usize),
}

fn canon_self_inverse(g: RevGate) -> Option<CanonGate> {
    match g {
        RevGate::Not { target } => Some(CanonGate::Not(target)),
        RevGate::Cnot { control, target } => Some(CanonGate::Cnot(control, target)),
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => Some(CanonGate::Toffoli(
            control1.min(control2),
            control1.max(control2),
            target,
        )),
        RevGate::Swap { a, b } => Some(CanonGate::Swap(a.min(b), a.max(b))),
        RevGate::Fredkin { control, a, b } => Some(CanonGate::Fredkin(control, a.min(b), a.max(b))),
        RevGate::OeoAbsorb { .. } => None,
    }
}

fn top_live(stack: &mut Vec<usize>, next: &[Option<RevGate>]) -> Option<usize> {
    while let Some(&idx) = stack.last() {
        if next[idx].is_some() {
            return Some(idx);
        }
        stack.pop();
    }
    None
}

fn top_live_entry(
    stack: &mut Vec<(usize, bool)>,
    next: &[Option<RevGate>],
) -> Option<(usize, bool)> {
    while let Some(&(idx, parity)) = stack.last() {
        if next[idx].is_some() {
            return Some((idx, parity));
        }
        stack.pop();
    }
    None
}

fn gate_max_wire(g: RevGate) -> usize {
    match g {
        RevGate::Not { target } | RevGate::OeoAbsorb { target } => target,
        RevGate::Swap { a, b } => a.max(b),
        RevGate::Cnot { control, target } => control.max(target),
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => control1.max(control2).max(target),
        RevGate::Fredkin { control, a, b } => control.max(a).max(b),
    }
}

struct CancelPass {
    writes: Vec<Vec<usize>>,
    non_not_writes: Vec<Vec<usize>>,
    ctrl_or_nonxor: Vec<Vec<usize>>,
    any: Vec<Vec<usize>>,
    not_parity: Vec<bool>,
    by_gate: HashMap<CanonGate, Vec<(usize, bool)>>,
    next: Vec<Option<RevGate>>,
    changed: bool,
}

impl CancelPass {
    fn new(max_wire: usize) -> Self {
        Self {
            writes: vec![Vec::new(); max_wire],
            non_not_writes: vec![Vec::new(); max_wire],
            ctrl_or_nonxor: vec![Vec::new(); max_wire],
            any: vec![Vec::new(); max_wire],
            not_parity: vec![false; max_wire],
            by_gate: HashMap::new(),
            next: Vec::new(),
            changed: false,
        }
    }

    fn reset(&mut self, cap: usize) {
        for v in &mut self.writes {
            v.clear();
        }
        for v in &mut self.non_not_writes {
            v.clear();
        }
        for v in &mut self.ctrl_or_nonxor {
            v.clear();
        }
        for v in &mut self.any {
            v.clear();
        }
        self.not_parity.fill(false);
        self.by_gate.clear();
        self.next.clear();
        self.next.reserve(cap);
        self.changed = false;
    }

    fn step(&mut self, g: RevGate) {
        if let RevGate::Not { target } = g {
            self.not_parity[target] ^= true;
        }
        let blocker = match g {
            RevGate::Not { target } => top_live(&mut self.ctrl_or_nonxor[target], &self.next),
            RevGate::Cnot { control, target } => {
                top_live(&mut self.non_not_writes[control], &self.next)
                    .max(top_live(&mut self.ctrl_or_nonxor[target], &self.next))
            }
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => top_live(&mut self.writes[control1], &self.next)
                .max(top_live(&mut self.writes[control2], &self.next))
                .max(top_live(&mut self.ctrl_or_nonxor[target], &self.next)),
            RevGate::Swap { a, b } => {
                top_live(&mut self.any[a], &self.next).max(top_live(&mut self.any[b], &self.next))
            }
            RevGate::Fredkin { control, a, b } => top_live(&mut self.writes[control], &self.next)
                .max(top_live(&mut self.any[a], &self.next))
                .max(top_live(&mut self.any[b], &self.next)),
            RevGate::OeoAbsorb { .. } => None,
        };
        let cancelled = canon_self_inverse(g).and_then(|key| {
            let stack = self.by_gate.get_mut(&key)?;
            let (k, saved_parity) = top_live_entry(stack, &self.next)?;
            if blocker.is_none_or(|b| k >= b) {
                stack.pop();
                Some((k, saved_parity))
            } else {
                None
            }
        });
        if let Some((idx, saved_parity)) = cancelled {
            self.next[idx] = None;
            self.changed = true;
            if let RevGate::Cnot { control, target } = g
                && saved_parity != self.not_parity[control]
            {
                self.step(RevGate::Not { target });
            }
            return;
        }
        let idx = self.next.len();
        self.next.push(Some(g));
        if let Some(key) = canon_self_inverse(g) {
            let parity = match g {
                RevGate::Cnot { control, .. } => self.not_parity[control],
                _ => false,
            };
            self.by_gate.entry(key).or_default().push((idx, parity));
        }
        match g {
            RevGate::Not { target } => {
                self.writes[target].push(idx);
                self.any[target].push(idx);
            }
            RevGate::Cnot { control, target } => {
                self.writes[target].push(idx);
                self.non_not_writes[target].push(idx);
                self.ctrl_or_nonxor[control].push(idx);
                self.any[control].push(idx);
                self.any[target].push(idx);
            }
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => {
                self.writes[target].push(idx);
                self.non_not_writes[target].push(idx);
                self.ctrl_or_nonxor[control1].push(idx);
                self.ctrl_or_nonxor[control2].push(idx);
                self.any[control1].push(idx);
                self.any[control2].push(idx);
                self.any[target].push(idx);
            }
            RevGate::Swap { a, b } => {
                self.writes[a].push(idx);
                self.writes[b].push(idx);
                self.non_not_writes[a].push(idx);
                self.non_not_writes[b].push(idx);
                self.ctrl_or_nonxor[a].push(idx);
                self.ctrl_or_nonxor[b].push(idx);
                self.any[a].push(idx);
                self.any[b].push(idx);
            }
            RevGate::Fredkin { control, a, b } => {
                self.writes[a].push(idx);
                self.writes[b].push(idx);
                self.non_not_writes[a].push(idx);
                self.non_not_writes[b].push(idx);
                self.ctrl_or_nonxor[control].push(idx);
                self.ctrl_or_nonxor[a].push(idx);
                self.ctrl_or_nonxor[b].push(idx);
                self.any[control].push(idx);
                self.any[a].push(idx);
                self.any[b].push(idx);
            }
            RevGate::OeoAbsorb { target } => {
                self.writes[target].push(idx);
                self.non_not_writes[target].push(idx);
                self.ctrl_or_nonxor[target].push(idx);
                self.any[target].push(idx);
            }
        }
    }
}

#[doc = "Polarity-aware logic gates left after commuting inverses cancel. `Not` flips on Toffoli/Fredkin controls block cancellation, while `Cnot(c,t); Not(c); Cnot(c,t)` reduces soundly to `Not(c); Not(t)`."]
pub(crate) fn compute_useful_logic_ops(gates: &[RevGate]) -> u64 {
    if gates.is_empty() {
        return 0;
    }
    let mut cur: Vec<RevGate> = gates.to_vec();
    let max_wire = cur.iter().map(|&g| gate_max_wire(g)).max().unwrap_or(0) + 1;
    let mut pass = CancelPass::new(max_wire);
    loop {
        pass.reset(cur.len());
        for g in cur {
            pass.step(g);
        }
        cur = pass.next.iter().copied().flatten().collect();
        if !pass.changed {
            break;
        }
    }
    cur.into_iter()
        .filter(|g| {
            !matches!(
                g,
                RevGate::Not { .. } | RevGate::Swap { .. } | RevGate::OeoAbsorb { .. }
            )
        })
        .count() as u64
}
