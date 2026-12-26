//! Shared memory/golden-table helpers for C99 array, struct, and table pointer
//! tests (`tests/clang_c99_{arrays,structs,tables}.rs`).

use super::clang_golden::{GoldenRow, wrapped_start_and_expect};
use recant_lift::Lifted;
use recant_lift::clang_golden::InputRow;
#[cfg(feature = "opt-in")]
use recant_lift::clang_golden::{exec_harness, parse_hex_words};
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
#[cfg(feature = "opt-in")]
use std::path::Path;

pub fn mask(v: u32, w: u32) -> u32 {
    if w >= 32 { v } else { v & ((1 << w) - 1) }
}

/// Run lifted pointer/memory kernel `l` forward and backward in
/// `recant_mir::interp`, verifying scalar outputs, updated memory words, and
/// exact start restoration.
pub fn check_mem(l: &Lifted, name: &str, args: &[u32], mem: &[u32], rets: &[u32], stored: &[u32]) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    let c = recant_mir::wf::check(&w.module).expect("checked wrapped module");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{name}: park flags");
    let (start, expect) = wrapped_start_and_expect(l, name, args, mem, rets, stored);
    let end = run(&c, Dir::Forward, FUEL, 1 << 20, &start)
        .unwrap_or_else(|s| panic!("{name}: forward stopped: {s}"));
    assert_eq!(end, expect, "{name}: forward end");
    let back = run(&c, Dir::Backward, FUEL, 1 << 20, &end)
        .unwrap_or_else(|s| panic!("{name}: backward stopped: {s}"));
    assert_eq!(back, start, "{name}: backward restores input + memory");
}

/// Assert authoritative `*_inputs.tsv` rows match the input columns of `*_golden.tsv`.
pub fn assert_inputs_match_golden(inputs: &[InputRow], golden: &[GoldenRow]) {
    assert_eq!(golden.len(), inputs.len(), "golden/inputs row count");
    for (idx, (inp, row)) in inputs.iter().zip(golden).enumerate() {
        assert_eq!(
            (&row.0, &row.1, &row.2),
            (&inp.name, &inp.args, &inp.mem),
            "golden row {idx} inputs drifted from authoritative *_inputs.tsv"
        );
    }
}

/// Run the compiled C99 native reference binary on every authoritative `InputRow`
/// via the single-source [`exec_harness`] runner.
#[cfg(feature = "opt-in")]
pub fn run_reference(exe: &Path, rows: &[InputRow], width: usize) -> Vec<(Vec<u32>, Vec<u32>)> {
    exec_harness(exe, rows, width)
        .expect("reference exe")
        .into_iter()
        .map(|(r, s)| {
            (
                parse_hex_words(&r).expect("rets hex"),
                parse_hex_words(&s).expect("stored hex"),
            )
        })
        .collect()
}
