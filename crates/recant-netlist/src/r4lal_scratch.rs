#![doc = "Sound canonical GF(2) XOR-sum and DAG-shared AND scratch-output prover for R4LAL-2W netlists."]

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::gates::MAX_NODES;
use crate::r4lal::{R4lalCellKind, R4lalError, R4lalNetlist};

const MAX_SCRATCH_EXPRS: usize = MAX_NODES * 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SymBit {
    id: u32,
    inv: bool,
}

impl SymBit {
    const ZERO: Self = Self { id: 0, inv: false };
    const ONE: Self = Self { id: 0, inv: true };
}

impl std::ops::Not for SymBit {
    type Output = Self;

    fn not(self) -> Self {
        Self {
            id: self.id,
            inv: !self.inv,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Atom {
    Input(usize, usize),
    And(SymBit, SymBit),
}

struct ScratchProver {
    atoms: Vec<Atom>,
    atom_expr: Vec<u32>,
    exprs: Vec<Vec<u32>>,
    expr_intern: HashMap<Vec<u32>, u32>,
    and_intern: HashMap<(SymBit, SymBit), u32>,
}

impl ScratchProver {
    fn new() -> Self {
        let mut expr_intern = HashMap::new();
        expr_intern.insert(Vec::new(), 0);
        Self {
            atoms: Vec::new(),
            atom_expr: Vec::new(),
            exprs: vec![Vec::new()],
            expr_intern,
            and_intern: HashMap::new(),
        }
    }

    fn intern_terms(&mut self, terms: Vec<u32>) -> u32 {
        if let Some(&id) = self.expr_intern.get(&terms) {
            return id;
        }
        let id = self.exprs.len() as u32;
        self.expr_intern.insert(terms.clone(), id);
        self.exprs.push(terms);
        id
    }

    fn input(&mut self, var: usize, bit: usize) -> SymBit {
        let atom_id = self.atoms.len() as u32;
        self.atoms.push(Atom::Input(var, bit));
        let expr_id = self.intern_terms(vec![atom_id]);
        self.atom_expr.push(expr_id);
        SymBit {
            id: expr_id,
            inv: false,
        }
    }

    fn xor_terms(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len() + b.len());
        let (mut i, mut j) = (0usize, 0usize);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                Ordering::Less => {
                    out.push(a[i]);
                    i += 1;
                }
                Ordering::Greater => {
                    out.push(b[j]);
                    j += 1;
                }
                Ordering::Equal => {
                    i += 1;
                    j += 1;
                }
            }
        }
        out.extend_from_slice(&a[i..]);
        out.extend_from_slice(&b[j..]);
        out
    }

    fn xor(&mut self, a: SymBit, b: SymBit) -> SymBit {
        if a.id == b.id {
            return SymBit {
                id: 0,
                inv: a.inv ^ b.inv,
            };
        }
        if a.id == 0 {
            return SymBit {
                id: b.id,
                inv: a.inv ^ b.inv,
            };
        }
        if b.id == 0 {
            return SymBit {
                id: a.id,
                inv: a.inv ^ b.inv,
            };
        }
        let merged = Self::xor_terms(&self.exprs[a.id as usize], &self.exprs[b.id as usize]);
        let id = self.intern_terms(merged);
        SymBit {
            id,
            inv: a.inv ^ b.inv,
        }
    }

    fn absorb_single_and(&self, candidate: SymBit, other: SymBit) -> Option<SymBit> {
        if candidate.inv {
            return None;
        }
        let terms = &self.exprs[candidate.id as usize];
        if terms.len() != 1 {
            return None;
        }
        let Atom::And(p, q) = self.atoms[terms[0] as usize] else {
            return None;
        };
        if other == p || other == q {
            Some(candidate)
        } else if other == !p || other == !q {
            Some(SymBit::ZERO)
        } else {
            None
        }
    }

    fn cmp_key(a_terms: &[u32], a_inv: bool, b_terms: &[u32], b_inv: bool) -> Ordering {
        a_terms
            .len()
            .cmp(&b_terms.len())
            .then_with(|| a_terms.cmp(b_terms))
            .then_with(|| a_inv.cmp(&b_inv))
    }

    fn and(&mut self, a: SymBit, b: SymBit) -> SymBit {
        if a == SymBit::ZERO || b == SymBit::ZERO {
            return SymBit::ZERO;
        }
        if a == SymBit::ONE {
            return b;
        }
        if b == SymBit::ONE {
            return a;
        }
        if a == b {
            return a;
        }
        if a == !b {
            return SymBit::ZERO;
        }
        if let Some(res) = self
            .absorb_single_and(a, b)
            .or_else(|| self.absorb_single_and(b, a))
        {
            return res;
        }
        let c_terms = Self::xor_terms(&self.exprs[a.id as usize], &self.exprs[b.id as usize]);
        let c_inv = !(a.inv ^ b.inv);
        let a_terms = &self.exprs[a.id as usize];
        let b_terms = &self.exprs[b.id as usize];

        let (small, large) = if Self::cmp_key(a_terms, a.inv, b_terms, b.inv) == Ordering::Less {
            (a, b)
        } else {
            (b, a)
        };
        let small_terms = &self.exprs[small.id as usize];
        let large_terms = &self.exprs[large.id as usize];
        let (lo, hi) = if Self::cmp_key(&c_terms, c_inv, large_terms, large.inv) == Ordering::Less {
            let c_lt_small =
                Self::cmp_key(&c_terms, c_inv, small_terms, small.inv) == Ordering::Less;
            let c_id = self.intern_terms(c_terms);
            let c_bit = SymBit {
                id: c_id,
                inv: c_inv,
            };
            if c_lt_small {
                (c_bit, small)
            } else {
                (small, c_bit)
            }
        } else {
            (small, large)
        };

        if let Some(res) = self
            .absorb_single_and(lo, hi)
            .or_else(|| self.absorb_single_and(hi, lo))
        {
            return res;
        }
        if let Some(&atom_id) = self.and_intern.get(&(lo, hi)) {
            return SymBit {
                id: self.atom_expr[atom_id as usize],
                inv: false,
            };
        }
        let atom_id = self.atoms.len() as u32;
        self.atoms.push(Atom::And(lo, hi));
        self.and_intern.insert((lo, hi), atom_id);
        let expr_id = self.intern_terms(vec![atom_id]);
        self.atom_expr.push(expr_id);
        SymBit {
            id: expr_id,
            inv: false,
        }
    }
}

pub(crate) fn prove_scratch_outputs(net: &R4lalNetlist) -> Result<(bool, usize), R4lalError> {
    let mut prover = ScratchProver::new();
    let zero = SymBit::ZERO;
    let mut bits = vec![None; net.wires.len()];
    for (i, &w) in net.inputs.iter().enumerate() {
        let var = i / net.width;
        bits[w] = Some(if net.zero_vars.contains(&var) {
            zero
        } else {
            prover.input(var, i % net.width)
        });
    }
    for &w in &net.scratch_inputs {
        bits[w] = Some(zero);
    }
    for cell in &net.cells {
        let mut inputs = [zero; 3];
        for (slot, &w) in inputs.iter_mut().zip(&cell.inputs) {
            *slot = bits[w].ok_or_else(|| R4lalError::Invalid(format!("undriven wire {w}")))?;
        }
        let [a, b, c] = inputs;
        let outputs = match cell.kind {
            R4lalCellKind::Buf => inputs,
            R4lalCellKind::Inv => [!a, zero, zero],
            R4lalCellKind::Swap => [b, a, zero],
            R4lalCellKind::Cnot => [a, prover.xor(b, a), zero],
            R4lalCellKind::Toffoli => {
                let enabled = prover.and(a, b);
                [a, b, prover.xor(c, enabled)]
            }
            R4lalCellKind::CuccaroMaj => {
                let ab = prover.xor(b, a);
                let ac = prover.xor(c, a);
                let carry = prover.and(ab, ac);
                [prover.xor(a, carry), ab, ac]
            }
            R4lalCellKind::Fredkin => {
                let diff = prover.xor(c, b);
                let toggle = prover.and(a, diff);
                [a, prover.xor(b, toggle), prover.xor(c, toggle)]
            }
            R4lalCellKind::CuccaroUma => {
                let carry = prover.and(b, c);
                let first = prover.xor(a, carry);
                let last = prover.xor(c, first);
                [first, prover.xor(b, last), last]
            }
            R4lalCellKind::Mux => {
                let diff = prover.xor(c, b);
                let toggle = prover.and(a, diff);
                [a, prover.xor(b, toggle), diff]
            }
        };
        for (&w, bit) in cell.outputs.iter().zip(outputs) {
            bits[w] = Some(bit);
        }
        if prover.atoms.len() > MAX_NODES || prover.exprs.len() > MAX_SCRATCH_EXPRS {
            return Err(R4lalError::LimitExceeded("scratch proof nodes"));
        }
    }
    let unknown = net
        .scratch_outputs
        .iter()
        .filter(|&&w| bits[w] != Some(zero))
        .count();
    Ok((unknown == 0, unknown))
}
