//! `lshr i128 %a, K` by a constant `K` from 0 to 127 (#1011) in the
//! checker's four-word reading (`crate::llvm_wide128`), written apart from
//! `recant_lift::wide128_shift`. The real program is `poly1305::limbs`
//! (`v >> 52`, `v >> 78`, `v >> 104`).
//!
//! With `K = 32q + r`, `r < 32`, word `j` of the result is word `s = j +
//! q` of `%a` shifted right by `r`, the low `r` bits of word `s + 1` above
//! it: a [`Word`] with `from` the word `s`, `off` the shift `r` and `c`
//! the shift left `32 - r` of word `s + 1` (0 when `r` is 0 or `s` is 3).
//! A word past `%a`'s top (`s > 3`) is 0: `from` word 3, `off` 32. Its
//! lines, by those fields:
//!
//! - `off` 32 (and `c` 0): `%v.wj = and i32 %a.w3, 0`;
//! - `off` 0, `c` 0: `%v.wj = freeze i32 %from`;
//! - `c` 0: `%v.wj = lshr i32 %from, off`;
//! - else `%v.wj.t1 = lshr i32 %from, off`, `%v.wj.t2 = shl i32 %next,
//!   c`, `%v.wj = or i32 %v.wj.t1, %v.wj.t2`, `%next` the word after
//!   `from`.
//!
//! `crate::lift_wide128_shift` proves the group's words are the 128-bit
//! `lshr`'s.

use crate::llvm_wide128::{Group, Op, Word};

/// The group of `%v = lshr i128 %a, k`, or `None` for `k` of 128 or more.
pub(crate) fn group(v: String, a: String, k: u32) -> Option<Group> {
    if k >= 128 {
        return None;
    }
    let (q, r) = (k / 32, k % 32);
    let words = (0..4u32)
        .map(|j| {
            let s = j + q;
            let (from, off, c) = match s {
                4.. => (3, 32, 0),
                3 => (3, r, 0),
                _ if r == 0 => (s, 0, 0),
                _ => (s, r, 32 - r),
            };
            Word {
                name: format!("{v}.w{j}"),
                from: format!("{a}.w{from}"),
                off,
                c,
            }
        })
        .collect();
    Some(Group {
        op: Op::Lshr(k),
        value: v,
        operand: a,
        words,
    })
}

/// The word of `%a` after word `from` (`%a.wK` to `%a.wK+1`).
pub(crate) fn next(a: &str, from: &str) -> Option<String> {
    let k = from
        .strip_prefix(a)?
        .strip_prefix(".w")?
        .parse::<u32>()
        .ok()?;
    Some(format!("{a}.w{}", k + 1))
}

/// The 32-bit lines of the `lshr` group `g`.
pub(crate) fn lines(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    for w in &g.words {
        let (n, from) = (&w.name, &w.from);
        match (w.off, w.c) {
            (32, 0) => out.push(format!("  %{n} = and i32 %{from}, 0")),
            (0, 0) => out.push(format!("  %{n} = freeze i32 %{from}")),
            (off, 0) => out.push(format!("  %{n} = lshr i32 %{from}, {off}")),
            (off, c) => {
                let up = next(&g.operand, from).unwrap_or_default();
                out.push(format!("  %{n}.t1 = lshr i32 %{from}, {off}"));
                out.push(format!("  %{n}.t2 = shl i32 %{up}, {c}"));
                out.push(format!("  %{n} = or i32 %{n}.t1, %{n}.t2"));
            }
        }
    }
    out
}

/// The group of `%v = ashr i128 %a, k`, or `None` for `k` of 128 or more.
pub(crate) fn ashr_group(v: String, a: String, k: u32) -> Option<Group> {
    if k >= 128 {
        return None;
    }
    let (q, r) = (k / 32, k % 32);
    let words = (0..4u32)
        .map(|j| {
            let s = j + q;
            let (from, off, c) = match s {
                4.. => (3, 32, 0),
                3 => (3, r, 0),
                _ if r == 0 => (s, 0, 0),
                _ => (s, r, 32 - r),
            };
            Word {
                name: format!("{v}.w{j}"),
                from: format!("{a}.w{from}"),
                off,
                c,
            }
        })
        .collect();
    Some(Group {
        op: Op::Ashr(k),
        value: v,
        operand: a,
        words,
    })
}

/// The 32-bit lines of the `ashr` group `g`.
pub(crate) fn ashr_lines(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    for w in &g.words {
        let (n, from) = (&w.name, &w.from);
        match (w.off, w.c) {
            (32, 0) => out.push(format!("  %{n} = ashr i32 %{from}, 31")),
            (0, 0) => out.push(format!("  %{n} = freeze i32 %{from}")),
            (off, 0) => out.push(format!("  %{n} = ashr i32 %{from}, {off}")),
            (off, c) => {
                let up = next(&g.operand, from).unwrap_or_default();
                out.push(format!("  %{n}.t1 = lshr i32 %{from}, {off}"));
                out.push(format!("  %{n}.t2 = shl i32 %{up}, {c}"));
                out.push(format!("  %{n} = or i32 %{n}.t1, %{n}.t2"));
            }
        }
    }
    out
}
