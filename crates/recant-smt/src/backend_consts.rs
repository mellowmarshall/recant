//! One lemma per rule, not one per immediate (#237, #252). A rule whose
//! meaning takes its immediate `k` as an expression (`Meaning::Update`,
//! and `Meaning::Shift`) and whose code puts `k` only in fields the encoder
//! reads as a word (an `XORI` or `ADDI` immediate, or the `sh` amount of a
//! shift or rotation: `pisa_step::reads_free`) is **general**: its lemma
//! ([`crate::backend_rules::lemma`]) is proved once, with `k` a free word.
//! So is `exch`, whose `k` is a data address and not in its code: its
//! lemma's address is a free word (below). Every other rule's code and
//! meaning do not read `k`. This module is trusted code, pinned by the
//! `structural` tests and their mutants; it uses no solver.
//!
//! **The argument (stated once).** Let `c` be a canonical instance
//! ([`crate::backend_rename`]) of a general rule. Its **holes** ([`holes`])
//! are the fields that differ between its words at `k` = 0 and at `k` = 1:
//! the fields where the template writes `k`. The lemma runs the words at
//! `k` = 0 with each hole's bits a free term ([`crate::pisa_word::Free`]):
//! the low `width` bits of a free word `K`, where `width` is the field's
//! width in the spec's encoding. Its premise is the range of `K`
//! ([`range`]): `K` is its low `width` bits zero-extended, or sign-extended
//! for a rule whose `k` is written signed (`Rule::signed`, `ADDI`). Its
//! claim is the rule's meaning of `K` (`Meaning::update` applied to `K` as
//! a word). So the lemma, proved, says: for every `K` in the range, the
//! words with each hole holding the low bits of `K` do the meaning of `K`.
//! [`instance`] checks, for an instance with immediate `k`, that `c`'s
//! words at `k` are the words at 0, word by word, with the same
//! instruction and every field equal but the holes, and each hole holds
//! bits whose extension is `k` (so `k` is in the range and the hole holds
//! its low bits). The encoder decodes each word by its fields and reads a
//! free field as it reads the field's bits (the `sh` of a shift or a
//! rotation as the amount, below 32, of the spec's `shlk`, `shrk`,
//! `rotlk` and `rotrk`), so `c`'s words at `k` run as the lemma's words
//! with `K` = `k`. And the meaning is an R-MIR expression of `k`: the
//! literal `k` in the structural check, the free word `K` in the lemma,
//! whose value is `k`. For an update it is the same function of both. For
//! a shift it is the shift by the number `k` for the literal, and for `K`
//! the choice of the 32 shifts by a number (`rules::shifted_by`), whose
//! value is the shift by `K` for every word `K` (one factor `K == n` is 1
//! when `K` < 32; none is when `K` ≥ 32, where R-MIR's shift is 0): at
//! `K` = `k`, the same word. So the lemma at `K` = `k` is `c`'s lemma at
//! `k`; the renaming argument then makes it the instance's.
//!
//! **`exch`'s address (#252).** `exch`'s code is `EXCH d, [a]`; its `k`
//! is the data address in `a` (the structural check reads it from `a`'s
//! constant, in 1 ..= the frame). Its lemma's machine holds the data words
//! as the encoder holds a stack above a free base (`pisa_stack::Stack`,
//! #144): `a` is the stack register at offset 1, so its address is
//! base + 1 for a free word `base`; the words at base + 1 and base + 2 are
//! free and every other word above the base is 0; the absolute word 0 (the
//! frame, 0) is free. The premise ([`exch_range`]) is that the address,
//! base + 1, is one of [`EXCH_ADDRESSES`]: 1 ≤ base + 1 and base + 2 <
//! [`EXCH_MEM`], the lemma's memory size (so the word above the address
//! is in the memory too: code that changes it is refuted by the claim on
//! it, not by `TMem`). So base + j, for 1 ≤ j < 2^31, never wraps, no
//! word above the base is the absolute word 0, and distinct offsets are
//! distinct addresses. So the encoder's two maps hold distinct words and
//! the model is exact for every address in the range: the step reads the stack register only as an offset above the
//! base (`pisa_step::address`; `stack_use` lets it move only by `ADDI`),
//! and refuses an absolute address above the frame. The memory's size is
//! read only by the `TMem` check, which passes for the address word in
//! any memory that holds it. The claim: `d` holds the word at base + 1,
//! that word holds `d`'s, `a` is unchanged (offset 1), and every other
//! register and data word is unchanged. [`instance`] checks that the
//! instance's address `k` is one of [`EXCH_ADDRESSES`]; at base = `k` − 1 the lemma is
//! the claim at address `k` (the lemma before #252 was proved per address:
//! a memory of `k` + 1 words, words 0, 1 and `k` free); the renaming
//! argument then makes it the instance's (its address register is the
//! stack register, which the renaming maps to the instance's own).

use crate::backend_rules::words_of;
use crate::pisa_decode::{decode, width};
use crate::pisa_step::reads_free;
use crate::pisa_word::Free;
use crate::smtlib::{and, app, eq, lit};
use recant_backend::rules::{Inst, Meaning, Rule};
use std::ops::Range;

/// A field of a rule's code that holds its immediate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hole {
    /// The word's index in the code.
    pub word: usize,
    /// The field.
    pub field: &'static str,
    /// Its width in bits.
    pub width: u32,
}

/// The words of rule `r` with `c`'s registers and immediate `k`.
fn at(r: &Rule, c: &Inst, k: u32) -> Result<Vec<u32>, String> {
    words_of(r, &Inst { k, ..c.clone() })
}

/// The holes of rule `r`'s code with `c`'s registers (module doc), when
/// the rule is general; `None` when it keeps one lemma per `k`.
pub fn holes(r: &Rule, c: &Inst) -> Result<Option<Vec<Hole>>, String> {
    if !matches!(r.meaning, Meaning::Update(..) | Meaning::Shift(_)) {
        return Ok(None);
    }
    let (w0, w1) = (at(r, c, 0)?, at(r, c, 1)?);
    let mut out = Vec::new();
    for (j, (a, b)) in w0.iter().zip(&w1).enumerate() {
        let (a, b) = (decode(*a)?, decode(*b)?);
        for ((f, x), (_, y)) in a.fields.iter().zip(&b.fields) {
            if x == y {
                continue;
            }
            if !reads_free(a.name, f) {
                return Ok(None);
            }
            let width = width(a.name, f)?;
            out.push(Hole {
                word: j,
                field: f,
                width,
            });
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

/// The low `width` bits of `v`, extended to 32 bits: sign-extended when
/// `signed`.
fn extended(v: u32, width: u32, signed: bool) -> u32 {
    let low = v & ((1u64 << width) - 1) as u32;
    match signed {
        true => (((low << (32 - width)) as i32) >> (32 - width)) as u32,
        false => low,
    }
}

/// The lemma's premise on its free word `k` for `hole` (module doc): `k`
/// is its low bits extended.
pub fn range(k: &str, hole: &Hole, signed: bool) -> String {
    let ext = if signed { "sign_extend" } else { "zero_extend" };
    let (w, top) = (32 - hole.width, hole.width - 1);
    eq(&format!("((_ {ext} {w}) ((_ extract {top} 0) {k}))"), k)
}

/// The free field of `hole` in a lemma whose code starts at `base`: the
/// low bits of `k`, zero-extended.
pub fn free(base: u32, hole: &Hole, k: &str) -> Free {
    let (w, top) = (32 - hole.width, hole.width - 1);
    Free {
        at: base + hole.word as u32,
        field: hole.field,
        term: format!("((_ zero_extend {w}) ((_ extract {top} 0) {k}))"),
    }
}

/// The data memory's size in `exch`'s lemma (module doc).
pub const EXCH_MEM: u32 = 1 << 31;

/// The addresses of `exch`'s lemma (module doc): not 0, and the word above
/// is in the memory too.
pub const EXCH_ADDRESSES: Range<u32> = 1..EXCH_MEM - 1;

/// The premise of `exch`'s lemma on its free `base` (module doc): the
/// address word, base + 1, is one of [`EXCH_ADDRESSES`]. The lemma would
/// also prove under a weaker lower bound (a proof under a weaker premise
/// holds under this one); what keeps every real address in the range is
/// the instance check ([`instance`]), not the solver (#252 review).
pub fn exch_range(base: &str) -> String {
    let at = app("bvadd", &[base, &lit(32, 1)]);
    let (lo, hi) = (EXCH_ADDRESSES.start, EXCH_ADDRESSES.end);
    and(&[
        app("bvuge", &[&at, &lit(32, u64::from(lo))]),
        app("bvult", &[&at, &lit(32, u64::from(hi))]),
    ])
}

/// The instance whose lemma canonical instance `c` (immediate `k`) rests
/// on: for a general rule, `c` with `k` 0 after the check of its holes,
/// and for `exch`, after the check that its address `k` is in the
/// lemma's range (module doc); else `c` itself.
pub fn instance(r: &Rule, c: &Inst) -> Result<Inst, String> {
    if let Meaning::Exch = r.meaning {
        if !EXCH_ADDRESSES.contains(&c.k) {
            return Err(format!("exch at data address {}, out of the range", c.k));
        }
        return Ok(Inst { k: 0, ..c.clone() });
    }
    let Some(holes) = holes(r, c)? else {
        return Ok(c.clone());
    };
    filled(&at(r, c, 0)?, &at(r, c, c.k)?, &holes, c.k, r.signed())?;
    Ok(Inst { k: 0, ..c.clone() })
}

/// Check that `got` is `words` (a general rule's words at `k` = 0), word by
/// word, with the same instruction and every field equal but the holes,
/// and each hole holding bits whose extension is `k` (module doc).
pub fn filled(
    words: &[u32],
    got: &[u32],
    holes: &[Hole],
    k: u32,
    signed: bool,
) -> Result<(), String> {
    if words.len() != got.len() {
        return Err(format!(
            "{} words, not the rule's {}",
            got.len(),
            words.len()
        ));
    }
    for (j, (a, b)) in words.iter().zip(got).enumerate() {
        let (a, b) = (decode(*a)?, decode(*b)?);
        if a.name != b.name || a.fields.len() != b.fields.len() {
            return Err(format!(
                "word {j}: `{}`, not the rule's `{}`",
                b.name, a.name
            ));
        }
        for ((f, x), (_, y)) in a.fields.iter().zip(&b.fields) {
            let ok = match holes.iter().find(|h| h.word == j && h.field == *f) {
                Some(h) => extended(*y, h.width, signed) == k,
                None => x == y,
            };
            if !ok {
                return Err(format!(
                    "word {j}: `{}` field `{f}` is {y}, not the rule's for k = {k}",
                    a.name
                ));
            }
        }
    }
    Ok(())
}
