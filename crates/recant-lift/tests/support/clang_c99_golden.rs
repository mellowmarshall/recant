//! The C99 golden-table parser and wrapped expected-store builder
//! (`recant_lift::clang_golden_rows`, the one source), panicking on a bad
//! row, shared by `crates/recant-lift/tests/support/clang_c99_mem.rs` and the
//! C99 parity tests.

use recant_lift::Lifted;
use recant_lift::clang_golden_rows as rows;

pub type GoldenRow = rows::GoldenRow;

pub fn parse_golden(tsv: &str) -> Vec<GoldenRow> {
    rows::parse_golden(tsv).unwrap_or_else(|e| panic!("{e}"))
}

/// The wrapped `(start, expect)` store+memory vectors for lifted kernel
/// `l` on `(args, mem, rets, stored)`.
pub fn wrapped_start_and_expect(
    l: &Lifted,
    name: &str,
    args: &[u32],
    mem: &[u32],
    rets: &[u32],
    stored: &[u32],
) -> (Vec<u32>, Vec<u32>) {
    rows::wrapped_start_and_expect(l, name, args, mem, rets, stored)
        .unwrap_or_else(|e| panic!("{e}"))
}
