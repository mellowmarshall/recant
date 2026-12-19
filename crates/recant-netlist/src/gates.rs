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

    /// Every node's value, with `input(var, bit)` for the inputs.
    pub fn eval(&self, input: &dyn Fn(usize, usize) -> bool) -> Vec<bool> {
        let mut vals = Vec::with_capacity(self.nodes.len());
        for n in &self.nodes {
            let v = match &n.gate {
                Gate::Input { var, bit } => input(*var, *bit),
                Gate::Op { op, ins } => {
                    let x: Vec<bool> = ins.iter().map(|b| b.value(&vals)).collect();
                    op.eval(&x)
                }
            };
            vals.push(v);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every folded form agrees with the gate it stands for, on every
    /// input value.
    #[test]
    fn folding_keeps_the_functions() {
        let mut g = Graph::default();
        let (a, b, c) = (g.input(0, 0), g.input(0, 1), g.input(0, 2));
        let bits = [a, b, c, !a, Bit::Const(false), Bit::Const(true)];
        let mut cases = Vec::new();
        for &x in &bits {
            for &y in &bits {
                cases.push(([x, y, y], 0, g.xor(x, y)));
                cases.push(([x, y, y], 1, g.and(x, y)));
                cases.push(([x, y, y], 2, g.or(x, y)));
                for &z in &bits {
                    cases.push(([x, y, z], 3, g.mux(x, y, z)));
                }
            }
        }
        for v in 0..8u32 {
            let vals = g.eval(&|_, bit| v >> bit & 1 == 1);
            for (ins, f, out) in &cases {
                let [x, y, z] = ins.map(|b| b.value(&vals));
                let want = match f {
                    0 => x != y,
                    1 => x && y,
                    2 => x || y,
                    _ => {
                        if x {
                            y
                        } else {
                            z
                        }
                    }
                };
                assert_eq!(out.value(&vals), want, "{ins:?} f{f}");
            }
        }
        // no gate reads a constant
        for n in &g.nodes {
            if let Gate::Op { ins, .. } = &n.gate {
                assert!(ins.iter().all(|b| matches!(b, Bit::Node { .. })));
            }
        }
    }

    /// The OR of two ANDs on complementary selects is one mux, whatever
    /// the order of each AND's inputs; on selects that are not
    /// complements it stays an OR.
    #[test]
    fn an_or_of_selects_is_a_mux() {
        let mut g = Graph::default();
        let (s, x, y, t) = (g.input(0, 0), g.input(1, 0), g.input(2, 0), g.input(3, 0));
        let (sx, ys) = (g.and(s, x), g.and(y, !s));
        let m = g.or(sx, ys);
        let Bit::Node { id, inv: false } = m else {
            panic!("{m:?}")
        };
        let want = Gate::Op {
            op: Op::Mux,
            ins: vec![s, x, y],
        };
        assert_eq!(g.nodes[id].gate, want);
        let tx = g.and(t, x);
        let o = g.or(tx, ys);
        for v in 0..16u32 {
            let vals = g.eval(&|var, _| v >> var & 1 == 1);
            let [s, x, y, t] = [0, 1, 2, 3].map(|i| v >> i & 1 == 1);
            assert_eq!(m.value(&vals), if s { x } else { y }, "{v}");
            assert_eq!(o.value(&vals), t && x || !s && y, "{v}");
        }
        assert!(!g.nodes.iter().skip(id + 1).any(|n| n.gate == want));
    }

    /// A gate of the same function on the same inputs is the earlier
    /// node, so `x ⊕ x` of a recomputed AND folds to 0; other inputs or
    /// another function make a new node.
    #[test]
    fn equal_gates_are_one_node() {
        let mut g = Graph::default();
        let (a, b) = (g.input(0, 0), g.input(1, 0));
        let x = g.and(a, b);
        g.half = Half::Reverse;
        assert_eq!(g.and(a, b), x);
        assert_eq!(g.xor(x, g.clone().and(a, b)), Bit::Const(false));
        let n = g.nodes.len();
        assert_ne!(g.and(b, a), x);
        assert_ne!(g.and(a, !b), x);
        assert_ne!(g.xor(a, b), x);
        assert_eq!(g.nodes.len(), n + 3);
        assert_eq!(g.nodes[n].half, Half::Reverse);
    }

    /// An XOR of an XOR and one of its inputs, in either order and either
    /// polarity, is the other input with no new node, and agrees with the
    /// XOR on every value; an XOR with a third input stays a gate.
    #[test]
    fn an_xor_undoes_its_own_input() {
        let mut g = Graph::default();
        let (c, t, u) = (g.input(0, 0), g.input(1, 0), g.input(2, 0));
        let x = g.xor(c, t);
        let n = g.nodes.len();
        let cases = [
            (x, t, c),
            (t, x, c),
            (x, c, t),
            (!x, t, !c),
            (x, !t, !c),
            (!t, !x, c),
        ];
        for (a, b, want) in cases {
            assert_eq!(g.xor(a, b), want, "{a:?} {b:?}");
        }
        assert_eq!(g.nodes.len(), n);
        let y = g.xor(x, u);
        assert_eq!(g.nodes.len(), n + 1);
        for v in 0..8u32 {
            let vals = g.eval(&|var, _| v >> var & 1 == 1);
            for (a, b, want) in cases {
                assert_eq!(a.value(&vals) != b.value(&vals), want.value(&vals), "{v}");
            }
            assert_eq!(y.value(&vals), (v.count_ones() & 1) == 1, "{v}");
        }
    }
}
