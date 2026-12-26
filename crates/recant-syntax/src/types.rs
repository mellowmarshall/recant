//! Explicit scalar integer and boolean types (`bool`, `i8`, `u8`, `i16`,
//! `u16`, `i32`, `u32`, issue #1061).
//!
//! Expression and statement type-checking rules live in [`crate::typecheck`].
//! Untyped declarations default to [`ScalarType::Word`] (legacy 32-bit word)
//! so existing v0 programs remain 100% compatible with zero hidden conversions.

use crate::grammar::Rule;

/// Static scalar type of a variable, struct field, array element, parameter,
/// or `local` binding.
///
/// Types are checked statically for signedness, operator choice, shift widths,
/// literal/`const` ranges, and exact by-reference matching, then erased to core
/// 32-bit words with zero hidden conversions (Law L4). Run-time arithmetic is
/// 32-bit modular; a narrow result is wrapped to its width only before an
/// operation reads its high bits ([`crate::narrow_wrap`]). Stored narrow-type
/// and `bool` value ranges are enforced by contracts or explicit `assert`s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ScalarType {
    /// Untyped 32-bit word (default when no type annotation is written).
    #[default]
    Word,
    /// Boolean (literal range `0..=1`; no arithmetic, ordering, shifts, or `~`).
    Bool,
    /// Signed 8-bit integer (literal range `-128..=127`, shift width `< 8`).
    I8,
    /// Unsigned 8-bit integer (literal range `0..=255`, shift width `< 8`).
    U8,
    /// Signed 16-bit integer (literal range `-32768..=32767`, shift width `< 16`).
    I16,
    /// Unsigned 16-bit integer (literal range `0..=65535`, shift width `< 16`).
    U16,
    /// Signed 32-bit integer (two's complement).
    I32,
    /// Unsigned 32-bit integer.
    U32,
    #[doc = "Signed 64-bit integer."]
    I64,
    #[doc = "Unsigned 64-bit integer."]
    U64,
    #[doc = "Signed Q16.16 fixed-point scalar backed by i32 (16 fractional bits)."]
    Q16,
    #[doc = "Signed Q32.32 fixed-point scalar backed by i64 (32 fractional bits)."]
    Q32,
}

impl ScalarType {
    /// Decode a `scalar type` grammar leaf rule.
    pub(crate) fn from_rule(r: Rule) -> Option<Self> {
        match r {
            Rule::Identifier => Some(ScalarType::Word),
            Rule::TypeBool => Some(ScalarType::Bool),
            Rule::TypeI8 => Some(ScalarType::I8),
            Rule::TypeU8 => Some(ScalarType::U8),
            Rule::TypeI16 => Some(ScalarType::I16),
            Rule::TypeU16 => Some(ScalarType::U16),
            Rule::TypeI32 => Some(ScalarType::I32),
            Rule::TypeU32 => Some(ScalarType::U32),
            Rule::TypeI64 => Some(ScalarType::I64),
            Rule::TypeU64 => Some(ScalarType::U64),
            Rule::TypeQ16 => Some(ScalarType::Q16),
            Rule::TypeQ32 => Some(ScalarType::Q32),
            _ => None,
        }
    }

    /// Surface spelling for diagnostics.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            ScalarType::Word => "word",
            ScalarType::Bool => "bool",
            ScalarType::I8 => "i8",
            ScalarType::U8 => "u8",
            ScalarType::I16 => "i16",
            ScalarType::U16 => "u16",
            ScalarType::I32 => "i32",
            ScalarType::U32 => "u32",
            ScalarType::I64 => "i64",
            ScalarType::U64 => "u64",
            ScalarType::Q16 => "q16",
            ScalarType::Q32 => "q32",
        }
    }

    /// Formatted array type label (e.g. `array u8[4]` or `array[4]`).
    pub(crate) fn array_desc(self, len: u32) -> String {
        match self {
            ScalarType::Word => format!("array[{len}]"),
            t => format!("array {}[{len}]", t.name()),
        }
    }

    pub(crate) const fn is_signed(self) -> bool {
        matches!(
            self,
            ScalarType::I8
                | ScalarType::I16
                | ScalarType::I32
                | ScalarType::I64
                | ScalarType::Q16
                | ScalarType::Q32
        )
    }

    pub(crate) const fn is_fixed(self) -> bool {
        matches!(self, ScalarType::Q16 | ScalarType::Q32)
    }

    pub(crate) const fn is_unsigned(self) -> bool {
        matches!(
            self,
            ScalarType::U8 | ScalarType::U16 | ScalarType::U32 | ScalarType::U64
        )
    }

    /// Bit width of an integer type (`None` for `bool`).
    pub(crate) const fn width(self) -> Option<u32> {
        match self {
            ScalarType::Bool => None,
            ScalarType::I8 | ScalarType::U8 => Some(8),
            ScalarType::I16 | ScalarType::U16 => Some(16),
            ScalarType::I32 | ScalarType::U32 | ScalarType::Word | ScalarType::Q16 => Some(32),
            ScalarType::I64 | ScalarType::U64 | ScalarType::Q32 => Some(64),
        }
    }

    pub(crate) const fn is_wide(self) -> bool {
        matches!(self, Self::I64 | Self::U64 | Self::Q32)
    }

    pub(crate) const fn words(self) -> u32 {
        if self.is_wide() { 2 } else { 1 }
    }

    /// Whether 32-bit `rotl=`/`rotr=` is valid on this type.
    pub(crate) const fn allows_rotate(self) -> bool {
        matches!(self, ScalarType::Word | ScalarType::I32 | ScalarType::U32)
    }

    /// Whether 32-bit bitwise complement `~` is permitted on this type (refused
    /// on `bool`, `u8`, and `u16` where flipping all 32 bits would set upper bits).
    pub(crate) const fn allows_complement(self) -> bool {
        matches!(
            self,
            ScalarType::Word | ScalarType::I8 | ScalarType::I16 | ScalarType::I32 | ScalarType::U32
        )
    }

    /// Whether 32-bit constant `v` fits in this type's range (signed narrow
    /// types accept sign-extended 32-bit two's complement values).
    pub(crate) const fn fits_literal(self, v: u32) -> bool {
        match self {
            ScalarType::Word
            | ScalarType::U32
            | ScalarType::I32
            | ScalarType::I64
            | ScalarType::U64 => true,
            ScalarType::Q16 | ScalarType::Q32 => v == 0,
            ScalarType::Bool => v <= 1,
            ScalarType::U8 => v <= u8::MAX as u32,
            ScalarType::U16 => v <= u16::MAX as u32,
            ScalarType::I8 => {
                let s = v as i32;
                s >= i8::MIN as i32 && s <= i8::MAX as i32
            }
            ScalarType::I16 => {
                let s = v as i32;
                s >= i16::MIN as i32 && s <= i16::MAX as i32
            }
        }
    }

    pub(crate) const fn range_desc(self) -> &'static str {
        match self {
            ScalarType::Bool => "0..=1",
            ScalarType::U8 => "0..=255",
            ScalarType::I8 => "-128..=127",
            ScalarType::U16 => "0..=65535",
            ScalarType::I16 => "-32768..=32767",
            ScalarType::U32 | ScalarType::Word => "0..=4294967295",
            ScalarType::I32 => "-2147483648..=2147483647",
            ScalarType::I64 => "-9223372036854775808..=9223372036854775807",
            ScalarType::U64 => "0..=18446744073709551615",
            ScalarType::Q16 => "0 (use q16::from_raw / q16::from_int for non-zero values)",
            ScalarType::Q32 => "0 (use q32::from_raw / q32::from_int for non-zero values)",
        }
    }
}

/// Static type inferred for an expression during CST reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExprType {
    /// Compile-time literal or `const` value `v`, adaptable to any fitting type.
    Literal(u32),
    /// Dynamic integer from literal operand(s), adaptable to matching integer types.
    UntypedInt(Option<bool>),
    /// Known scalar type.
    Known(ScalarType),
    /// Result of a comparison or `!`: adapts to `bool` or untyped `word`.
    Predicate,
    /// Already diagnosed (suppresses cascade errors).
    Error,
}
