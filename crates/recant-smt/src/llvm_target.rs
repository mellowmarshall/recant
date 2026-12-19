//! The checker's targets (#511, #1129), written apart from the lifter's
//! (`recant_lift::target`). Trusted code. A module is of exactly one
//! target: the one whose data layout string is its one `target
//! datalayout` line (`crate::llvm_gate_text`); a `target triple` line,
//! when there is one, must be one of that target's. From the target, never
//! from an assumption, the reading takes the type of a `usize` (a slice's
//! length, a panic's index), of a `getelementptr` index and of a copy's
//! length, and the copy intrinsic's name. All targets are little-endian:
//! each layout's first spec is `e` (the test below), so a table's bytes
//! make its words the same way on each (`crate::llvm_table`).

/// The targets whose rustc output the checker reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// rustc's host, `x86_64-unknown-linux-gnu` (64-bit pointers).
    X86_64,
    /// `riscv32im-unknown-none-elf`, LLVM triple `riscv32` (32-bit
    /// pointers).
    Riscv32,
    /// `thumbv7em-none-eabihf` / `thumbv7em-none-eabi` (32-bit pointers,
    /// shared data layout, #2249).
    Thumbv7em,
    /// `aarch64-unknown-linux-gnu` (64-bit pointers, #1129).
    Aarch64,
}

/// Each target's data layout and triples, as rustc 1.100.0 (LLVM 23.1.5)
/// writes them.
const TARGETS: [(Target, &str, &[&str]); 4] = [
    (
        Target::X86_64,
        "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
        &["x86_64-unknown-linux-gnu"],
    ),
    (
        Target::Riscv32,
        "e-m:e-p:32:32-i64:64-n32-S128",
        &["riscv32"],
    ),
    (
        Target::Thumbv7em,
        "e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64",
        &[
            "thumbv7em-unknown-none-eabihf",
            "thumbv7em-unknown-none-eabi",
        ],
    ),
    (
        Target::Aarch64,
        "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32",
        &["aarch64-unknown-linux-gnu"],
    ),
];

impl Target {
    /// The target whose layout string is `layout` (no quotes).
    pub fn of(layout: &str) -> Option<Target> {
        TARGETS.iter().find(|x| x.1 == layout).map(|x| x.0)
    }

    /// The layout string.
    pub fn layout(self) -> &'static str {
        TARGETS.iter().find(|x| x.0 == self).map_or("", |x| x.1)
    }

    /// All accepted triple strings for this target's data layout.
    pub fn triples(self) -> &'static [&'static str] {
        TARGETS.iter().find(|x| x.0 == self).map_or(&[], |x| x.2)
    }

    /// The primary triple string.
    pub fn triple(self) -> &'static str {
        self.triples().first().copied().unwrap_or("")
    }

    /// The pointer's width in bits: the width of a `usize`, a
    /// `getelementptr` index and a copy's length.
    pub fn bits(self) -> u32 {
        match self {
            Target::X86_64 | Target::Aarch64 => 64,
            Target::Riscv32 | Target::Thumbv7em => 32,
        }
    }

    /// The type of [`Target::bits`]: `i64` or `i32`.
    pub fn usize_type(self) -> &'static str {
        if self.bits() == 64 { "i64" } else { "i32" }
    }

    /// `llvm.memcpy.p0.p0.` and [`Target::usize_type`].
    pub fn memcpy(self) -> &'static str {
        if self.bits() == 64 {
            "llvm.memcpy.p0.p0.i64"
        } else {
            "llvm.memcpy.p0.p0.i32"
        }
    }

    /// `llvm.memset.p0.` and [`Target::usize_type`] (#722).
    pub fn memset(self) -> &'static str {
        match self.bits() {
            64 => "llvm.memset.p0.i64",
            _ => "llvm.memset.p0.i32",
        }
    }

    /// The text of operand `t` after `iN ` with `iN` [`Target::usize_type`].
    pub(crate) fn sized(self, t: &str) -> Option<&str> {
        t.trim().strip_prefix(self.usize_type())?.strip_prefix(' ')
    }
}

#[cfg(test)]
mod tests {
    use super::{TARGETS, Target};

    #[test]
    fn both_targets_are_little_endian_and_read_back() {
        for (t, layout, triples) in TARGETS {
            assert!(layout.starts_with("e-"), "{t:?} is not little-endian");
            assert_eq!(Target::of(layout), Some(t));
            assert_eq!(t.triples(), triples);
        }
        assert_eq!(Target::of("E-m:e-p:32:32-i64:64-n32-S128"), None);
    }
}
