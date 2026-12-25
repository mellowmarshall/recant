//! Four-word `i128` values beside two-word `i64` values (#1011): the
//! reading of `poly1305::limbs(v: u128, top: u64) -> [u64; 5]`, which cuts
//! its `i128` argument into `i64` limbs.
//!
//! **The form.** The four-word lines of `crate::wide128` (with
//! `crate::wide128_shift`'s `lshr i128` by a constant), and:
//!
//! - a parameter `i128 noundef %v`: the four parameters `%v.w0` to
//!   `%v.w3`, in that order (RV32IM passes an `i128` argument as four
//!   words, least significant first);
//! - `%v = trunc [nuw nsw] i128 %a to i64`: `%v.lo = freeze i32 %a.w0` and
//!   `%v.hi = freeze i32 %a.w1`, the two words of the `i64` value `%v`
//!   (`crate::two64`). The flags only add poison.
//!
//! The `i64` values are then read as two words (`crate::two64`), its check
//! too. recant-smt reads the form again on its own (`llvm_wide128_two`)
//! and proves each line's words against its wide reading.
//!
//! **Where it applies.** When the four-word reading alone refuses the
//! function (`crate::wide128::read_gated`); a refusal of this reading
//! leaves the first refusal as it was. With slice capacities on a 32-bit
//! target (#1017, [`or_slices`]), when the plain reading refuses a
//! function with `i128` lines: `poly1305::mac` at its message's capacity.
//! There `crate::two64::check_with` takes the slice's run-time loads of
//! 32 bits or fewer, and `i64` phis (`crate::two64_phi`) and `zext i8`
//! are read.

use crate::error::Error;
use crate::llvm::Function;
use crate::parse_mode::{Mode, Resolved};
use crate::wide128::word;

/// Read function `name` of the gated IR `gated` with four-word `i128` and
/// two-word `i64` values: the reading, or why the form does not hold.
pub(crate) fn read_gated(
    gated: &crate::Gated<'_>,
    res: &Resolved<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Function, Error> {
    let f = crate::parse::read_resolved(gated, res, name, slices, Mode::WideTwo)?;
    crate::two64::check_with(&f, !slices.is_empty())?;
    Ok(f)
}

/// The plain reading `read` of function `name` with slice capacities
/// `slices` (#1017), or when it refuses and the function holds `i128`
/// lines, this reading with the capacities (`poly1305::mac` at its
/// message's capacity): its refusal then stands for the function. Only on
/// a 32-bit target, where a slice's length is an `i32`: on x86-64 it is an
/// `i64` that the slice reading bounds below `2^32` (`crate::slice`), no
/// two-word value.
pub(crate) fn or_slices(
    read: Result<Function, Error>,
    gated: &crate::Gated<'_>,
    res: &Resolved<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Function, Error> {
    let Err(e) = read else {
        return read;
    };
    if slices.is_empty() || gated.target().index_bits() != 32 {
        return Err(e);
    }
    read_gated(gated, res, name, slices).map_err(|w| {
        match w.to_string().contains(crate::wide128::NONE) {
            true => e,
            false => w,
        }
    })
}

/// The two 32-bit lines of `%v = trunc i128 %a to i64`.
pub(crate) fn trunc(v: &str, a: &str) -> Vec<String> {
    vec![
        format!("  %{v}.lo = freeze i32 %{}", word(a, 0)),
        format!("  %{v}.hi = freeze i32 %{}", word(a, 1)),
    ]
}

/// A parameter `i128 noundef %v` as its four words, or `None` for any
/// other parameter.
pub(crate) fn param(p: &str) -> Option<Vec<(String, u32)>> {
    let toks: Vec<&str> = p.split_whitespace().collect();
    let ["i128", "noundef", n] = toks[..] else {
        return None;
    };
    let n = n.strip_prefix('%')?.trim_matches('"');
    Some((0..4).map(|j| (word(n, j), 32)).collect())
}

/// The body lines of function `symbol` of `ir` after the passes up to the
/// four-word reading's (`crate::inlined`, then each `i128` line as its
/// 32-bit lines), numbered from the `define` line's next; `Err` at the line
/// refused.
pub fn lowered(ir: &str, symbol: &str) -> Result<Vec<(usize, String)>, (usize, String)> {
    let target = crate::gate_text::gate(ir)?.target();
    let lines = crate::inlined(ir, symbol)?;
    let numbered: Vec<(usize, String)> = (2..).zip(lines[1..].iter().cloned()).collect();
    crate::wide128::lanes(&numbered, target)
}
