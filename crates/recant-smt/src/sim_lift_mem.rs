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
//!   parameter, no word poison: [`Data::begin`]). The R-MIR run fills the
//!   shadows from its inputs.
//! - **Poison word by word (#459).** `M` carries the poison of each word
//!   (`llvm_store::Mem::poison`, as the whole-run `lift` reading's since
//!   #443): a store sets its word's poison to its value's, a load is poison
//!   with its index or its word, and a result word is poison with its
//!   word, which the end's claim then waives. Before #459, `M` carried
//!   none here: a word stored from a poison value read as that value's
//!   bits, so the claim asked more than LLVM.
//! - **At a loop's top**, both runs start from one memory ([`Data::top`]):
//!   `DATA` with each word of each written array's shadow a free word,
//!   below `2^w` for an array of width `w` below 32, and no word of `M`
//!   poison.
//! - **At each arrival at a loop's top**, the segment claims
//!   ([`Data::related`]) that the R-MIR memory is `M` outside the shadows,
//!   that each shadow word is `M`'s where `M`'s is not poison, that each
//!   shadow word of a narrow array is below `2^w`, and that `M` is `DATA`
//!   outside the shadows with no word poison there. Each arrival's state
//!   is then a top's with the free words the R-MIR words, but for `M`'s
//!   poison words: the top has each of them defined, equal to the R-MIR
//!   word. The induction over the cuts is the solver's, not an argument
//!   here, save for those words. A defined word refines a poison one:
//!   every run LLVM allows from the top's state is one it allows from the
//!   arrival's (from a poison word, LLVM allows the runs from any one
//!   value of it, and more). So the segment from the top proves a
//!   stronger obligation than the arrival's state asks, never a weaker
//!   one: R-MIR's run from there is right for a run LLVM allows.
//!
//!   The top's poison is not free (#459's review): with a free flag, the
//!   segment must hold where a shadow word is poison though no store
//!   wrote poison there, and a load of it then gives a poison index, which
//!   the `oob` claim refutes. That refuted a right program that main
//!   proved (`stores_sim_poison`'s `a loaded index after a loop`). So a
//!   poison word waives the claim at the arrival it reaches and at `C`'s
//!   end, not in a segment after a loop's top.
//!
//!   The parts of `M` alone (`M` is `DATA` outside the shadows, no poison
//!   there) cannot refute a program alone (#432): no lifted statement
//!   reaches `M`. A segment's `M` starts as `initial` or as the top's
//!   memory (the parts assumed); a store writes `zext(val)` of the array's
//!   own width at `base + zext(idx)`, and its poison at the same address; a
//!   join picks one edge's memory. So a run whose `M` breaks a part at an
//!   arrival has, on the same path before it, a store whose index is
//!   poison or not below its array's words: that run breaks the segment's
//!   `oob` claim too. The parts are checked anyway;
//!   `tests::the_claim_at_an_arrival_has_its_parts` pins them.
//! - **At `C`'s end**, no memory claim: the copies (`out ^= m[s + i]`) are
//!   the end's words, which the result claim checks where `M`'s word is
//!   not poison, and each block of the uncompute half gives back the
//!   memory it was entered with (`crate::sim_invert`'s machine mode, from
//!   a free memory).

use crate::llvm_bv::V;
use crate::llvm_ir::Func;
use crate::llvm_mem::DATA;
use crate::llvm_store::{self, DEFINED};
use crate::machine::Mem;
use crate::smtlib::{Script, Sort, and, app, eq, lit, or};
use recant_lift::Lifted;
use recant_mir::ir::{Instr, MemOp};
use std::collections::HashMap;

/// The claim's added part for a function with a run-time load and no
/// run-time store.
pub(crate) const LOADS_CLAIM: &str = " With a run-time load, every segment and block reads one data memory, any memory whose constant tables hold their words (the pre_table_ premises): an R-MIR segment does not stop at all (no SMem: every address below msize), the lifted program exchanges no word with it (so it holds the same memory at every cut), and no LLVM run reaches a run-time load whose index is poison or not below its array's length (not oob).";

/// The claim's added part for a function with a run-time store.
pub(crate) const STORES_CLAIM: &str = " With a run-time store, every segment and block runs on the data memory, any memory whose constant tables hold their words (the pre_table_ premises), and the LLVM run on its own memory M (the data memory with each written array's words in its shadow, a store's word its value's bits) and M's poison of each word (a store's word poison with its value): an R-MIR segment does not stop at all (no SMem: every address below msize), and no LLVM run reaches a run-time load or store whose index is poison or not below its array's length (not oob). At C's begin the R-MIR memory is the data memory and M has each shadow word its parameter, no word poison; at the top of every loop both are one memory, the data memory with each shadow word any word (below 2^w for an array of width w), no word of M poison; where a run reaches a loop's top, the R-MIR memory is M outside the shadows, each shadow word M's unless M's is poison, each below 2^w for an array of width w, and M is the data memory with its own shadow words, no other word poison. At C's end, a result word M leaves poison is waived.";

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
/// Every shadow address of `m`, paired with its array width.
pub(crate) fn shadow_words(m: &crate::llvm_mem::Memory) -> Vec<(u32, u32)> {
    let mut shadow = Vec::new();
    for a in &m.arrays {
        if let Some(base) = a.shadow {
            let n = a.bytes / (a.width / 8);
            shadow.extend((base..base + n).map(|w| (w, a.width)));
        }
    }
    shadow
}

pub(crate) fn data(s: &mut Script, f: &Func, l: &Lifted, msize: u32) -> Result<Data, String> {
    let m = f.memory.as_ref().ok_or("no memory")?;
    let shadow = shadow_words(m);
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

/// The array `base` with each shadow word `words[i]`.
fn shadowed(base: &str, shadow: &[(u32, u32)], words: &[String]) -> String {
    let mut term = base.to_string();
    for ((a, _), w) in shadow.iter().zip(words) {
        term = app("store", &[&term, &lit(32, u64::from(*a)), w]);
    }
    term
}

/// The word of array `m` at each shadow address.
fn own(m: &str, shadow: &[(u32, u32)]) -> Vec<String> {
    shadow
        .iter()
        .map(|(a, _)| app("select", &[m, &lit(32, u64::from(*a))]))
        .collect()
}

impl Data {
    /// Does the function store at a run-time index?
    pub(crate) fn written(&self) -> bool {
        !self.shadow.is_empty()
    }

    /// The reading's memory at `C`'s begin: [`llvm_store::initial`] of
    /// `f` with the parameters `env`, no word poison. `None` without a
    /// run-time store (no memory of its own).
    pub(crate) fn begin(
        &self,
        f: &Func,
        env: &HashMap<String, V>,
    ) -> Result<Option<llvm_store::Mem>, String> {
        match f.memory.as_ref().filter(|_| self.written()) {
            Some(m) => llvm_store::initial(m, env, true).map(Some),
            None => Ok(None),
        }
    }

    /// The memory at a loop's top, its words named `<tag>s<i>` (added to
    /// `inputs`): the R-MIR memory, the reading's `M` (the same words, no
    /// word poison: the module documentation), and what is assumed of the
    /// free words. Without a run-time store, `DATA` as at the begin.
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
        let term = s.define("tm", Sort::Mem, &shadowed(DATA, &self.shadow, &words));
        let r = Mem {
            array: term.clone(),
            size: self.mem.size.clone(),
        };
        (
            r,
            Some(llvm_store::Mem {
                bits: term,
                poison: Some(s.define("tp", Sort::Flags, DEFINED)),
            }),
            assumed,
        )
    }

    /// A `Bool` at an arrival at a loop's top: the R-MIR memory `r` is a
    /// memory a top starts from, with the reading's `m` (the module
    /// documentation): `r` is `m` outside the shadows, each shadow word
    /// `m`'s where `m`'s is not poison and below `2^w`, and `m` is `DATA`
    /// outside the shadows with no word poison there. `None` without a
    /// run-time store: the memory is `DATA` at every cut (no `EXCH`).
    pub(crate) fn related(&self, r: Option<&str>, m: Option<&llvm_store::Mem>) -> Option<String> {
        if !self.written() {
            return None;
        }
        let (Some(r), Some(m), Some(p)) = (r, m, m.and_then(|m| m.poison.as_deref())) else {
            return Some("false".to_string());
        };
        let (rs, ms, ps) = (
            own(r, &self.shadow),
            own(&m.bits, &self.shadow),
            own(p, &self.shadow),
        );
        let mut out = vec![eq(r, &shadowed(&m.bits, &self.shadow, &rs))];
        for ((x, y), q) in rs.iter().zip(&ms).zip(&ps) {
            out.push(or(&[q.clone(), eq(x, y)]));
        }
        out.extend(
            rs.iter()
                .zip(&self.shadow)
                .filter_map(|(x, (_, w))| below(x, *w)),
        );
        out.push(eq(&m.bits, &shadowed(DATA, &self.shadow, &ms)));
        out.push(eq(p, &shadowed(DEFINED, &self.shadow, &ps)));
        Some(and(&out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The claim at an arrival has its parts: the R-MIR memory is `M`
    /// outside the shadows, each shadow word `M`'s unless `M`'s is poison,
    /// each word of a narrow array below `2^w`, `M` is `DATA` with its own
    /// shadow words, and no other word of `M` is poison. No program
    /// refutes the last two alone (the `oob` claim and the reading's
    /// stores imply them), so this test pins them. A memory with no
    /// poison is refuted.
    #[test]
    fn the_claim_at_an_arrival_has_its_parts() {
        let d = Data {
            mem: Mem {
                array: DATA.into(),
                size: lit(32, 4),
            },
            pre: Vec::new(),
            shadow: vec![(2, 16), (3, 32)],
        };
        let m = llvm_store::Mem {
            bits: "lm".into(),
            poison: Some("lp".into()),
        };
        let c = d.related(Some("rm"), Some(&m)).expect("a claim");
        let at = |x: &str, a: u64| app("select", &[x, &lit(32, a)]);
        let store = |x: &str, w: [String; 2]| {
            let one = app("store", &[x, &lit(32, 2), &w[0]]);
            app("store", &[&one, &lit(32, 3), &w[1]])
        };
        let word = |a| or(&[at("lp", a), eq(&at("rm", a), &at("lm", a))]);
        let parts = [
            eq("rm", &store("lm", [at("rm", 2), at("rm", 3)])),
            word(2),
            word(3),
            app("bvult", &[&at("rm", 2), &lit(32, 1 << 16)]),
            eq("lm", &store(DATA, [at("lm", 2), at("lm", 3)])),
            eq("lp", &store(DEFINED, [at("lp", 2), at("lp", 3)])),
        ];
        assert_eq!(c, and(&parts));
        assert_eq!(d.related(None, Some(&m)).as_deref(), Some("false"));
        assert_eq!(d.related(Some("rm"), None).as_deref(), Some("false"));
        let flagless = llvm_store::Mem {
            poison: None,
            ..m.clone()
        };
        assert_eq!(
            d.related(Some("rm"), Some(&flagless)).as_deref(),
            Some("false")
        );
        let none = Data {
            shadow: Vec::new(),
            ..d
        };
        assert_eq!(none.related(Some("rm"), Some(&m)), None);
    }
}
