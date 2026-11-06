//! One lemma per rule and constant, not one per register choice (#214).
//! The structural backend check ([`crate::backend_struct`]) relies on the
//! lemma of each instance's **canonical** instance ([`canonical`]): the
//! same rule and `k`, r0 kept, every other register renamed in order of
//! first use to r1, r2, and so on. This module is trusted code, pinned by
//! the `structural` tests and their mutants; it uses no solver.
//!
//! **The argument (stated once).** Let `c` be the canonical instance of
//! `i` and `pi` the map from `c`'s registers to `i`'s: one to one, r0 to
//! r0, so it extends to a permutation `s` of the 32 registers that keeps
//! r0. [`renamed`] checks that `i`'s words are `c`'s, word by word, with
//! the same instruction, every register field (the spec's `operands` of
//! the instruction, [`crate::pisa_operands`]) mapped by `pi`, and every
//! other field (an immediate, a shift, an offset) equal. The spec's meaning
//! of an instruction reads and writes registers only through those fields,
//! and gives no register number a meaning of its own but r0 (it reads 0),
//! which `s` keeps; the PC, BR and the data memory do not depend on the
//! register numbers. So `i`'s words, run from a machine whose registers are
//! a machine `M`'s permuted by `s`, run as `c`'s words run from `M`, step
//! for step, with the same stops and the registers permuted by `s`. The
//! lemma's claim ([`crate::backend_rules`]) is closed under `s`: every
//! register free but the temporaries (0, and `s` maps `c`'s temporaries to
//! `i`'s), the meaning on the roles' registers, and every other register
//! and data word unchanged. So `c`'s lemma, proved, is `i`'s. (The encoder,
//! [`crate::pisa`], gives one more register a meaning: the stack register
//! of a machine with a free stack base. Of the rule lemmas' machines only
//! `exch`'s has one, its address register `a` (#252, `backend_consts`);
//! `s` maps `c`'s `a` to `i`'s, so `i`'s words run on the permuted
//! machine whose stack register is `i`'s `a`.)

use crate::pisa_decode::decode;
use crate::pisa_operands::operands;
use recant_backend::rules::Inst;
use recant_emu::isa::Reg;
use std::collections::{BTreeMap, BTreeSet};

/// The canonical instance of `i` (module doc), and the map from each of
/// its registers to `i`'s.
pub fn canonical(i: &Inst) -> (Inst, BTreeMap<u32, u32>) {
    let (regs, pi) = in_order(&i.regs);
    let c = Inst {
        rule: i.rule.clone(),
        regs,
        k: i.k,
    };
    (c, pi)
}

/// `regs` renamed in order of first use to r1, r2, and so on, r0 kept
/// (module doc), and the map from each canonical register to its own.
pub fn in_order(regs: &[Reg]) -> (Vec<Reg>, BTreeMap<u32, u32>) {
    let mut to: BTreeMap<u32, u32> = BTreeMap::from([(0, 0)]);
    let mut out = Vec::new();
    for r in regs {
        let next = to.len() as u32;
        let c = *to.entry(r.bits()).or_insert(next);
        out.push(Reg::from_bits(c));
    }
    (out, to.into_iter().map(|(n, c)| (c, n)).collect())
}

/// Check that `got` is `canon` with every register field mapped by `pi`
/// and every other field equal (module doc); `pi` must be one to one and
/// map r0 to r0.
pub fn renamed(canon: &[u32], got: &[u32], pi: &BTreeMap<u32, u32>) -> Result<(), String> {
    // one to one with r0 to r0: so no other register goes to r0
    let images: BTreeSet<u32> = pi.values().copied().collect();
    if images.len() != pi.len() || pi.get(&0) != Some(&0) {
        return Err(format!(
            "the renaming {pi:?} is not one to one with r0 kept"
        ));
    }
    if canon.len() != got.len() {
        return Err(format!(
            "{} words, not the rule's {}",
            got.len(),
            canon.len()
        ));
    }
    for (j, (c, g)) in canon.iter().zip(got).enumerate() {
        let (c, g) = (decode(*c)?, decode(*g)?);
        if c.name != g.name || c.fields.len() != g.fields.len() {
            return Err(format!(
                "word {j}: `{}`, not the rule's `{}`",
                g.name, c.name
            ));
        }
        let regs = operands(c.name)?;
        for ((f, x), (h, y)) in c.fields.iter().zip(&g.fields) {
            let want = match regs.contains(f) {
                true => *pi
                    .get(x)
                    .ok_or_else(|| format!("word {j}: r{x} is not renamed"))?,
                false => *x,
            };
            if f != h || *y != want {
                return Err(format!(
                    "word {j}: `{}` field `{h}` is {y}, not the rule's {want}",
                    c.name
                ));
            }
        }
    }
    Ok(())
}
