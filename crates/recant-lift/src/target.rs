//! The targets whose modules the lifter reads (#511): rustc's x86-64 host
//! output and its RV32IM output (`riscv32im-unknown-none-elf`, the CMOS
//! baseline's target, #22). A module is one target: its one data layout
//! line names it (`crate::gate_text`), and its triple, when it has one, is
//! that target's. Every width that follows from the pointer is read from
//! the target, never assumed: a `usize` value (a slice's length, a panic's
//! index), a `getelementptr` index, `llvm.memcpy`'s length and the
//! intrinsic's name. Both targets are little-endian (the layouts start
//! with `e`), so a table's bytes read into words the same way on both
//! (`crate::table`). recant-smt has the same targets, written apart
//! (`llvm_target`).

/// A target the lifter reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `x86_64-unknown-linux-gnu`: 64-bit pointers.
    X86_64,
    /// `riscv32im-unknown-none-elf` (LLVM's triple `riscv32`): 32-bit
    /// pointers.
    Riscv32,
}

impl Target {
    /// Every target, in the order the readers try their layouts.
    pub const ALL: [Target; 2] = [Target::X86_64, Target::Riscv32];

    /// The data layout string rustc 1.99.1 (LLVM 23.1.1) writes.
    pub fn layout(self) -> &'static str {
        match self {
            Target::X86_64 => {
                "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
            }
            Target::Riscv32 => "e-m:e-p:32:32-i64:64-n32-S128",
        }
    }

    /// The target's name for rustc's `--target` (`crate::llvm::RUSTC_TARGET`
    /// and `crate::llvm::HOST_TARGET` are two of these).
    pub fn rustc(self) -> &'static str {
        match self {
            Target::X86_64 => "x86_64-unknown-linux-gnu",
            Target::Riscv32 => "riscv32im-unknown-none-elf",
        }
    }

    /// The target rustc names `s` (`--target`), if any.
    pub fn of_rustc(s: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.rustc() == s)
    }

    /// The target triple rustc writes.
    pub fn triple(self) -> &'static str {
        match self {
            Target::X86_64 => "x86_64-unknown-linux-gnu",
            Target::Riscv32 => "riscv32",
        }
    }

    /// The pointer's index type: a `usize`, a `getelementptr` index,
    /// `llvm.memcpy`'s length.
    pub fn index(self) -> &'static str {
        match self {
            Target::X86_64 => "i64",
            Target::Riscv32 => "i32",
        }
    }

    /// The width of [`Target::index`].
    pub fn index_bits(self) -> u32 {
        match self {
            Target::X86_64 => 64,
            Target::Riscv32 => 32,
        }
    }

    /// The copy intrinsic rustc calls (its length of type [`Target::index`]).
    pub fn memcpy(self) -> &'static str {
        match self {
            Target::X86_64 => "llvm.memcpy.p0.p0.i64",
            Target::Riscv32 => "llvm.memcpy.p0.p0.i32",
        }
    }

    /// The fill intrinsic rustc calls (its length of type [`Target::index`]).
    pub fn memset(self) -> &'static str {
        match self {
            Target::X86_64 => "llvm.memset.p0.i64",
            Target::Riscv32 => "llvm.memset.p0.i32",
        }
    }

    /// Operand text `t` after its index type and a space (`i64 4` on
    /// x86-64 as `4`), if it has the target's index type.
    pub(crate) fn after_index(self, t: &str) -> Option<&str> {
        t.strip_prefix(self.index())?.strip_prefix(' ')
    }

    /// The target whose layout is `s`, if any.
    pub fn of_layout(s: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.layout() == s)
    }
}

#[cfg(test)]
mod tests {
    use super::Target;

    /// Both targets are little-endian (a layout's first spec is `e`), so
    /// `crate::table` reads a word's bytes low byte first on both.
    #[test]
    fn every_target_is_little_endian() {
        for t in Target::ALL {
            assert_eq!(t.layout().split('-').next(), Some("e"), "{t:?}");
            assert_eq!(Target::of_layout(t.layout()), Some(t));
        }
        assert_eq!(Target::of_layout("E-m:e-p:32:32-i64:64-n32-S128"), None);
    }
}
