//! The data memory of the `lift-sim` certificate ([`crate::sim_lift`]),
//! for a function with a run-time load (#368) or a run-time store (#423).
//!
//! **Loads alone.** The R-MIR runs read [`crate::llvm_mem::DATA`] of the
//! checker's `msize`, as the LLVM runs do, under its tables' and narrow
//! arrays' premises. The lifted program must exchange no word with it (no
//! `EXCH`, else refused): its MXORs change no word, so every cut has the
//! memory the run started with, the one memory the next segment starts
//! from, and each block of the uncompute half gives it back
//! (`crate::sim_invert`'s machine mode).
//!
//! **Stores** (`crate::llvm_store`). The lifted program exchanges words
//! with the memory: the fill, and each store's `h <=> m[base + x]`. So the
//! memory is part of the relation at each cut:
//!
//! - **At `C`'s begin**, the R-MIR memory is `DATA` and the reading's own
//!   memory `M` is [`crate::llvm_store::initial`] (each shadow word its
//!   parameter). The R-MIR run fills the shadows from its inputs.
//! - **At a loop's top**, both runs start from one memory ([`Data::top`]):
//!   `DATA` with each word of each written array's shadow a free word,
//!   below `2^w` for an array of width `w` below 32.
//! - **At each arrival at a loop's top**, the segment claims
//!   ([`Data::related`]) that the R-MIR memory is `M`, that `M` is `DATA`
//!   outside the shadows (it is `DATA` with its own shadow words), and
//!   that each shadow word of a narrow array is below `2^w`. That is
//!   exactly the top's memory with the free words those of `M`, so every
//!   memory a run can bring to a top is one the segment from there starts
//!   from: the induction over the cuts is the solver's, not an argument
//!   here.
//!
//!   The second and third parts (`M` is `DATA` outside the shadows, each
//!   narrow shadow word below `2^w`) cannot refute a program alone
//!   (#432): they are of `M` alone, and no lifted statement reaches `M`.
//!   A segment's `M` starts as `initial` (each shadow word a `noundef`
//!   parameter of `w` bits, zero-extended) or as the top's memory (the
//!   parts assumed); a store writes `zext(val)` of the array's own width
//!   at `base + zext(idx)`; a join picks one edge's memory. So a run whose
//!   `M` breaks a part at an arrival has, on the same path before it, a
//!   store whose index is poison or not below its array's words: that run
//!   breaks the segment's `oob` claim too. The parts are checked anyway;
//!   `tests::the_claim_at_an_arrival_has_its_parts` pins them.
//! - **At `C`'s end**, no memory claim: the copies (`out ^= m[s + i]`) are
//!   the end's words, which the result claim checks, and each block of
//!   the uncompute half gives back the memory it was entered with
//!   (`crate::sim_invert`'s machine mode, from a free memory).

use crate::llvm_ir::Func;
use crate::llvm_store;
use crate::machine::Mem;
use crate::smtlib::{Script, Sort, and, app, eq, lit};
use recant_lift::Lifted;
use recant_mir::ir::{Instr, MemOp};

/// The claim's added part for a function with a run-time load and no
/// run-time store.
pub(crate) const LOADS_CLAIM: &str = " With a run-time load, every segment and block reads one data memory, any memory whose constant tables hold their words (the pre_table_ premises): an R-MIR segment does not stop at all (no SMem: every address below msize), the lifted program exchanges no word with it (so it holds the same memory at every cut), and no LLVM run reaches a run-time load whose index is poison or not below its array's length (not oob).";

/// The claim's added part for a function with a run-time store.
pub(crate) const STORES_CLAIM: &str = " With a run-time store, every segment and block runs on the data memory, any memory whose constant tables hold their words (the pre_table_ premises), and the LLVM run on its own memory M (the data memory with each written array's words in its shadow, a store's word its value's bits): an R-MIR segment does not stop at all (no SMem: every address below msize), and no LLVM run reaches a run-time load or store whose index is poison or not below its array's length (not oob). At C's begin the R-MIR memory is the data memory and M has each shadow word its parameter; at the top of every loop both are one memory, the data memory with each shadow word any word (below 2^w for an array of width w); where a run reaches a loop's top, the R-MIR memory is M, and M is the data memory with its own shadow words, each below 2^w for an array of width w.";

/// The data memory of a lifted function ([`data`]).
#[derive(Clone, Debug)]
pub(crate) struct Data {
    /// The R-MIR memory at `C`'s begin: `DATA` of the checker's `msize`.
    pub(crate) mem: Mem,
    /// The tables' and narrow arrays' premises.
    pub(crate) pre: Vec<(String, String)>,
    /// Each shadow word of each written array: its address and the
    /// array's width (none without a run-time store).
    pub(crate) shadow: Vec<(u32, u32)>,
}

/// The data memory of `f`, which has a run-time load or store, with
/// `msize` words.
pub(crate) fn data(s: &mut Script, f: &Func, l: &Lifted, msize: u32) -> Result<Data, String> {
    let m = f.memory.as_ref().ok_or("no memory")?;
    let mut shadow = Vec::new();
    for a in &m.arrays {
        if let Some(base) = a.shadow {
            let n = a.bytes / (a.width / 8);
            shadow.extend((base..base + n).map(|w| (w, a.width)));
        }
    }
    if shadow.is_empty() && exchanges(l) {
        return Err("the lifted program exchanges a word with the data memory (EXCH) and stores at no run-time index: a segment could leave another memory than the one the next starts from".into());
    }
    let pre = crate::llvm_mem::declare(s, f).ok_or("no run-time load")?;
    let mem = Mem {
        array: crate::llvm_mem::DATA.to_string(),
        size: lit(32, u64::from(msize)),
    };
    Ok(Data { mem, pre, shadow })
}

/// Does the lifted module exchange a word with the memory?
fn exchanges(l: &Lifted) -> bool {
    let m = &l.module;
    std::iter::once(&m.main)
        .chain(&m.procs)
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| {
            matches!(
                i,
                Instr::Mem {
                    op: MemOp::Exch,
                    ..
                }
            )
        })
}

/// `bits` below `2^w`, for a width below 32.
fn below(bits: &str, w: u32) -> Option<String> {
    (w < 32).then(|| app("bvult", &[bits, &lit(32, 1 << w)]))
}

/// `DATA` with each shadow word `words[i]`.
fn shadowed(shadow: &[(u32, u32)], words: &[String]) -> String {
    let mut term = crate::llvm_mem::DATA.to_string();
    for ((a, _), w) in shadow.iter().zip(words) {
        term = app("store", &[&term, &lit(32, u64::from(*a)), w]);
    }
    term
}

impl Data {
    /// Does the function store at a run-time index?
    pub(crate) fn written(&self) -> bool {
        !self.shadow.is_empty()
    }

    /// The memory at a loop's top, its words named `<tag>s<i>` (added to
    /// `inputs`): the R-MIR memory, the reading's `M` (the same term), and
    /// what is assumed of the free words. Without a run-time store, `DATA`
    /// as at the begin.
    pub(crate) fn top(
        &self,
        s: &mut Script,
        tag: &str,
        inputs: &mut Vec<String>,
    ) -> (Mem, Option<llvm_store::Mem>, Vec<String>) {
        if !self.written() {
            return (self.mem.clone(), None, Vec::new());
        }
        let mut words = Vec::new();
        let mut assumed = Vec::new();
        for (i, (_, w)) in self.shadow.iter().enumerate() {
            let x = s.declare(&format!("{tag}s{i}"), Sort::Bv(32));
            inputs.push(x.clone());
            assumed.extend(below(&x, *w));
            words.push(x);
        }
        let term = s.define("tm", Sort::Mem, &shadowed(&self.shadow, &words));
        let r = Mem {
            array: term.clone(),
            size: self.mem.size.clone(),
        };
        (
            r,
            Some(llvm_store::Mem {
                bits: term,
                poison: None,
            }),
            assumed,
        )
    }

    /// A `Bool` at an arrival at a loop's top: the R-MIR memory `r` is the
    /// reading's `m`, and `m` is a memory a top starts from (`DATA` with
    /// its own shadow words, each below `2^w`). `None` without a run-time
    /// store: the memory is `DATA` at every cut (no `EXCH`).
    pub(crate) fn related(&self, r: Option<&str>, m: Option<&llvm_store::Mem>) -> Option<String> {
        if !self.written() {
            return None;
        }
        let (Some(r), Some(m)) = (r, m) else {
            return Some("false".to_string());
        };
        let own: Vec<String> = self
            .shadow
            .iter()
            .map(|(a, _)| app("select", &[&m.bits, &lit(32, u64::from(*a))]))
            .collect();
        let mut out = vec![eq(r, &m.bits), eq(&m.bits, &shadowed(&self.shadow, &own))];
        out.extend(
            own.iter()
                .zip(&self.shadow)
                .filter_map(|(x, (_, w))| below(x, *w)),
        );
        Some(and(&out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The claim at an arrival has its three parts: the R-MIR memory is
    /// `M`, `M` is `DATA` with its own shadow words, and each word of a
    /// narrow array is below `2^w`. No program refutes the last two alone
    /// (the `oob` claim and the reading's zero-extended stores imply
    /// them), so this test pins them.
    #[test]
    fn the_claim_at_an_arrival_has_its_parts() {
        let d = Data {
            mem: Mem {
                array: "data".into(),
                size: lit(32, 4),
            },
            pre: Vec::new(),
            shadow: vec![(2, 16), (3, 32)],
        };
        let m = llvm_store::Mem {
            bits: "lm".into(),
            poison: None,
        };
        let c = d.related(Some("rm"), Some(&m)).expect("a claim");
        let at = |a: u64| app("select", &["lm", &lit(32, a)]);
        let own = shadowed(&d.shadow, &[at(2), at(3)]);
        let below = app("bvult", &[&at(2), &lit(32, 1 << 16)]);
        assert_eq!(c, and(&[eq("rm", "lm"), eq("lm", &own), below]));
        assert_eq!(d.related(None, Some(&m)).as_deref(), Some("false"));
        assert_eq!(d.related(Some("rm"), None).as_deref(), Some("false"));
        let none = Data {
            shadow: Vec::new(),
            ..d
        };
        assert_eq!(none.related(Some("rm"), Some(&m)), None);
    }
}
