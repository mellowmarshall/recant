//! The `zext` that is part of an access on a 32-bit target (#545), on the
//! trusted side. On x86-64 the memory reading ([`crate::llvm_mem`]) reads
//! `%i = zext iK %b to i64` that a `getelementptr` takes as its index as
//! part of the access: the index is `%b` of `K` bits, and the `zext` is no
//! instruction of the reading. On RV32IM the index type is `i32`, and the
//! same access is `%i = zext iK %b to i32`, then `getelementptr ..., i32
//! %i`. It is read the same way when every use of `%i` is an index of a
//! `getelementptr`: each line of the function that names `%i`, but its
//! definition, is a `getelementptr` whose operands name it only as an
//! index operand of the index type, written `i32 %i` (never in the type
//! or the base operand), and at least one line does. Any other use (a
//! `phi`, a call such as a panic's argument, a store, an `icmp`,
//! arithmetic) leaves the `zext` an instruction of the reading. A name in
//! quotes is never read so. A `sext` is read as before.
//!
//! **Why the reading is sound.** It is the x86-64 reading's: each access
//! the `zext` feeds reads at `base + zext(%b)`, which is LLVM's own
//! address, and the bound lemma ([`crate::lift_load`]) states the index
//! below the array's length on `%b`'s own definition. No other line reads
//! `%i`, so leaving it out of the reading changes no other value.
//!
//! The lifter reads the same rule apart (recant-lift `index_zext`), with
//! no code shared.

use crate::llvm_ir::split_top;
use crate::llvm_target::Target;

/// The names of the values a line names: each `%` followed by a local
/// name's characters (a name in quotes gives the empty name).
fn named(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(at) = rest.find('%') {
        let tail = &rest[at + 1..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '$')))
            .unwrap_or(tail.len());
        out.push(&tail[..end]);
        rest = &tail[end..];
    }
    out
}

/// Is `zext ... tail` named `name`, of a function of `body` (its lines) on
/// `target`, part of the accesses it indexes (the module documentation)?
pub fn part_of_access(body: &str, name: Option<&str>, tail: &str, target: Option<Target>) -> bool {
    let (Some(n), Some(t)) = (name, target) else {
        return false;
    };
    if t.bits() != 32 || !tail.trim_end().ends_with(" to i32") {
        return false;
    }
    let want = format!("{} %{n}", t.usize_type());
    let mut uses = 0;
    for line in body.lines() {
        if !named(line).contains(&n) {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            return false;
        };
        if lhs.trim() == format!("%{n}") {
            continue;
        }
        let Some(ops) = rhs.trim_start().strip_prefix("getelementptr ") else {
            return false;
        };
        let ops = split_top(ops);
        let other = |(k, o): (usize, &&str)| named(o).contains(&n) && (k < 2 || o.trim() != want);
        if ops.iter().enumerate().any(other) {
            return false;
        }
        uses += 1;
    }
    uses > 0
}
