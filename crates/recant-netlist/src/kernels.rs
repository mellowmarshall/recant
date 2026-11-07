//! The kernels of issue #37, Recant programs lowered to R-MIR and run by
//! its interpreter: a 4-bit add update ([`ADDER`], `kernels/adder4.rc`)
//! and a radix-2 FFT butterfly on 4-bit Q3 words ([`BUTTERFLY`],
//! `kernels/butterfly4.rc`), each with its input vectors.

use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};

/// A kernel: its program, the netlist width, its ancillas and inputs.
#[derive(Debug, Clone, Copy)]
pub struct Kernel {
    /// The name.
    pub name: &'static str,
    /// The Recant source.
    pub source: &'static str,
    /// The netlist's word width, bits.
    pub width: usize,
    /// The variables that start at 0 (constant bits in the netlist).
    pub zero: &'static [&'static str],
    /// The input vectors: one word per store variable (an ancilla's 0).
    pub vectors: fn() -> Vec<Vec<u32>>,
}

/// Every `(a, b)` of 4 bits.
fn every_pair() -> Vec<Vec<u32>> {
    (0..256).map(|x| vec![x & 15, x >> 4]).collect()
}

/// The Q3 values of the butterfly's sample: both ends of the range, 0 and
/// ±1, and the values next to the ends.
pub const Q3_SAMPLE: [i32; 8] = [-8, -7, -2, -1, 0, 1, 6, 7];

/// Every pair of [`Q3_SAMPLE`] as 4-bit words, with the ancilla `d` = 0.
fn q3_pairs() -> Vec<Vec<u32>> {
    let w = |x: i32| (x & 15) as u32;
    let mut v = Vec::new();
    for a in Q3_SAMPLE {
        for b in Q3_SAMPLE {
            v.push(vec![w(a), w(b), 0]);
        }
    }
    v
}

/// The adder: `b += a` at 4 bits, every input pair.
pub const ADDER: Kernel = Kernel {
    name: "adder4",
    source: include_str!("../kernels/adder4.rc"),
    width: 4,
    zero: &[],
    vectors: every_pair,
};

/// The butterfly: `(a, b, 0) → (a + b, b, a − b)` at 4 bits, the pairs of
/// [`Q3_SAMPLE`].
pub const BUTTERFLY: Kernel = Kernel {
    name: "butterfly4",
    source: include_str!("../kernels/butterfly4.rc"),
    width: 4,
    zero: &["d"],
    vectors: q3_pairs,
};

/// The kernels.
pub const KERNELS: [Kernel; 2] = [ADDER, BUTTERFLY];

impl Kernel {
    /// The program lowered to R-MIR.
    pub fn module(&self) -> Result<Module, String> {
        let p = recant_syntax::parse_checked(self.source)
            .map_err(|d| format!("{}: {d:?}", self.name))?;
        lower(&p).map_err(|d| format!("{}: {d:?}", self.name))
    }

    /// The indices of the ancillas.
    pub fn zero_vars(&self, m: &Module) -> Result<Vec<usize>, String> {
        self.zero
            .iter()
            .map(|z| {
                m.vars
                    .iter()
                    .position(|v| v == z)
                    .ok_or(format!("no variable {z}"))
            })
            .collect()
    }
}

/// The interpreter's result of running `m` from `store` in `dir`.
pub fn interpret(m: &Module, dir: Dir, store: &[u32]) -> Result<Vec<u32>, String> {
    let c = wf::check(m).map_err(|e| format!("{e:?}"))?;
    run(&c, dir, 1 << 16, 1 << 16, store).map_err(|s| s.name().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_syntax::runs::{Outcome, runs};

    /// Each kernel's run lines hold in the interpreter, forward and back.
    #[test]
    fn the_kernels_run_as_stated() {
        for k in KERNELS {
            let m = k.module().unwrap();
            let rs = runs(k.source).unwrap();
            assert!(!rs.is_empty(), "{}", k.name);
            for r in rs {
                let Outcome::Ok(want) = &r.want else {
                    panic!("{}: a run that stops", k.name)
                };
                assert_eq!(&interpret(&m, Dir::Forward, &r.start).unwrap(), want);
                assert_eq!(interpret(&m, Dir::Backward, want).unwrap(), r.start);
            }
        }
        assert_eq!((ADDER.vectors)().len(), 256);
        assert_eq!((BUTTERFLY.vectors)().len(), 64);
    }
}
