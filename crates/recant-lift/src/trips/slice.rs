//! The trip rule's fourth form (#749): **a loop over a slice**, the loop
//! of a `for b in data` over a read-only slice placed with a capacity
//! (`crate::slice`; `crc32::checksum`'s `bb8.i`). A counter from 0 by 1
//! (`super::Counter`), whose next value the branch compares (`icmp eq`,
//! the loop leaves when it is true) with the slice's length parameter
//! `len`. Pass `p` (from 1) ends with the counter's next value `p`, so the
//! loop leaves at pass `len`: at most `cap` passes, the capacity the
//! slice is placed with (`len <= cap` is the slice's precondition), when
//! `len` is not 0. From `len = 0` it never leaves (the counter meets 0
//! again only after 2^w passes).
//!
//! **That `len` is not 0** comes from the path's facts: the path took the
//! false arm of `icmp eq len, 0` (rustc's guard before the loop, `%0`).
//! The rule takes no other shape: a counter that starts at another
//! constant or steps by another, or a length with no such fact.

use super::odd::{def, is_zero};
use super::{Counter, Form};
use crate::llvm::Function;

/// The count and the form of the loop whose exit compares the next value
/// of counter `k` with `len`, under the header's `facts`; `None` when
/// `len` is no slice's length (another rule's reason then), else each
/// part that is not the form.
pub(super) fn count(
    f: &Function,
    facts: &[(String, bool)],
    k: &Counter,
    len: &str,
) -> Option<Result<(u64, Form), String>> {
    let s = f.slices.iter().find(|s| s.len == len)?;
    if (k.start, k.step) != (0, 1) {
        return Some(Err(format!("`%{}` is no counter from 0 by 1", k.phi)));
    }
    let fact = facts
        .iter()
        .find(|(c, taken)| !taken && is_zero(def(f, c)) == Some(len));
    let Some((c, _)) = fact else {
        return Some(Err(format!(
            "the slice length `%{len}` is not known to be not 0"
        )));
    };
    let form = Form::SliceLen {
        phi: k.phi.to_string(),
        len: len.to_string(),
        cap: s.capacity,
        nonzero: format!("`%{len}` (`%{c}` is false)"),
    };
    Some(Ok((u64::from(s.capacity), form)))
}
