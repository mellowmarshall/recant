//! `lshr i128 %a, K` by a constant `K` from 0 to 127 (#1011) in the
//! four-word reading (`crate::wide128`): the real program is
//! `poly1305::limbs`, whose limbs 2 to 4 are `(v >> 52)`, `(v >> 78)` and
//! `(v >> 104)` of its `u128` argument.
//!
//! With `K = 32q + r` (`r` from 0 to 31), word `j` of the result is bits
//! `32j + K` to `32j + K + 31` of `%a`: word `s = j + q` of `%a` shifted
//! right by `r`, with the low `r` bits of word `s + 1` above it. Each word
//! `%v.wj` is one of four line shapes, by `s` and `r`:
//!
//! ```text
//! s > 3:          %v.wj = and i32 %a.w3, 0
//! r = 0:          %v.wj = freeze i32 %a.ws
//! s = 3, r > 0:   %v.wj = lshr i32 %a.w3, r
//! s < 3, r > 0:   %v.wj.t1 = lshr i32 %a.ws, r
//!                 %v.wj.t2 = shl i32 %a.w(s+1), 32 - r
//!                 %v.wj = or i32 %v.wj.t1, %v.wj.t2
//! ```
//!
//! recant-smt writes the same lines apart (`llvm_wide128_shift`) and
//! proves them against the 128-bit `lshr` (`lift_wide128_shift`).

use crate::wide128::word;

/// The 32-bit lines of `%v = lshr i128 %a, k` (`k < 128`), in word order.
pub(crate) fn lshr(v: &str, a: &str, k: u32) -> Vec<String> {
    let (q, r) = (k / 32, k % 32);
    let mut out = Vec::new();
    for j in 0..4 {
        let (s, to) = (j + q, word(v, j));
        match (s, r) {
            (4.., _) => out.push(format!("  %{to} = and i32 %{}, 0", word(a, 3))),
            (_, 0) => out.push(format!("  %{to} = freeze i32 %{}", word(a, s))),
            (3, _) => out.push(format!("  %{to} = lshr i32 %{}, {r}", word(a, 3))),
            _ => {
                out.push(format!("  %{to}.t1 = lshr i32 %{}, {r}", word(a, s)));
                out.push(format!(
                    "  %{to}.t2 = shl i32 %{}, {}",
                    word(a, s + 1),
                    32 - r
                ));
                out.push(format!("  %{to} = or i32 %{to}.t1, %{to}.t2"));
            }
        }
    }
    out
}

/// The 32-bit lines of `%v = ashr i128 %a, k` (`k < 128`), in word order.
pub(crate) fn ashr(v: &str, a: &str, k: u32) -> Vec<String> {
    let (q, r) = (k / 32, k % 32);
    let mut out = Vec::new();
    for j in 0..4 {
        let (s, to) = (j + q, word(v, j));
        match (s, r) {
            (4.., _) => out.push(format!("  %{to} = ashr i32 %{}, 31", word(a, 3))),
            (_, 0) => out.push(format!("  %{to} = freeze i32 %{}", word(a, s))),
            (3, _) => out.push(format!("  %{to} = ashr i32 %{}, {r}", word(a, 3))),
            _ => {
                out.push(format!("  %{to}.t1 = lshr i32 %{}, {r}", word(a, s)));
                out.push(format!(
                    "  %{to}.t2 = shl i32 %{}, {}",
                    word(a, s + 1),
                    32 - r
                ));
                out.push(format!("  %{to} = or i32 %{to}.t1, %{to}.t2"));
            }
        }
    }
    out
}
