use crate::arrays::ArrayAccessKind;
use crate::params::RawStmt;
use crate::scoped::desugar;
use crate::wide64;
use recant_ast::ast::{BinOp, MemOp, Name, UpdateOp};
use recant_ast::span::Span;

pub(crate) fn preflight(
    swaps: &[RawStmt],
    checks: &[RawStmt],
    flag: &Name,
    span: Span,
) -> Vec<RawStmt> {
    let mut out = vec![desugar::zero(flag, span)];
    for (swap, check) in swaps.iter().zip(checks) {
        let mut load = swap.clone();
        let RawStmt::ArrayAccess {
            kind: ArrayAccessKind::Mem { op, x, .. },
            ..
        } = &mut load
        else {
            unreachable!("indexed argument consists of word exchanges")
        };
        *op = MemOp::Xor;
        let zero = desugar::zero(x, span);
        let RawStmt::If {
            d: Some(condition), ..
        } = check
        else {
            unreachable!("retag preconditions are word assertions")
        };
        let compute = desugar::update(UpdateOp::Xor, flag, condition.clone(), span);
        let check = desugar::assert(
            wide64::bin(BinOp::Eq, wide64::var(flag), wide64::lit(1, span), span),
            span,
        );
        out.push(zero.clone());
        out.extend([load.clone(), compute.clone(), load.clone(), check]);
        out.extend([load.clone(), compute, load]);
        out.push(zero);
    }
    out.push(desugar::zero(flag, span));
    out
}
