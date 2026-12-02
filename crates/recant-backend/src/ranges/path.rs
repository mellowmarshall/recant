use super::Fact;
use recant_mir::ir::{BinOp, Expr, Value};

pub(super) fn offset(e: &Expr) -> Option<(Value, u32)> {
    match e {
        Expr::Val(v) => Some((*v, 0)),
        Expr::Bin(op, a, b) => {
            let (inner, delta) = match (op, a.as_ref(), b.as_ref()) {
                (BinOp::Add, Expr::Lit(n), e) | (BinOp::Add, e, Expr::Lit(n)) => (e, *n),
                (BinOp::Sub, e, Expr::Lit(n)) => (e, n.wrapping_neg()),
                _ => return None,
            };
            let (v, bias) = offset(inner)?;
            Some((v, bias.wrapping_add(delta)))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Bound {
    pub slot: usize,
    pub offset: u32,
    pub limit: u32,
}

impl Bound {
    pub fn fits(self, slot: usize, address_offset: u32, size: u32) -> bool {
        let base = address_offset.wrapping_sub(self.offset);
        self.slot == slot && u64::from(base) + u64::from(self.limit) <= u64::from(size)
    }

    pub fn fact(self) -> Fact {
        match self.offset {
            0 => Fact::Below(self.slot, self.limit),
            k => Fact::OffsetBelow(self.slot, k, self.limit),
        }
    }
}
