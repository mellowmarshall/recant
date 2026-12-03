//! Four-word `i128` values beside two-word `i64` values (#1011) in the
//! checker's independent reading, written apart from
//! `recant_lift::wide128_two`. The real program is `poly1305::limbs(v:
//! u128, top: u64) -> [u64; 5]`.
//!
//! On top of `crate::llvm_wide128`'s groups (and
//! `crate::llvm_wide128_shift`'s `lshr`):
//!
//! - a parameter `i128 noundef %v` of the `define` line is the four
//!   parameters `i32 noundef %v.w0` to `%v.w3`, least significant first,
//!   in its place ([`head`]): a [`Op::Param`] group, no line;
//! - `%v = trunc [nuw nsw] i128 %a to i64` is `%v.lo = freeze i32 %a.w0`
//!   and `%v.hi = freeze i32 %a.w1`, the two words of the `i64` value `%v`
//!   (`crate::llvm_two64`); the flags only add poison.
//!
//! The function is read at 64 bits on those lines, then each `i64` value
//! as two words (`crate::llvm_two64::expand_with`). Tried only when the
//! four-word reading alone refuses, or (#1017, [`or_slices`]) with slice
//! capacities on a 32-bit target when the plain reading refuses a
//! function with `i128` lines (`poly1305::mac` at its message's
//! capacity). `crate::lift_wide128_two` proves each group against its
//! wide reading.

use crate::llvm_ir::{Func, Gated};
use crate::llvm_wide128::{Group, Op, Word};

/// Read function `@symbol` of `gated` with four-word `i128` and two-word
/// `i64` values: the 32-bit function, or why the form does not hold.
pub fn read_gated(gated: &Gated<'_>, symbol: &str, slices: &[(&str, u32)]) -> Result<Func, String> {
    let f = crate::llvm_ir::read_at_gated(gated, symbol, slices, (true, true))?;
    crate::llvm_two64::expand_with(&f, true, true)
}

/// The reading with slice capacities `slices` (#1017): `read`, or, when it
/// refuses on a 32-bit target (where a slice's length is an `i32`, never a
/// two-word value) and the function holds an `i128` line, this reading
/// with the capacities, whose refusal then stands (`poly1305::mac` at its
/// message's capacity).
pub(crate) fn or_slices(
    read: Result<Func, String>,
    gated: &Gated<'_>,
    symbol: &str,
    slices: &[(&str, u32)],
) -> Result<Func, String> {
    match read {
        Err(e) if !slices.is_empty() && gated.target().bits() == 32 => {
            read_gated(gated, symbol, slices).map_err(|w| {
                match w.contains(&format!("{}no `i128` value", crate::llvm_wide128::REFUSED)) {
                    true => e,
                    false => w,
                }
            })
        }
        read => read,
    }
}

/// The group of `%v = trunc i128 %a to i64`.
pub(crate) fn trunc(v: String, a: String) -> Group {
    let words = [("lo", 0), ("hi", 1)]
        .map(|(h, k)| Word {
            name: format!("{v}.{h}"),
            from: format!("{a}.w{k}"),
            off: 0,
            c: 0,
        })
        .to_vec();
    Group {
        op: Op::Trunc,
        value: v,
        operand: a,
        words,
    }
}

/// The group of `%v = trunc i128 %a to i32`.
pub(crate) fn trunc32(v: String, a: String) -> Group {
    Group {
        op: Op::Trunc32,
        value: v.clone(),
        operand: a.clone(),
        words: vec![Word {
            name: v,
            from: format!("{a}.w0"),
            off: 0,
            c: 0,
        }],
    }
}

/// The 32-bit lines of a `trunc` group (a parameter's group has none).
pub(crate) fn lines(g: &Group) -> Vec<String> {
    match g.op {
        Op::Trunc | Op::Trunc32 => g
            .words
            .iter()
            .map(|w| format!("  %{} = freeze i32 %{}", w.name, w.from))
            .collect(),
        _ => Vec::new(),
    }
}

/// The `define` line `line` with each parameter `i128 noundef %v` as its
/// four words, and their groups; `None` when it has none.
pub(crate) fn head(line: &str) -> Option<(String, Vec<Group>)> {
    const WIDE: &str = "i128 noundef %";
    let (mut out, mut rest, mut groups) = (String::new(), line, Vec::new());
    while let Some(at) = rest.find(WIDE) {
        let tail = &rest[at + WIDE.len()..];
        let end = tail.find([',', ')']).unwrap_or(tail.len());
        let v = &tail[..end];
        let words: Vec<Word> = (0..4)
            .map(|j| Word {
                name: format!("{v}.w{j}"),
                from: String::new(),
                off: 0,
                c: 0,
            })
            .collect();
        let params: Vec<String> = words
            .iter()
            .map(|w| format!("i32 noundef %{}", w.name))
            .collect();
        out.push_str(&rest[..at]);
        out.push_str(&params.join(", "));
        groups.push(Group {
            op: Op::Param,
            value: v.to_string(),
            operand: String::new(),
            words,
        });
        rest = &tail[end..];
    }
    out.push_str(rest);
    (!groups.is_empty()).then_some((out, groups))
}

/// The body lines of function `@symbol` of `ir` after the inliner, each
/// `i128` line as its group's 32-bit lines, numbered from the `define`
/// line's next.
pub fn lowered(ir: &str, symbol: &str) -> Result<Vec<(usize, String)>, String> {
    let target = crate::llvm_ir::gate(ir)?.target();
    let text = crate::llvm_inline::inlined(ir, symbol)?;
    let numbered: Vec<(usize, String)> = (2..).zip(text.into_iter().skip(1)).collect();
    crate::llvm_wide128::lanes(&numbered, target).map(|(lines, _)| lines)
}
