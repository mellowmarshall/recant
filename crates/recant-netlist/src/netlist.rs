//! A kernel's bit-level netlist: the forward half, its `main` expanded
//! ([`crate::bits`]), and the reverse half, R-MIR's own inverse of `main`
//! ([`recant_mir::invert::proc`]) expanded on the forward half's outputs.
//! The reverse half's outputs are the inputs again; [`Netlist::verify`]
//! checks both halves against the R-MIR interpreter on every vector.

use recant_mir::invert;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::Checked;

use crate::bits::{Word, expand_with};
use crate::gates::{Bit, Graph, Half};
use crate::kernels::{Kernel, checked, interpret};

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

/// The netlist of `m` at `width` bits (`1..=32`), the variables `zero` starting at 0.
pub fn generate(m: &Module, width: usize, zero: &[usize]) -> Result<Netlist, String> {
    if width == 0 || width > 32 {
        return Err(format!("width {width} is out of range 1..=32"));
    }
    for &z in zero {
        if z >= m.vars.len() {
            return Err(format!(
                "zero variable index {z} out of range (0..{})",
                m.vars.len()
            ));
        }
    }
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
    let mid = expand_with(&mut graph, &m.main, &m.procs, width, start.clone())?;
    graph.half = Half::Reverse;
    let end = expand_with(
        &mut graph,
        &invert::proc(&m.main),
        &m.procs,
        width,
        mid.clone(),
    )?;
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
        let mut vals = Vec::with_capacity(self.graph.nodes.len());
        self.graph
            .eval_into(|v, i| store[v] >> i & 1 == 1, &mut vals);
        vals
    }

    /// The words `ws` from the node values `vals`.
    pub fn words(&self, ws: &[Word], vals: &[bool]) -> Vec<u32> {
        ws.iter().map(|w| word_value(w, vals)).collect()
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

    fn verify_one(
        &self,
        c: &Checked<'_>,
        mask: u32,
        x: &[u32],
        vals: &mut Vec<bool>,
    ) -> Result<(), String> {
        if x.iter().any(|w| w & !mask != 0) {
            return Err(format!("{x:?}: wider than {} bits", self.width));
        }
        self.graph.eval_into(|v, i| x[v] >> i & 1 == 1, vals);
        if !words_match(&self.start, vals, x, u32::MAX) {
            return Err(format!("{x:?}: an ancilla does not start at 0"));
        }
        let fwd = interpret(c, Dir::Forward, x)?;
        if !words_match(&self.mid, vals, &fwd, mask) {
            let mid = self.words(&self.mid, vals);
            let want: Vec<u32> = fwd.iter().map(|w| w & mask).collect();
            return Err(format!("{x:?}: forward half {mid:?}, interpreter {want:?}"));
        }
        let back = interpret(c, Dir::Backward, &fwd)?;
        if !words_match(&self.end, vals, x, u32::MAX) || back.as_slice() != x {
            let end = self.words(&self.end, vals);
            return Err(format!(
                "{x:?}: reverse half {end:?}, interpreter backward {back:?}"
            ));
        }
        Ok(())
    }

    /// Check each vector: the forward half's words are the interpreter's
    /// forward run of `m` (their low bits), and the reverse half's words
    /// are the start again, which the interpreter's backward run from the
    /// forward result gives too.
    pub fn verify(&self, m: &Module, vectors: &[Vec<u32>]) -> Result<(), String> {
        let c = checked(m)?;
        let mask = self.mask();
        let mut vals = Vec::new();
        for x in vectors {
            self.verify_one(&c, mask, x, &mut vals)?;
        }
        Ok(())
    }

    pub(crate) fn verify_with_mid(
        &self,
        m: &Module,
        cases: &[(Vec<u32>, Vec<u32>)],
        mut on_mismatch: impl FnMut(&[u32], &[u32], &[u32]) -> String,
    ) -> Result<(), String> {
        let c = checked(m)?;
        let mask = self.mask();
        let mut vals = Vec::new();
        for (start, want) in cases {
            self.verify_one(&c, mask, start, &mut vals)?;
            if !words_match(&self.mid, &vals, want, mask) {
                let got = self.words(&self.mid, &vals);
                let masked: Vec<u32> = want.iter().map(|w| w & mask).collect();
                return Err(on_mismatch(start, &got, &masked));
            }
        }
        Ok(())
    }
}

fn word_value(w: &[Bit], vals: &[bool]) -> u32 {
    w.iter()
        .enumerate()
        .map(|(i, b)| u32::from(b.value(vals)) << i)
        .sum()
}

fn words_match(ws: &[Word], vals: &[bool], want: &[u32], mask: u32) -> bool {
    if ws.len() != want.len() {
        return false;
    }
    ws.iter()
        .zip(want)
        .all(|(w, &x)| word_value(w, vals) == x & mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::Gate;
    use crate::kernels::{ADDER, KERNELS};

    fn module(src: &str) -> Module {
        let p = recant_syntax::parse_checked(src).unwrap();
        recant_mir::lower::lower(&p).unwrap()
    }

    /// Check `n` on `inputs` with `verify`: the forward half's words are
    /// the interpreter's, the reverse half's the inputs.
    fn agrees(m: &Module, n: &Netlist, inputs: &[Vec<u32>]) {
        n.verify(m, inputs).unwrap();
    }

    /// Every kernel's netlist agrees with the interpreter on every input
    /// of its Boolean check (all 256 pairs of the adder and the W⁰
    /// butterfly, the 4096 of the complex one, each part on all its pairs); the adder has one
    /// XOR per bit and a mux or AND per carry.
    #[test]
    fn kernels_agree_with_the_interpreter() {
        for k in KERNELS {
            let (m, n) = of_kernel(&k).unwrap();
            agrees(&m, &n, &(k.every)());
        }
        let (_, n) = of_kernel(&ADDER).unwrap();
        let ops = |h: Half| {
            let g = n.graph.nodes.iter().filter(|x| x.half == h);
            g.filter(|x| matches!(x.gate, Gate::Op { .. })).count()
        };
        // forward: 4 p, 3 sums, c1, c2, c3; reverse the same but bit 0's
        // `(a0 ⊕ b0) ⊕ a0`, which folds to `b0` (#1083)
        assert_eq!((ops(Half::Forward), ops(Half::Reverse)), (10, 9));
    }

    /// `verify` refuses a netlist whose reverse half does not give the
    /// inputs back, and one whose forward half is wrong.
    #[test]
    fn verify_refuses_bad_netlists() {
        let (m, n) = of_kernel(&ADDER).unwrap();
        let x = (ADDER.every)();
        let mut bad = n.clone();
        bad.end = bad.mid.clone();
        assert!(bad.verify(&m, &x).unwrap_err().contains("reverse half"));
        let mut bad = n.clone();
        bad.mid[1].swap(0, 1);
        assert!(bad.verify(&m, &x).unwrap_err().contains("forward half"));
    }

    /// Literals: their bits are constants folded into the gates (0x13 at
    /// 4 bits is 3), on all 16 values.
    #[test]
    fn literals_expand_on_every_value() {
        let m = module("x\n\nprocedure main\n  x += 5;\n  x ^= 0x13;\n  x -= 3\n");
        let n = generate(&m, 4, &[]).unwrap();
        agrees(&m, &n, &(0..16).map(|x| vec![x]).collect::<Vec<_>>());
    }

    /// A right shift moves high bits down: refused below 32 bits, expanded
    /// at 32.
    #[test]
    fn right_shifts_need_32_bits() {
        let m = module("x y\n\nprocedure main\n  x ^= y >> 1\n");
        assert!(generate(&m, 4, &[]).unwrap_err().contains("width 32"));
        let n = generate(&m, 32, &[]).unwrap();
        agrees(&m, &n, &[vec![0x1234_5678, 0x8000_0003]]);
    }

    /// A right shift of a word masked below `2^width` is exact at that
    /// width (#1086): `(y & 15) >> 3` and `(y & 6) >> 1` at 4 bits on all
    /// 256 inputs; a mask that reaches bit 4, or an OR or XOR with the
    /// mask, stays refused.
    #[test]
    fn masked_right_shifts_expand_at_their_width() {
        let every: Vec<Vec<u32>> = (0..256).map(|v| vec![v & 15, v >> 4]).collect();
        for e in ["(y & 15) >> 3", "(6 & y) >> 1"] {
            let m = module(&format!("x y\n\nprocedure main\n  x ^= {e}\n"));
            agrees(&m, &generate(&m, 4, &[]).unwrap(), &every);
        }
        for e in ["(y & 31) >> 3", "(y | 15) >> 3", "((y & 15) ^ y) >> 1"] {
            let m = module(&format!("x y\n\nprocedure main\n  x ^= {e}\n"));
            let err = generate(&m, 4, &[]).unwrap_err();
            assert!(err.contains("width 32"), "{e}: {err}");
        }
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
        let run = &recant_ast::runs::runs(src).unwrap()[0];
        n.verify(&m, std::slice::from_ref(&run.start)).unwrap();
        let vals = n.values(&run.start);
        assert_eq!(
            recant_ast::runs::Outcome::Ok(n.words(&n.mid, &vals)),
            run.want
        );
        assert!(generate(&m, 4, &[]).unwrap_err().contains("width 32"));
    }
}
