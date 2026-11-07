//! A kernel's bit-level netlist: the forward half, its `main` expanded
//! ([`crate::bits`]), and the reverse half, R-MIR's own inverse of `main`
//! ([`recant_mir::invert::proc`]) expanded on the forward half's outputs.
//! The reverse half's outputs are the inputs again; [`Netlist::verify`]
//! checks both halves against the R-MIR interpreter on every vector.

use recant_mir::invert;
use recant_mir::ir::{Dir, Module};

use crate::bits::{Word, expand};
use crate::gates::{Bit, Graph, Half};
use crate::kernels::{Kernel, interpret};

/// A generated netlist.
#[derive(Debug, Clone)]
pub struct Netlist {
    /// The gates.
    pub graph: Graph,
    /// The store's variable names.
    pub vars: Vec<String>,
    /// The word width, bits.
    pub width: usize,
    /// The words at the start: input bits, or constant 0 for an ancilla.
    pub start: Vec<Word>,
    /// The words after `main` (the forward half's outputs).
    pub mid: Vec<Word>,
    /// The words after the inverse (the reverse half's outputs).
    pub end: Vec<Word>,
}

/// The netlist of `m` at `width` bits, the variables `zero` starting at 0.
pub fn generate(m: &Module, width: usize, zero: &[usize]) -> Result<Netlist, String> {
    let mut graph = Graph::default();
    let mut start = Vec::new();
    for v in 0..m.vars.len() {
        let w: Word = (0..width)
            .map(|i| {
                if zero.contains(&v) {
                    Bit::Const(false)
                } else {
                    graph.input(v, i)
                }
            })
            .collect();
        start.push(w);
    }
    let mid = expand(&mut graph, &m.main, width, start.clone())?;
    graph.half = Half::Reverse;
    let end = expand(&mut graph, &invert::proc(&m.main), width, mid.clone())?;
    Ok(Netlist {
        graph,
        vars: m.vars.clone(),
        width,
        start,
        mid,
        end,
    })
}

/// The netlist of kernel `k`.
pub fn of_kernel(k: &Kernel) -> Result<(Module, Netlist), String> {
    let m = k.module()?;
    let n = generate(&m, k.width, &k.zero_vars(&m)?)?;
    Ok((m, n))
}

impl Netlist {
    /// The mask of a word.
    pub fn mask(&self) -> u32 {
        if self.width >= 32 {
            u32::MAX
        } else {
            (1 << self.width) - 1
        }
    }

    /// Every node's value with the store `store` at the start.
    pub fn values(&self, store: &[u32]) -> Vec<bool> {
        self.graph.eval(&|v, i| store[v] >> i & 1 == 1)
    }

    /// The words `ws` from the node values `vals`.
    pub fn words(&self, ws: &[Word], vals: &[bool]) -> Vec<u32> {
        ws.iter()
            .map(|w| {
                w.iter()
                    .enumerate()
                    .map(|(i, b)| u32::from(b.value(vals)) << i)
                    .sum()
            })
            .collect()
    }

    /// The output bits of both halves.
    pub fn outputs(&self) -> Vec<Bit> {
        self.mid
            .iter()
            .chain(&self.end)
            .flatten()
            .copied()
            .collect()
    }

    /// Check each vector: the forward half's words are the interpreter's
    /// forward run of `m` (their low bits), and the reverse half's words
    /// are the start again, which the interpreter's backward run from the
    /// forward result gives too.
    pub fn verify(&self, m: &Module, vectors: &[Vec<u32>]) -> Result<(), String> {
        for x in vectors {
            if x.iter().any(|w| w & !self.mask() != 0) {
                return Err(format!("{x:?}: wider than {} bits", self.width));
            }
            let vals = self.values(x);
            let (start, mid, end) = (
                self.words(&self.start, &vals),
                self.words(&self.mid, &vals),
                self.words(&self.end, &vals),
            );
            if &start != x {
                return Err(format!("{x:?}: an ancilla does not start at 0"));
            }
            let fwd = interpret(m, Dir::Forward, x)?;
            let want: Vec<u32> = fwd.iter().map(|w| w & self.mask()).collect();
            if mid != want {
                return Err(format!("{x:?}: forward half {mid:?}, interpreter {want:?}"));
            }
            let back = interpret(m, Dir::Backward, &fwd)?;
            if end != *x || back != *x {
                return Err(format!(
                    "{x:?}: reverse half {end:?}, interpreter backward {back:?}"
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::Gate;
    use crate::kernels::KERNELS;

    /// Both kernels' netlists agree with the interpreter on all their
    /// vectors; the adder has one XOR per bit and a mux or AND per carry.
    #[test]
    fn kernels_agree_with_the_interpreter() {
        for k in KERNELS {
            let (m, n) = of_kernel(&k).unwrap();
            n.verify(&m, &(k.vectors)()).unwrap();
        }
        let (_, n) = of_kernel(&crate::kernels::ADDER).unwrap();
        let ops = |h: Half| {
            let g = n.graph.nodes.iter().filter(|x| x.half == h);
            g.filter(|x| matches!(x.gate, Gate::Op { .. })).count()
        };
        // forward: 4 p, 3 sums, c1, c2, c3; reverse the same
        assert_eq!((ops(Half::Forward), ops(Half::Reverse)), (10, 10));
    }

    /// The ChaCha quarter round of spec/lang/examples at 32 bits: adds,
    /// XORs and rotations by 16, 12, 8 and 7, as wiring, against its run
    /// line; at 4 bits the rotations are refused.
    #[test]
    fn chacha_quarter_round_expands_at_32_bits() {
        let src = include_str!("../../../spec/lang/examples/chacha_quarter_round.rc");
        let p = recant_syntax::parse_checked(src).unwrap();
        let m = recant_mir::lower::lower(&p).unwrap();
        let n = generate(&m, 32, &[]).unwrap();
        let run = &recant_syntax::runs::runs(src).unwrap()[0];
        n.verify(&m, std::slice::from_ref(&run.start)).unwrap();
        let vals = n.values(&run.start);
        assert_eq!(
            recant_syntax::runs::Outcome::Ok(n.words(&n.mid, &vals)),
            run.want
        );
        assert!(generate(&m, 4, &[]).unwrap_err().contains("width 32"));
    }
}
