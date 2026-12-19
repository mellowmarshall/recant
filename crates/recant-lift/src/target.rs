//! The targets whose modules the lifter reads (#511, #1129): rustc's x86-64
//! host output, its RV32IM output (`riscv32im-unknown-none-elf`, the CMOS
//! baseline's target, #22), its Cortex-M4F/M4 output
//! (`thumbv7em-none-eabihf` and `thumbv7em-none-eabi`, #2249), and its
//! 64-bit ARM Linux output (`aarch64-unknown-linux-gnu`, #1129). A module is
//! one target: its one data layout line names it (`crate::gate_text`), and
//! its triple, when it has one, is one of that target's. Every width that
//! follows from the pointer is read from the target, never assumed: a
//! `usize` value (a slice's length, a panic's index), a `getelementptr`
//! index, `llvm.memcpy`'s length and the intrinsic's name. All targets are
//! little-endian (the layouts start with `e`), so a table's bytes read into
//! words the same way on each (`crate::table`). recant-smt has the same
//! targets, written apart (`llvm_target`).

/// A target the lifter reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `x86_64-unknown-linux-gnu`: 64-bit pointers.
    X86_64,
    /// `riscv32im-unknown-none-elf` (LLVM's triple `riscv32`): 32-bit
    /// pointers.
    Riscv32,
    /// `thumbv7em-none-eabihf` / `thumbv7em-none-eabi` (LLVM triples
    /// `thumbv7em-unknown-none-eabihf` / `thumbv7em-unknown-none-eabi`):
    /// 32-bit pointers, shared data layout.
    Thumbv7em,
    /// `aarch64-unknown-linux-gnu`: 64-bit pointers.
    Aarch64,
}

impl Target {
    /// Every target, in the order the readers try their layouts.
    pub const ALL: [Target; 4] = [
        Target::X86_64,
        Target::Riscv32,
        Target::Thumbv7em,
        Target::Aarch64,
    ];

    /// The data layout string rustc 1.100.0 (LLVM 23.1.5) writes.
    pub fn layout(self) -> &'static str {
        match self {
            Target::X86_64 => {
                "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
            }
            Target::Riscv32 => "e-m:e-p:32:32-i64:64-n32-S128",
            Target::Thumbv7em => "e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64",
            Target::Aarch64 => {
                "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32"
            }
        }
    }

    /// The target's primary name for rustc's `--target`
    /// (`crate::llvm::RUSTC_TARGET` and `crate::llvm::HOST_TARGET` are two of
    /// these).
    pub fn rustc(self) -> &'static str {
        match self {
            Target::X86_64 => "x86_64-unknown-linux-gnu",
            Target::Riscv32 => "riscv32im-unknown-none-elf",
            Target::Thumbv7em => "thumbv7em-none-eabihf",
            Target::Aarch64 => "aarch64-unknown-linux-gnu",
        }
    }

    /// The target rustc names `s` (`--target`), if any.
    pub fn of_rustc(s: &str) -> Option<Target> {
        match s {
            "x86_64-unknown-linux-gnu" => Some(Target::X86_64),
            "riscv32im-unknown-none-elf" => Some(Target::Riscv32),
            "thumbv7em-none-eabihf" | "thumbv7em-none-eabi" => Some(Target::Thumbv7em),
            "aarch64-unknown-linux-gnu" => Some(Target::Aarch64),
            _ => None,
        }
    }

    /// The target triples rustc writes for this target's data layout.
    pub fn triples(self) -> &'static [&'static str] {
        match self {
            Target::X86_64 => &["x86_64-unknown-linux-gnu"],
            Target::Riscv32 => &["riscv32"],
            Target::Thumbv7em => &[
                "thumbv7em-unknown-none-eabihf",
                "thumbv7em-unknown-none-eabi",
            ],
            Target::Aarch64 => &["aarch64-unknown-linux-gnu"],
        }
    }

    /// The target's primary triple string.
    pub fn triple(self) -> &'static str {
        self.triples()[0]
    }

    /// Does this target accept `s` as its `target triple` string?
    pub fn accepts_triple(self, s: &str) -> bool {
        self.triples().contains(&s)
    }

    /// The pointer's index type: a `usize`, a `getelementptr` index,
    /// `llvm.memcpy`'s length.
    pub fn index(self) -> &'static str {
        match self {
            Target::X86_64 | Target::Aarch64 => "i64",
            Target::Riscv32 | Target::Thumbv7em => "i32",
        }
    }

    /// The width of [`Target::index`].
    pub fn index_bits(self) -> u32 {
        match self {
            Target::X86_64 | Target::Aarch64 => 64,
            Target::Riscv32 | Target::Thumbv7em => 32,
        }
    }

    /// The copy intrinsic rustc calls (its length of type [`Target::index`]).
    pub fn memcpy(self) -> &'static str {
        match self {
            Target::X86_64 | Target::Aarch64 => "llvm.memcpy.p0.p0.i64",
            Target::Riscv32 | Target::Thumbv7em => "llvm.memcpy.p0.p0.i32",
        }
    }

    /// The fill intrinsic rustc calls (its length of type [`Target::index`]).
    pub fn memset(self) -> &'static str {
        match self {
            Target::X86_64 | Target::Aarch64 => "llvm.memset.p0.i64",
            Target::Riscv32 | Target::Thumbv7em => "llvm.memset.p0.i32",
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

    /// Every target is little-endian (a layout's first spec is `e`), so
    /// `crate::table` reads a word's bytes low byte first on each.
    #[test]
    fn every_target_is_little_endian() {
        for t in Target::ALL {
            assert_eq!(t.layout().split('-').next(), Some("e"), "{t:?}");
            assert_eq!(Target::of_layout(t.layout()), Some(t));
        }
        assert_eq!(Target::of_layout("E-m:e-p:32:32-i64:64-n32-S128"), None);
    }
}
