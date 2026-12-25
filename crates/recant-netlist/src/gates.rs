//! The bit-level gate graph: inputs and 2LAL gates ([`Op::And`],
//! [`Op::Xor`], [`Op::Mux`]) over [`Bit`]s, with constants folded and the
//! NOT of a dual-rail signal free (a complemented [`Bit`] reads the
//! signal's two wires swapped).
//!
//! **Sharing.** A gate of the same function on the same inputs as an
//! earlier node is that node (issue #1013): the reverse half's
//! recomputation of a forward value is the forward value itself, so its
//! uncompute `x ⊕ x` folds to 0 (`d ^= a & b` from `d = 0` undoes to
//! wiring, not to an XOR of two ANDs). Likewise an XOR of an XOR and
//! one of its inputs is the other input (issue #1083): `(c ⊕ t) ⊕ t`
//! folds to `c`, so `c ^= a & b` with `c` an input undoes to wiring too.
//!
//! **Select.** The OR of two ANDs on complementary selects, `(s ∧ x) ∨
//! (¬s ∧ y)`, is the mux `s ? x : y` (issue #1055), one gate where the
//! ANDs it reads are left unread (not live).

use std::collections::HashMap;

use recant_spice::lal2_chain::Op;

/// Maximum gate-graph nodes allowed during netlist expansion (fail-closed guard
/// against oversized unrolled circuits).
pub const MAX_NODES: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OpKey {
    Buf,
    And,
    Xor,
    Mux,
    Select(usize),
}

impl OpKey {
    fn from_op(op: Op) -> Self {
        match op {
            Op::Buf => OpKey::Buf,
            Op::And => OpKey::And,
            Op::Xor => OpKey::Xor,
            Op::Mux => OpKey::Mux,
            Op::Select(r) => OpKey::Select(r),
        }
    }
}

type GateKey = (OpKey, u8, [Bit; 3]);

/// A bit of a word: a constant, or a node's output, possibly complemented.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bit {
    /// A constant.
    Const(bool),
    /// Node `id`'s output; `inv`: its complement.
    Node {
        /// The node.
        id: usize,
        /// Whether this is the complement.
        inv: bool,
    },
}

/// The complement.
impl std::ops::Not for Bit {
    type Output = Bit;

    fn not(self) -> Bit {
        match self {
            Bit::Const(b) => Bit::Const(!b),
            Bit::Node { id, inv } => Bit::Node { id, inv: !inv },
        }
    }
}

impl Bit {
    /// The value, from the node values `vals`.
    pub fn value(self, vals: &[bool]) -> bool {
        match self {
            Bit::Const(b) => b,
            Bit::Node { id, inv } => vals[id] != inv,
        }
    }
}

/// The half of the netlist a node belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// The program (and the inputs).
    Forward,
    /// The program's inverse.
    Reverse,
}

/// What a node is.
#[derive(Clone, Debug, PartialEq)]
pub enum Gate {
    /// Bit `bit` of variable `var` at the start.
    Input {
        /// The variable's index in the store.
        var: usize,
        /// The bit.
        bit: usize,
    },
    /// A gate; no input is a constant.
    Op {
        /// The function.
        op: Op,
        /// The inputs, in the order of [`Op::eval`].
        ins: Vec<Bit>,
    },
}

/// A node.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What it is.
    pub gate: Gate,
    /// Its half.
    pub half: Half,
}

/// A gate graph; new gates go to the half [`Graph::half`].
#[derive(Clone, Debug)]
pub struct Graph {
    /// The nodes, each after its inputs.
    pub nodes: Vec<Node>,
    /// The half new nodes join.
    pub half: Half,
    index: HashMap<GateKey, usize>,
}

impl PartialEq for Graph {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes && self.half == other.half
    }
}

impl Default for Graph {
    fn default() -> Graph {
        Graph {
            nodes: Vec::new(),
            half: Half::Forward,
            index: HashMap::new(),
        }
    }
}

impl Graph {
    fn gate_key(gate: &Gate) -> Option<GateKey> {
        let Gate::Op { op, ins } = gate else {
            return None;
        };
        if ins.len() > 3 {
            return None;
        }
        let mut arr = [Bit::Const(false); 3];
        for (slot, &b) in arr.iter_mut().zip(ins) {
            *slot = b;
        }
        Some((OpKey::from_op(*op), ins.len() as u8, arr))
    }

    /// A new node of `gate`, or the earlier node of the same gate
    /// (module notes).
    fn push(&mut self, gate: Gate) -> Bit {
        if let Some(key) = Self::gate_key(&gate) {
            if let Some(&id) = self.index.get(&key)
                && self.nodes.get(id).is_some_and(|n| n.gate == gate)
            {
                return Bit::Node { id, inv: false };
            }
            let id = self.nodes.len();
            self.nodes.push(Node {
                gate,
                half: self.half,
            });
            self.index.insert(key, id);
            return Bit::Node { id, inv: false };
        }
        if let Gate::Op { .. } = gate
            && let Some(id) = self.nodes.iter().position(|n| n.gate == gate)
        {
            return Bit::Node { id, inv: false };
        }
        self.nodes.push(Node {
            gate,
            half: self.half,
        });
        Bit::Node {
            id: self.nodes.len() - 1,
            inv: false,
        }
    }

    /// Bit `bit` of variable `var` at the start.
    pub fn input(&mut self, var: usize, bit: usize) -> Bit {
        self.push(Gate::Input { var, bit })
    }

    /// `a ⊕ b`.
    pub fn xor(&mut self, a: Bit, b: Bit) -> Bit {
        match (a, b) {
            (Bit::Const(x), y) | (y, Bit::Const(x)) => {
                if x {
                    !y
                } else {
                    y
                }
            }
            _ if a == b => Bit::Const(false),
            _ if a == !b => Bit::Const(true),
            _ if let Some(x) = self.cancel(a, b).or(self.cancel(b, a)) => x,
            _ => self.push(Gate::Op {
                op: Op::Xor,
                ins: vec![a, b],
            }),
        }
    }

    /// `a ⊕ b` when `a` is an XOR (or its complement) one of whose
    /// inputs is `b` (or its complement): the other input, complemented
    /// as the two differ.
    fn cancel(&self, a: Bit, b: Bit) -> Option<Bit> {
        let (Bit::Node { id, inv }, Bit::Node { id: k, inv: kb }) = (a, b) else {
            return None;
        };
        let Gate::Op { op: Op::Xor, ins } = &self.nodes[id].gate else {
            return None;
        };
        (0..2).find_map(|i| match (ins[i], ins[1 - i]) {
            (Bit::Node { id: u, inv: iu }, other) if u == k => {
                Some(if inv != (kb != iu) { !other } else { other })
            }
            _ => None,
        })
    }

    /// `a ∧ b`.
    pub fn and(&mut self, a: Bit, b: Bit) -> Bit {
        match (a, b) {
            (Bit::Const(x), y) | (y, Bit::Const(x)) => {
                if x {
                    y
                } else {
                    Bit::Const(false)
                }
            }
            _ if a == b => a,
            _ if a == !b => Bit::Const(false),
            _ => self.push(Gate::Op {
                op: Op::And,
                ins: vec![a, b],
            }),
        }
    }

    /// `a ∨ b` (De Morgan: the complement of an AND of complements), or
    /// the mux of a select (module notes).
    pub fn or(&mut self, a: Bit, b: Bit) -> Bit {
        if let Some([s, x, y]) = self.select(a, b) {
            return self.mux(s, x, y);
        }
        !self.and(!a, !b)
    }

    /// `[s, x, y]` when `a` is `s ∧ x` and `b` is `¬s ∧ y` (either input
    /// of either AND the select).
    fn select(&self, a: Bit, b: Bit) -> Option<[Bit; 3]> {
        let and = |b: Bit| match b {
            Bit::Node { id, inv: false } => match &self.nodes[id].gate {
                Gate::Op { op: Op::And, ins } => Some([ins[0], ins[1]]),
                _ => None,
            },
            _ => None,
        };
        let (p, q) = (and(a)?, and(b)?);
        for i in 0..2 {
            for j in 0..2 {
                if p[i] == !q[j] {
                    return Some([p[i], p[1 - i], q[1 - j]]);
                }
            }
        }
        None
    }

    /// `s ? x : y`.
    pub fn mux(&mut self, s: Bit, x: Bit, y: Bit) -> Bit {
        match (s, x, y) {
            (Bit::Const(c), ..) => {
                if c {
                    x
                } else {
                    y
                }
            }
            _ if x == y => x,
            (_, Bit::Const(true), _) => self.or(s, y),
            (_, Bit::Const(false), _) => self.and(!s, y),
            (_, _, Bit::Const(true)) => self.or(!s, x),
            (_, _, Bit::Const(false)) => self.and(s, x),
            _ if x == s => self.or(s, y),
            _ if x == !s => self.and(!s, y),
            _ if y == s => self.and(s, x),
            _ if y == !s => self.or(!s, x),
            _ => self.push(Gate::Op {
                op: Op::Mux,
                ins: vec![s, x, y],
            }),
        }
    }

    pub(crate) fn eval_into(
        &self,
        mut input: impl FnMut(usize, usize) -> bool,
        vals: &mut Vec<bool>,
    ) {
        vals.clear();
        vals.reserve(self.nodes.len());
        for n in &self.nodes {
            let v = match &n.gate {
                Gate::Input { var, bit } => input(*var, *bit),
                Gate::Op { op, ins } => eval_op(*op, ins, vals),
            };
            vals.push(v);
        }
    }

    /// Every node's value, with `input(var, bit)` for the inputs.
    pub fn eval(&self, input: &dyn Fn(usize, usize) -> bool) -> Vec<bool> {
        let mut vals = Vec::with_capacity(self.nodes.len());
        self.eval_into(input, &mut vals);
        vals
    }

    /// The nodes that `roots` depend on, flagged by index.
    pub fn live(&self, roots: &[Bit]) -> Vec<bool> {
        let mut live = vec![false; self.nodes.len()];
        for b in roots {
            if let Bit::Node { id, .. } = b {
                live[*id] = true;
            }
        }
        for id in (0..self.nodes.len()).rev() {
            if let (true, Gate::Op { ins, .. }) = (live[id], &self.nodes[id].gate) {
                for b in ins {
                    if let Bit::Node { id: j, .. } = b {
                        live[*j] = true;
                    }
                }
            }
        }
        live
    }
}

fn eval_op(op: Op, ins: &[Bit], vals: &[bool]) -> bool {
    match (op, ins) {
        (Op::Buf, [a]) => a.value(vals),
        (Op::And, [a, b]) => a.value(vals) && b.value(vals),
        (Op::Xor, [a, b]) => a.value(vals) != b.value(vals),
        (Op::Mux, [s, x, y]) => {
            if s.value(vals) {
                x.value(vals)
            } else {
                y.value(vals)
            }
        }
        (_, [a]) => op.eval(&[a.value(vals)]),
        (_, [a, b]) => op.eval(&[a.value(vals), b.value(vals)]),
        (_, [a, b, c]) => op.eval(&[a.value(vals), b.value(vals), c.value(vals)]),
        _ => {
            let x: Vec<bool> = ins.iter().map(|b| b.value(vals)).collect();
            op.eval(&x)
        }
    }
}

#[cfg(test)]
mod tests;
