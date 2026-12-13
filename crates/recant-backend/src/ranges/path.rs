use super::Fact;
use recant_mir::ir::{BinOp, Expr, Value};

/// The word of `e` when it reads no value (a literal, or a closed term such
/// as `256 >> 1`, #2048).
fn closed(e: &Expr) -> Option<u32> {
    recant_mir::eval::eval(e, &|_| None)
}

/// The address `v + delta`: `Val(v)` with closed terms ([`closed`]) added
/// or subtracted.
pub(super) fn offset(e: &Expr) -> Option<(Value, u32)> {
    match e {
        Expr::Val(v) => Some((*v, 0)),
        Expr::Bin(op, a, b) => {
            let (inner, delta) = match (op, closed(a), closed(b)) {
                (BinOp::Add, Some(n), None) => (b.as_ref(), n),
                (BinOp::Add, None, Some(n)) => (a.as_ref(), n),
                (BinOp::Sub, None, Some(n)) => (a.as_ref(), n.wrapping_neg()),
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
