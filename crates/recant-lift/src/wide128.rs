//! Four-word `i128` values (#964): a function may hold `i128` values,
//! each as four 32-bit words, least significant first.
//!
//! **The form.** The real program is `poly1305::clamp_r`, whose RV32IM IR
//! at `opt-level=1` is `u128::from_le_bytes(*r) & C` stored into its
//! return slot: an `i128` value is the result of `load i128, ptr %p` or of
//! `and i128 %a, C` (`C` a constant), read only by that `and` and by
//! `store i128 %v, ptr %p`. #1011 adds `poly1305::limbs`' lines: an
//! `lshr i128` by a constant (`crate::wide128_shift`), and, beside two-word
//! `i64` values, a `trunc` to `i64` and an `i128 noundef` parameter
//! (`crate::wide128_two`). #1017 adds `poly1305::mac`'s tag: a `zext` of
//! an `i64`, a `shl` by a constant, an `or` and an `add` of two values
//! (`crate::wide128_arith`, read after the local arrays' pass). These are
//! the `i128` productions of the gate (`crate::gate_wide128`); every other
//! `i128` line (a shift by a value or by 128 or more, `ashr`, `sub`,
//! `mul`, an `add` with flags, another cast, an `icmp`, a `phi`, a return)
//! is refused there by name.
//!
//! **The reading.** Each `i128` value `%v` is the four words `%v.w0` (bits
//! 0 to 31) to `%v.w3` (bits 96 to 127), and each `i128` line is four
//! 32-bit lines of the same line number ([`lanes`]):
//!
//! - `%v = load i128, ptr %p, align N`: `%v.wj = load i32, ptr P, align
//!   M`, `P` the pointer `%p` for word 0 and `%v.wj.at =
//!   getelementptr inbounds nuw i8, ptr %p, IX 4j` after it, `M` the
//!   lesser of `N` and 4 (each word is at a multiple of 4 from `%p`);
//! - `%v = and i128 %a, C`: `%v.wj = and i32 %a.wj, Cj`, `Cj` bits `32j`
//!   to `32j + 31` of `C`, printed signed;
//! - `store i128 %v, ptr %p, align N`: `store i32 %v.wj, ptr P, align M`,
//!   `P` as for a load, its pointers `%v.wj.to`.
//!
//! The words are little-endian in memory as the value is, so the 32-bit
//! reading of the lines is the `i128` reading. The function is then a
//! 32-bit function, lifted by the rule table as it is. recant-smt reads
//! the form again on its own (`llvm_wide128`) and proves each line's four
//! words against its 128-bit reading (`lift_wide128`).
//!
//! **Where it applies.** The parser reads `i128` this way only when the
//! normal reading, the low-word and the two-word `i64` readings refuse a
//! function with no slice capacities (`crate::parse::function_with`); a
//! refusal of this reading leaves the first refusal as it was.

use crate::error::Error;
use crate::lex::Tok;
use crate::llvm::Function;
use crate::target::Target;

/// What the refusals of the form say it is.
pub(crate) const FORM: &str = "a four-word `i128` value is an `i128 noundef` parameter, a `load i128`, an `and i128` with a constant or an `lshr i128` by 0 to 127, read by those, by `store i128` or by `trunc` to `i64`";

/// Why the reading does not apply: the function holds no `i128` line.
pub(crate) const NONE: &str = "no `i128` value";

/// Read function `name` of the gated IR `gated` as four-word `i128`
/// values: the reading, or `refusal` (the first reading's) when it does
/// not hold.
pub(crate) fn read_gated(
    gated: &crate::Gated<'_>,
    res: &crate::parse_mode::Resolved<'_>,
    name: &str,
    refusal: Error,
) -> Result<Function, Error> {
    crate::parse::read_resolved(gated, res, name, &[], crate::parse_mode::Mode::Wide)
        .or_else(|_| crate::wide128_two::read_gated(gated, res, name, &[]))
        .map_err(|_| refusal)
}

/// The words `%v.w0` to `%v.w3` of `i128` value `%v`.
pub(crate) fn word(v: &str, j: u32) -> String {
    format!("{v}.w{j}")
}

/// The four lines of 32-bit accesses for an `i128` access of `%p` at
/// alignment `align`: `access(word j, pointer)` gives each, and `tag` the
/// name of the pointer to word `j > 0`.
fn accesses(
    p: &str,
    align: &str,
    first_cap: u64,
    target: Target,
    tag: impl Fn(u32) -> String,
    access: impl Fn(u32, &str, u64) -> String,
) -> Option<Vec<String>> {
    let raw = align.parse::<u64>().ok()?;
    let (m0, m) = (raw.min(first_cap), raw.min(4));
    let mut out = vec![access(0, p, m0)];
    for j in 1..4 {
        let at = tag(j);
        out.push(format!(
            "  %{at} = getelementptr inbounds nuw i8, ptr %{p}, {} {}",
            target.index(),
            4 * j
        ));
        out.push(access(j, &at, m));
    }
    Some(out)
}

/// The 32-bit lines of the gated `i128` line of production `p` and tokens
/// `t`, or `None` for any other line.
fn expand(p: &str, t: &[Tok], target: Target) -> Option<Vec<String>> {
    use Tok::{Int, Local, Word};
    let i128 = |w: &Tok| matches!(w, Word(x) if x == "i128");
    match (p, t) {
        ("load", [Local(v), _, _, w, _, _, Local(ptr), _, _, Int(a)]) if i128(w) => accesses(
            ptr,
            a,
            4,
            target,
            |j| format!("{}.at", word(v, j)),
            |j, at, m| format!("  %{} = load i32, ptr %{at}, align {m}", word(v, j)),
        ),
        ("store", [_, w, Local(v), _, _, Local(ptr), _, _, Int(a)]) if i128(w) => accesses(
            ptr,
            a,
            8,
            target,
            |j| format!("{}.to", word(v, j)),
            |j, at, m| format!("  store i32 %{}, ptr %{at}, align {m}", word(v, j)),
        ),
        ("binary", [Local(v), _, Word(op), w, Local(a), _, Int(k)]) if i128(w) && op == "lshr" => {
            Some(crate::wide128_shift::lshr(v, a, k.parse().ok()?))
        }
        ("binary", [Local(v), _, Word(op), w, Local(a), _, Int(k)]) if i128(w) && op == "ashr" => {
            Some(crate::wide128_shift::ashr(v, a, k.parse().ok()?))
        }
        // the source type `i128` stated (#1011 R1): the gate's `trunc`
        // production takes no other, and the lanes read none
        ("cast", [Local(v), _, Word(op), .., w, Local(a), Word(to), Word(dst)])
            if op == "trunc" && to == "to" && i128(w) =>
        {
            match dst.as_str() {
                "i64" => Some(crate::wide128_two::trunc(v, a)),
                "i32" => Some(vec![format!("  %{v} = freeze i32 %{}", word(a, 0))]),
                _ => None,
            }
        }
        ("binary", [Local(v), _, Word(op), w, Local(a), _, Int(c)]) if i128(w) && op == "and" => {
            let c = c.parse::<i128>().ok()? as u128;
            let line = |j: u32| {
                let cj = (c >> (32 * j)) as u32 as i32;
                format!("  %{} = and i32 %{}, {cj}", word(v, j), word(a, j))
            };
            Some((0..4).map(line).collect())
        }
        _ => None,
    }
}

/// The lines `numbered` of a function of `target` (after the gate), each
/// `i128` line as its 32-bit lines of the same number; `Err` (the first
/// line and why) when no line is of `i128`.
pub(crate) fn lanes(
    numbered: &[(usize, String)],
    target: Target,
) -> Result<Vec<(usize, String)>, (usize, String)> {
    let mut out = Vec::with_capacity(numbered.len());
    let mut wide = false;
    for (n, raw) in numbered {
        let words = crate::line::text(raw)
            .ok()
            .and_then(|text| crate::gate::gate(text, target).ok())
            .and_then(|(p, t)| expand(p, &t, target));
        match words {
            Some(ws) => {
                wide = true;
                out.extend(ws.into_iter().map(|w| (*n, w)));
            }
            None => out.push((*n, raw.clone())),
        }
    }
    let first = numbered.first().map_or(0, |(n, _)| *n);
    wide.then_some(out)
        .ok_or_else(|| (first, format!("{NONE} ({FORM})")))
}
