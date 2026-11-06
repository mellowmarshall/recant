//! One lemma per rule, not one per immediate (#237). A rule whose meaning
//! takes its immediate `k` as a word (`Meaning::Update`) and whose code
//! puts `k` only in fields the encoder reads as a word (an `XORI` or
//! `ADDI` immediate, `pisa_step::reads_free`) is **general**: its lemma
//! ([`crate::backend_rules::lemma`]) is proved once, with `k` a free word.
//! Every other rule (the shifts and rotations, whose `sh` field the
//! encoder reads as a number; `exch`, whose `k` is a data address and not
//! in its code) keeps one lemma per `k`. This module is trusted code,
//! pinned by the `structural` tests and their mutants; it uses no solver.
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
//! claim is the rule's meaning of `K` (the meaning function applied to `K`
//! as a word). So the lemma, proved, says: for every `K` in the range, the
//! words with each hole holding the low bits of `K` do the meaning of `K`.
//! [`instance`] checks, for an instance with immediate `k`, that `c`'s
//! words at `k` are the words at 0, word by word, with the same
//! instruction and every field equal but the holes, and each hole holds
//! bits whose extension is `k` (so `k` is in the range and the hole holds
//! its low bits). The encoder decodes each word by its fields, so `c`'s
//! words at `k` run as the lemma's words with `K` = `k`. And the meaning
//! function is applied to an R-MIR expression: the literal `k` in the
//! structural check, the free word `K` in the lemma, whose value is `k`.
//! So the lemma at `K` = `k` is `c`'s lemma at `k`; the renaming argument
//! then makes it the instance's.

use crate::backend_rules::words_of;
use crate::pisa_decode::{decode, width};
use crate::pisa_step::reads_free;
use crate::pisa_word::Free;
use crate::smtlib::eq;
use recant_backend::rules::{Inst, Meaning, Rule};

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
    if !matches!(r.meaning, Meaning::Update(..)) {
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

/// The instance whose lemma canonical instance `c` (immediate `k`) rests
/// on: for a general rule, `c` with `k` 0 after the check of its holes
/// (module doc); else `c` itself.
pub fn instance(r: &Rule, c: &Inst) -> Result<Inst, String> {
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
