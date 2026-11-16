//! A `zext` that is part of an access (#545, on a 32-bit target). On
//! x86-64 a table access is `%i = zext i8 %b to i64`, then
//! `getelementptr ..., i64 %i`: the `zext` to `i64` is read as part of the
//! access (`crate::memory`), the index is `%b`, bounded below `2^8` (or by
//! `%b`'s own bound), and the `zext` is no instruction of the program. On
//! RV32IM the same access is `%i = zext i8 %b to i32`, then
//! `getelementptr ..., i32 %i`, and the index type is `i32`, so the
//! `zext` was a word of the program (#511): one more word, one more
//! ancilla, and its uncompute.
//!
//! On a 32-bit target such a `zext` is now read as on x86-64 when every
//! use of it is an index of a `getelementptr`: each line of the function
//! that names the value, but its definition, is a `getelementptr` that
//! names it only as an index operand of the index type (`i32 %i`, never
//! as the type or the base), and there is at least one such line. Any
//! other use (a `phi`, a call such as a panic's argument, a store, an
//! `icmp`, arithmetic) keeps the `zext` a word of the program, bounded
//! below `2^K` on its form alone. A value named in quotes is never read
//! so (its uses are not matched). A `sext` is read as before.
//!
//! The checker reads the same rule again on its own reading (recant-smt
//! `llvm_index_zext`), with no code shared.

use crate::target::Target;

/// Is `%name` used only as the index of a `getelementptr` of `body` (the
/// function's lines), at least once, on a 32-bit `target` (the module
/// documentation)? On a 64-bit target: never.
pub fn part_of_access(body: &str, name: &str, target: Target) -> bool {
    if target.index_bits() != 32 {
        return false;
    }
    let value = format!("%{name}");
    let index = format!("{} {value}", target.index());
    let names = |text: &str| {
        text.match_indices(&value).any(|(at, _)| {
            let next = text[at + value.len()..].chars().next();
            next.is_none_or(|c| !(c.is_ascii_alphanumeric() || "._-$".contains(c)))
        })
    };
    let mut uses = 0;
    for line in body.lines().map(str::trim) {
        if line.starts_with(&format!("{value} = ")) || !names(line) {
            continue;
        }
        let Some((_, gep)) = line.split_once(" = getelementptr ") else {
            return false;
        };
        let parts = crate::parse::parts(gep);
        let (head, indexes) = parts.split_at(parts.len().min(2));
        if head.iter().any(|p| names(p)) || indexes.iter().any(|p| names(p) && p.trim() != index) {
            return false;
        }
        uses += 1;
    }
    uses > 0
}
