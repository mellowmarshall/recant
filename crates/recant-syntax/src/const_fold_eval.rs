use super::FoldReport;
use recant_ast::ast::{BinOp, Expr, ExprKind, ShiftOp};

fn literal(e: &Expr) -> Option<u32> {
    match e.kind {
        ExprKind::Lit(n) => Some(n),
        _ => None,
    }
}

/// Keep the outer expression span and the original spans of all referenced names.
fn take(e: &mut Expr) -> ExprKind {
    std::mem::replace(&mut e.kind, ExprKind::Lit(0))
}

impl FoldReport {
    pub(super) fn fold_expr(&mut self, expr: &mut Expr) {
        let value = match &mut expr.kind {
            ExprKind::Var(_) | ExprKind::Lit(_) => return,
            ExprKind::Not(a) => {
                self.fold_expr(a);
                let Some(n) = literal(a) else { return };
                Some(u32::from(n == 0))
            }
            ExprKind::Shift(op, a, amount) => {
                self.fold_expr(a);
                let Some(n) = literal(a) else {
                    if *amount == 0 {
                        expr.kind = take(a);
                        self.identities_simplified += 1;
                    }
                    return;
                };
                let shift = match op {
                    ShiftOp::Left => BinOp::Shl,
                    ShiftOp::Right => BinOp::Shr,
                };
                shift.word(n, *amount)
            }
            ExprKind::Bin(op, a, b) => {
                self.fold_expr(a);
                self.fold_expr(b);
                match (*op, literal(a), literal(b)) {
                    (op, Some(x), Some(y)) => op.word(x, y),
                    (
                        BinOp::Add
                        | BinOp::Sub
                        | BinOp::Xor
                        | BinOp::Or
                        | BinOp::Shl
                        | BinOp::Shr
                        | BinOp::Sar,
                        _,
                        Some(0),
                    )
                    | (BinOp::Mul, _, Some(1)) => {
                        expr.kind = take(a);
                        self.identities_simplified += 1;
                        return;
                    }
                    (BinOp::Add | BinOp::Xor | BinOp::Or, Some(0), _)
                    | (BinOp::Mul, Some(1), _) => {
                        expr.kind = take(b);
                        self.identities_simplified += 1;
                        return;
                    }
                    _ => return,
                }
            }
            ExprKind::Wide(lane, args) => {
                for arg in args.iter_mut() {
                    self.fold_expr(arg);
                }
                let [Some(a), Some(b), Some(c), Some(d)] = args.each_ref().map(literal) else {
                    return;
                };
                let value = lane.word([a, b, c, d]);
                if value.is_some() {
                    self.wide_ops_folded += 1;
                }
                value
            }
        };
        if let Some(n) = value {
            expr.kind = ExprKind::Lit(n);
            self.exprs_folded += 1;
        } else {
            self.traps_preserved += 1;
        }
    }
}
