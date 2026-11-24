//! Lifted-function `--store` input decoding and initial flat-store construction
//! shared by [`crate::profile`], [`crate::profile_cmos`], and [`crate::scorecard`].

use crate::args::HINT;
use crate::exit::Exit;
use crate::stages::fail;

/// Decoded `--store` inputs for a lifted function: the masked integer argument
/// words and, for memory-backed functions when the caller also supplied
/// parameter array words, the masked array words in
/// `w.memory.arrays.iter().filter(|a| a.init.is_none())` order.
pub(crate) struct DecodedLiftedStore {
    /// Masked integer argument words (`l.inputs[..n_int]`).
    pub int_args: Vec<u32>,
    /// Masked parameter-array words; empty when there are no parameter arrays
    /// or when the caller omitted array words (implicit all-zero memory).
    pub param_words: Vec<u32>,
}

/// Decode and mask `--store` inputs for lifted function `func`.
///
/// Single source of truth shared by [`lifted_store`] and
/// [`crate::profile_cmos`]: scalar-only functions take `l.inputs.len()` words;
/// memory-backed functions take `n_int` integer words (omitted parameter array
/// words default to zero) or `n_int + n_param` words.
///
/// Each array word is cut to the width of its own field: a mixed-width
/// struct (`&mut PidQ15`) has one word per accessed field, at slot
/// `offset / unit` (`unit`: the array's narrowest access, `Array::width`),
/// cut to that field's `Word::width` (an `i64` is two 32-bit words). A
/// slot no access touches keeps the `Array::width` cut; the program never
/// reads it.
pub(crate) fn decode_lifted_store(
    l: &recant_lift::Lifted,
    func: &str,
    given: Option<&[u32]>,
) -> Result<DecodedLiftedStore, Exit> {
    let Some(w) = &l.memory else {
        let raw = given.map_or_else(|| vec![0; l.inputs.len()], <[u32]>::to_vec);
        if raw.len() != l.inputs.len() {
            return Err(fail(
                Exit::Usage,
                format!(
                    "--store has {} words; {func} takes {} arguments {HINT}",
                    raw.len(),
                    l.inputs.len()
                ),
            ));
        }
        let int_args = raw
            .iter()
            .zip(&l.inputs)
            .map(|(a, width)| a & recant_lift::ops::mask(*width))
            .collect();
        return Ok(DecodedLiftedStore {
            int_args,
            param_words: Vec::new(),
        });
    };
    let n_int = l.inputs.len() - w.inputs.len();
    let n_param: usize = w
        .memory
        .arrays
        .iter()
        .filter(|a| a.init.is_none())
        .map(|a| a.len() as usize)
        .sum();
    let (raw_int, arr_words) = match given {
        None => (vec![0; n_int], None),
        Some(s) if s.len() == n_int => (s.to_vec(), None),
        Some(s) if s.len() == n_int + n_param => (s[..n_int].to_vec(), Some(&s[n_int..])),
        Some(s) => {
            let expected = if n_param == 0 {
                format!("{n_int} arguments")
            } else {
                format!(
                    "{n_int} integer arguments (or {} with {n_param} array words)",
                    n_int + n_param
                )
            };
            return Err(fail(
                Exit::Usage,
                format!(
                    "--store has {} words; {func} takes {expected} {HINT}",
                    s.len()
                ),
            ));
        }
    };
    let int_args = raw_int
        .iter()
        .zip(&l.inputs[..n_int])
        .map(|(a, width)| a & recant_lift::ops::mask(*width))
        .collect();
    let mut param_words = Vec::new();
    if let Some(ws) = arr_words {
        param_words.reserve(n_param);
        let mut cursor = 0usize;
        let params = w.memory.arrays.iter().enumerate();
        for (a_idx, a) in params.filter(|(_, a)| a.init.is_none()) {
            for k in 0..a.len() {
                let word = w
                    .memory
                    .words
                    .iter()
                    .find(|word| word.array == a_idx && word.index == k);
                let width = match word {
                    Some(word) if word.width > 32 => {
                        return Err(fail(
                            Exit::Internal,
                            format!(
                                "{func}: word width {} > 32 in parameter array `{}`",
                                word.width, a.param
                            ),
                        ));
                    }
                    Some(word) => word.width,
                    None => a.width,
                };
                param_words.push(ws[cursor] & recant_lift::ops::mask(width));
                cursor += 1;
            }
        }
    }
    Ok(DecodedLiftedStore {
        int_args,
        param_words,
    })
}

/// Number of non-memory return words of lifted function `l`.
pub(crate) fn lifted_return_words(l: &recant_lift::Lifted) -> usize {
    let mem_outputs = l.memory.as_ref().map_or(0, |w| w.outputs.len());
    l.out_widths.len().saturating_sub(mem_outputs)
}

/// Build the initial flat store (variables, plus data memory for wrapped
/// functions) for lifted function `func`.
pub(crate) fn lifted_store(
    l: &recant_lift::Lifted,
    func: &str,
    given: Option<&[u32]>,
) -> Result<Vec<u32>, Exit> {
    let decoded = decode_lifted_store(l, func, given)?;
    let Some(w) = &l.memory else {
        return Ok(l.store(&decoded.int_args));
    };
    let mut store = w.store(l, &decoded.int_args);
    let mut mem = vec![0u32; w.msize() as usize];
    if !decoded.param_words.is_empty() {
        let mut cursor = 0usize;
        for a in w.memory.arrays.iter().filter(|a| a.init.is_none()) {
            for k in 0..a.len() {
                mem[(a.base + k) as usize] = decoded.param_words[cursor];
                cursor += 1;
            }
        }
    }
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    store.extend(mem);
    Ok(store)
}
