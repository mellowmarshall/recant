use crate::ast::{BinOp, Lane, WideOp};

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

impl WideOp {
    #[doc = "Every operation."]
    pub const ALL: [Self; 6] = [
        Self::Div,
        Self::Rem,
        Self::SDiv,
        Self::SRem,
        Self::MulHi,
        Self::SMulHi,
    ];

    #[doc = "Whether evaluation can stop on invalid operands."]
    pub fn is_partial(self) -> bool {
        !matches!(self, Self::MulHi | Self::SMulHi)
    }

    #[doc = "Whether the operands are signed."]
    pub fn is_signed(self) -> bool {
        matches!(self, Self::SDiv | Self::SRem | Self::SMulHi)
    }

    #[doc = "Its text."]
    pub fn spelling(self) -> &'static str {
        match self {
            Self::Div => "udiv64",
            Self::Rem => "urem64",
            Self::SDiv => "sdiv64",
            Self::SRem => "srem64",
            Self::MulHi => "umulhi64",
            Self::SMulHi => "smulhi64",
        }
    }

    #[doc = "Evaluate the 64-bit operation. Invalid divisions have no value."]
    pub fn value(self, a: u64, b: u64) -> Option<u64> {
        Some(match self {
            Self::Div => a.checked_div(b)?,
            Self::Rem => a.checked_rem(b)?,
            Self::SDiv => (a as i64).checked_div(b as i64)? as u64,
            Self::SRem => (a as i64).checked_rem(b as i64)? as u64,
            Self::MulHi => ((u128::from(a) * u128::from(b)) >> 64) as u64,
            Self::SMulHi => ((i128::from(a as i64) * i128::from(b as i64)) >> 64) as u64,
        })
    }
}

impl Lane {
    #[doc = "Every lane of every operation."]
    pub fn all() -> impl Iterator<Item = Lane> {
        WideOp::ALL
            .into_iter()
            .flat_map(|op| [false, true].map(|hi| Lane { op, hi }))
    }

    #[doc = "Its text: the operation, then `.lo` or `.hi`."]
    pub fn spelling(self) -> String {
        format!(
            "{}.{}",
            self.op.spelling(),
            if self.hi { "hi" } else { "lo" }
        )
    }

    #[doc = "The lane of the 64-bit operation on the words `[a.lo, a.hi, b.lo, b.hi]`. Invalid divisions have no value."]
    pub fn word(self, [a0, a1, b0, b1]: [u32; 4]) -> Option<u32> {
        let join = |lo: u32, hi: u32| u64::from(hi) << 32 | u64::from(lo);
        let r = self.op.value(join(a0, a1), join(b0, b1))?;
        Some(if self.hi { (r >> 32) as u32 } else { r as u32 })
    }
}
