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

/// The verified entry contract of lifted function `l`: its lifted
/// contract (`Wrapped::contract`, else `Lifted::contract`), with each
/// slice length `len` held below `P = (capacity + 1).next_power_of_two()`
/// (the bits `!(P - 1)` are 0). The lift's precondition `len <= capacity`
/// implies it. A slice length that names no variable, or more than one,
/// or a capacity with no such `P`, is an internal error.
pub(crate) fn entry_contract(l: &recant_lift::Lifted) -> Result<Vec<u32>, Exit> {
    let (mut k, vars) = match &l.memory {
        Some(w) => (w.contract(l), &w.module.vars),
        None => (l.contract(), &l.module.vars),
    };
    for s in &l.slices {
        let internal = |why: &str| fail(Exit::Internal, format!("slice `{}`: {why}", s.len));
        let tail = format!("_{}", recant_lift::walk::ident(&s.len));
        let is_len = |v: &String| {
            v.strip_prefix("in")
                .and_then(|r| r.strip_suffix(tail.as_str()))
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        };
        let mut hits = vars.iter().enumerate().filter(|(_, v)| is_len(v));
        let (Some((i, _)), None) = (hits.next(), hits.next()) else {
            return Err(internal("not exactly one length variable"));
        };
        let p = s
            .capacity
            .checked_add(1)
            .and_then(u32::checked_next_power_of_two)
            .ok_or_else(|| internal("capacity has no power-of-two bound"))?;
        let word = k.get_mut(i).ok_or_else(|| internal("no contract word"))?;
        *word |= !(p - 1);
    }
    Ok(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze_lifted::LiftedSession;
    use crate::args::{Engine, RunOpts};

    const KERNELS32: &str = include_str!("../../recant-lift-kernels/ir32/kernels.ll");
    const CRC32: &str = "_RNvNtCs9CuNn8IFgV9_7kernels5crc328checksum";

    fn crc32(cap: u32) -> recant_lift::Lifted {
        recant_lift::lift_with(KERNELS32, CRC32, &[("data.0", cap)]).expect("crc32 lifts")
    }

    #[test]
    fn crc32_entry_contract_bounds_its_length_and_zeroes_the_rest() {
        let l = crc32(43);
        let k = entry_contract(&l).expect("a contract");
        let w = l.memory.as_ref().expect("wrapped");
        assert_eq!(k.len(), w.module.vars.len());
        assert_eq!(w.module.vars[0], "in0_data_1");
        assert_eq!(k[0], !63, "length below 64");
        assert!(k[1..].iter().all(|&m| m == u32::MAX), "{k:x?}");
        // the lifted contract, with only the length's word added
        assert_eq!(w.contract(&l)[1..], k[1..]);
        // cap 63 still fits below 64; cap 64 needs 128
        assert_eq!(entry_contract(&crc32(63)).expect("a contract")[0], !63);
        assert_eq!(entry_contract(&crc32(64)).expect("a contract")[0], !127);
    }

    #[test]
    fn a_slice_length_with_no_single_variable_is_refused() {
        let mut l = crc32(43);
        l.slices[0].len = "nope".into();
        assert_eq!(entry_contract(&l), Err(Exit::Internal));
        let mut l = crc32(43);
        l.slices.push(l.slices[0].clone());
        l.slices[1].capacity = u32::MAX;
        assert_eq!(entry_contract(&l), Err(Exit::Internal));
    }

    #[test]
    fn a_start_store_that_breaks_the_contract_is_refused() {
        let l = crc32(43);
        let k = entry_contract(&l).expect("a contract");
        let mut s = LiftedSession::new("k.ll", KERNELS32, CRC32, &l, false, k).expect("a session");
        let run = |len: u32| RunOpts {
            store: Some([vec![len], vec![0x61; 43]].concat()),
            backward: false,
            engine: Engine::Mir,
            fuel: 1_000_000,
            budget: 1_000_000,
            steps: 50_000_000,
        };
        let (an, _) = s.run(&run(43)).expect("43 meets the contract");
        assert!(an.profile.pisa.finished());
        assert_eq!(s.run(&run(64)).err(), Some(Exit::Internal));
    }

    #[test]
    fn a_contract_for_another_program_is_refused() {
        let l = crc32(43);
        let k = entry_contract(&l).expect("a contract");
        let new =
            |opt: bool, k: Vec<u32>| LiftedSession::new("k.ll", KERNELS32, CRC32, &l, opt, k).err();
        assert_eq!(new(true, k.clone()), Some(Exit::Internal), "with --opt");
        let short = k[..k.len() - 1].to_vec();
        assert_eq!(new(false, short), Some(Exit::Internal), "too short");
        assert_eq!(
            new(false, [k.clone(), vec![0]].concat()),
            Some(Exit::Internal)
        );
        assert_eq!(new(false, k), None);
        assert_eq!(new(false, Vec::new()), None);
    }
}
