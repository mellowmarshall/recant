//! The rows of the C99 native golden TSVs (`tests/data/clang_c99/*_golden.tsv`,
//! [`crate::clang_golden_suites`]) and the wrapped start and expected end
//! stores of a lifted memory kernel on one row. One source for the C99 parity
//! tests (`tests/support/clang_c99_golden.rs`) and recant-cli's differential
//! η report (`recant_cli::diff_eta`, #53).

use crate::clang_golden::parse_hex_words;
use crate::divide_bound::mask as width_mask;
use crate::{Contract, Lifted};

/// One golden row: kernel name, scalar arguments, memory words, scalar
/// returns, stored words.
pub type GoldenRow = (String, Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

/// The rows of a 5-column golden TSV (`#` lines and blank lines left out).
pub fn parse_golden(tsv: &str) -> Result<Vec<GoldenRow>, String> {
    let mut out = Vec::new();
    for line in tsv
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let mut p = line.split('\t');
        let mut next = |what: &str| p.next().ok_or(format!("`{line}`: no {what} column"));
        let name = next("name")?.to_string();
        let words = |s: &str| parse_hex_words(s).map_err(|e| format!("`{line}`: {e}"));
        out.push((
            name,
            words(next("args")?)?,
            words(next("mem")?)?,
            words(next("rets")?)?,
            words(next("stored")?)?,
        ));
    }
    Ok(out)
}

/// The `(start, expect)` store of scalar lifted function `l` on `args`
/// with the native result `want`: the expected end holds `want` (cut to
/// the result's width) in the output and every other variable as the
/// contract says (copy: as at the start; consume: 0). Refused: a function
/// with data memory, more than one result, or another argument count.
pub fn scalar_start_and_expect(
    l: &Lifted,
    name: &str,
    args: &[u32],
    want: u32,
) -> Result<(Vec<u32>, Vec<u32>), String> {
    if l.memory.is_some() || l.outputs.len() != 1 || args.len() != l.inputs.len() {
        return Err(format!(
            "{name}: not a scalar function of {} arguments with one result",
            args.len()
        ));
    }
    let start = l.store(args);
    let mut expect = match l.contract {
        Contract::Copy => start.clone(),
        Contract::Consume => vec![0; start.len()],
    };
    expect[l.outputs[0]] = want & width_mask(l.out_widths[0]) as u32;
    Ok((start, expect))
}

/// The wrapped `(start, expect)` store and memory of lifted kernel `l` on
/// `(args, mem, rets, stored)`. Refused: a kernel with no data memory, a
/// memory of another size, a stored word wider than its field, and a count
/// of stored words or scalar returns other than the lift's.
pub fn wrapped_start_and_expect(
    l: &Lifted,
    name: &str,
    args: &[u32],
    mem: &[u32],
    rets: &[u32],
    stored: &[u32],
) -> Result<(Vec<u32>, Vec<u32>), String> {
    let w = l
        .memory
        .as_ref()
        .ok_or(format!("{name}: expected wrapped data memory"))?;
    if mem.len() as u32 != w.msize() {
        return Err(format!(
            "{name}: msize {} for {} words",
            w.msize(),
            mem.len()
        ));
    }
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let vars = w.module.vars.len();
    let mut expect = match l.contract {
        Contract::Copy => {
            let mut e = start.clone();
            for (word, x) in w.memory.words.iter().zip(&w.inputs) {
                e[*x] = mem[w.memory.address(word) as usize];
            }
            e
        }
        Contract::Consume => {
            let mut e = vec![0; vars];
            e.extend_from_slice(mem);
            e
        }
    };
    let mut k = 0;
    for word in w.memory.words.iter().filter(|word| word.stored) {
        let v = *stored
            .get(k)
            .ok_or(format!("{name}: stored count {} too short", stored.len()))?;
        if v != v & width_mask(word.width) as u32 {
            return Err(format!(
                "{name}: stored word {k} outside {}-bit width",
                word.width
            ));
        }
        expect[vars + w.memory.address(word) as usize] = v;
        k += 1;
    }
    if k != stored.len() {
        return Err(format!("{name}: stored count {} for {k}", stored.len()));
    }
    if l.outputs.len() - stored.len() != rets.len() {
        return Err(format!("{name}: scalar return count {}", rets.len()));
    }
    for (j, r) in rets.iter().enumerate() {
        expect[l.outputs[j]] = *r & (width_mask(l.out_widths[j]) as u32);
    }
    Ok((start, expect))
}
