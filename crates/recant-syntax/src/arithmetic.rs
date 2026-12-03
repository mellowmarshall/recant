use crate::ast::BinOp;

impl BinOp {
    #[doc = "Whether evaluation can stop on invalid operands."]
    pub fn is_partial(self) -> bool {
        matches!(self, Self::Div | Self::Rem | Self::SDiv | Self::SRem)
    }

    #[doc = "Whether the right operand is a shift count."]
    pub fn is_shift(self) -> bool {
        matches!(self, Self::Shl | Self::Shr | Self::Sar)
    }

    #[doc = "Evaluate the word operation. Invalid divisions have no value."]
    pub fn word(self, a: u32, b: u32) -> Option<u32> {
        Some(match self {
            Self::Add => a.wrapping_add(b),
            Self::Sub => a.wrapping_sub(b),
            Self::Mul => a.wrapping_mul(b),
            Self::And => a & b,
            Self::Or => a | b,
            Self::Xor => a ^ b,
            Self::Eq => u32::from(a == b),
            Self::Lt => u32::from(a < b),
            Self::Shl => a.checked_shl(b).unwrap_or(0),
            Self::Shr => a.checked_shr(b).unwrap_or(0),
            Self::Sar => ((a as i32) >> b.min(31)) as u32,
            Self::Div => a.checked_div(b)?,
            Self::Rem => a.checked_rem(b)?,
            Self::SDiv => (a as i32).checked_div(b as i32)? as u32,
            Self::SRem => (a as i32).checked_rem(b as i32)? as u32,
        })
    }
}
