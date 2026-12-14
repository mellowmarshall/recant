use crate::grammar::Rule;
use crate::types::ScalarType;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, ShiftOp};
use recant_ast::span::Span;

pub(crate) type Pair = [Expr; 2];

pub(crate) fn lit(value: u32, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Lit(value),
        span,
    }
}

pub(crate) fn literal(value: u64, span: Span) -> Pair {
    [lit(value as u32, span), lit((value >> 32) as u32, span)]
}

pub(crate) fn var(name: &Name) -> Expr {
    Expr {
        kind: ExprKind::Var(name.clone()),
        span: name.span,
    }
}

pub(crate) fn bin(op: BinOp, a: Expr, b: Expr, span: Span) -> Expr {
    if let (ExprKind::Lit(a), ExprKind::Lit(b)) = (&a.kind, &b.kind)
        && let Some(word) = op.word(*a, *b)
    {
        return lit(word, span);
    }
    if op == BinOp::Lt
        && (matches!(b.kind, ExprKind::Lit(0)) || matches!(a.kind, ExprKind::Lit(u32::MAX)))
    {
        return lit(0, span);
    }
    if let ExprKind::Lit(amount) = b.kind {
        match op {
            BinOp::Shl => return shift(a, ShiftOp::Left, amount, span),
            BinOp::Shr => return shift(a, ShiftOp::Right, amount, span),
            BinOp::Sar => {
                let at = crate::signed::At {
                    op: span,
                    whole: span,
                };
                return crate::signed::shift_right(a, amount, at);
            }
            _ => {}
        }
    }
    Expr {
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
        span,
    }
}

fn not(a: Expr, span: Span) -> Expr {
    if let ExprKind::Lit(a) = a.kind {
        return lit(u32::from(a == 0), span);
    }
    Expr {
        kind: ExprKind::Not(Box::new(a)),
        span,
    }
}

fn shift(a: Expr, op: ShiftOp, amount: u32, span: Span) -> Expr {
    if let ExprKind::Lit(a) = a.kind {
        let word = match op {
            ShiftOp::Left => a.checked_shl(amount),
            ShiftOp::Right => a.checked_shr(amount),
        };
        return lit(word.unwrap_or(0), span);
    }
    Expr {
        kind: ExprKind::Shift(op, Box::new(a), amount),
        span,
    }
}

pub(crate) fn add(a: Pair, b: Pair, subtract: bool, span: Span) -> Pair {
    let [a0, a1] = a;
    let [b0, b1] = b;
    let op = if subtract { BinOp::Sub } else { BinOp::Add };
    let lo = bin(op, a0.clone(), b0.clone(), span);
    let carry = if subtract {
        bin(BinOp::Lt, a0, b0, span)
    } else {
        bin(BinOp::Lt, lo.clone(), b0, span)
    };
    [lo, bin(op, bin(op, a1, b1, span), carry, span)]
}

pub(crate) fn componentwise(op: BinOp, [a0, a1]: Pair, [b0, b1]: Pair, span: Span) -> Pair {
    [bin(op, a0, b0, span), bin(op, a1, b1, span)]
}

pub(crate) fn compare(op: Rule, [a0, a1]: Pair, [b0, b1]: Pair, span: Span) -> Option<Expr> {
    let same_hi = bin(BinOp::Eq, a1.clone(), b1.clone(), span);
    if matches!(op, Rule::Equal | Rule::NotEqual) {
        let same = bin(BinOp::And, same_hi, bin(BinOp::Eq, a0, b0, span), span);
        return Some(if op == Rule::Equal {
            same
        } else {
            not(same, span)
        });
    }
    let (signed, flip, invert) = match op {
        Rule::LessEqual => (false, true, true),
        Rule::Greater => (false, true, false),
        Rule::GreaterEqual => (false, false, true),
        Rule::SignedLess => (true, false, false),
        Rule::SignedLessEqual => (true, true, true),
        Rule::SignedGreater => (true, true, false),
        Rule::SignedGreaterEqual => (true, false, true),
        _ => return None,
    };
    Some(ordered(
        [a0, a1],
        [b0, b1],
        same_hi,
        signed,
        flip,
        invert,
        span,
    ))
}

pub(crate) fn less([a0, a1]: Pair, [b0, b1]: Pair, span: Span) -> Expr {
    let same_hi = bin(BinOp::Eq, a1.clone(), b1.clone(), span);
    ordered([a0, a1], [b0, b1], same_hi, false, false, false, span)
}

fn ordered(
    mut a: Pair,
    mut b: Pair,
    same_hi: Expr,
    signed: bool,
    flip: bool,
    invert: bool,
    span: Span,
) -> Expr {
    if flip {
        std::mem::swap(&mut a, &mut b);
    }
    let [a0, mut a1] = a;
    let [b0, mut b1] = b;
    if signed {
        let sign = lit(1 << 31, span);
        a1 = bin(BinOp::Xor, a1, sign.clone(), span);
        b1 = bin(BinOp::Xor, b1, sign, span);
    }
    let ordered_hi = bin(BinOp::Lt, a1, b1, span);
    let ordered_lo = bin(BinOp::Lt, a0, b0, span);
    let result = bin(
        BinOp::Or,
        ordered_hi,
        bin(BinOp::And, same_hi, ordered_lo, span),
        span,
    );
    if invert { not(result, span) } else { result }
}

pub(crate) fn signed_compare(op: Rule) -> bool {
    matches!(
        op,
        Rule::SignedLess | Rule::SignedLessEqual | Rule::SignedGreater | Rule::SignedGreaterEqual
    )
}

pub(crate) fn accepts_order(op: Rule, ty: ScalarType) -> bool {
    matches!(op, Rule::Equal | Rule::NotEqual) || signed_compare(op) == ty.is_signed()
}

pub(crate) fn mul([a0, a1]: Pair, [b0, b1]: Pair, span: Span) -> Pair {
    let lo = bin(BinOp::Mul, a0.clone(), b0.clone(), span);
    let and16 = |a| bin(BinOp::And, a, lit(0xffff, span), span);
    let hi16 = |a| shift(a, ShiftOp::Right, 16, span);
    let (a0_lo, a0_hi) = (and16(a0.clone()), hi16(a0.clone()));
    let (b0_lo, b0_hi) = (and16(b0.clone()), hi16(b0.clone()));
    let product = |a, b| bin(BinOp::Mul, a, b, span);
    let plus = |a, b| bin(BinOp::Add, a, b, span);
    let carry0 = hi16(product(a0_lo.clone(), b0_lo.clone()));
    let middle = plus(product(a0_hi.clone(), b0_lo), carry0);
    let carry1 = hi16(plus(product(a0_lo, b0_hi.clone()), and16(middle.clone())));
    let high_product = plus(product(a0_hi, b0_hi), plus(hi16(middle), carry1));
    [
        lo,
        plus(high_product, plus(product(a0, b1), product(a1, b0))),
    ]
}

fn folded(a: Expr) -> Expr {
    match crate::const_array_loops::constant(&a) {
        Some(word) => lit(word, a.span),
        None => a,
    }
}

pub(crate) fn shift_wide(op: BinOp, [lo, hi]: Pair, amount: Pair, span: Span) -> Pair {
    let [amount, amount_hi] = amount.map(folded);
    let low_amount = bin(BinOp::And, amount.clone(), lit(31, span), span);
    let from_other = bin(BinOp::Sub, lit(32, span), low_amount.clone(), span);
    let in_first = bin(BinOp::Lt, amount.clone(), lit(32, span), span);
    let in_second = bin(BinOp::Lt, amount, lit(64, span), span);
    let admissible = bin(BinOp::Eq, amount_hi, lit(0, span), span);
    let is_first = bin(BinOp::And, in_first.clone(), admissible.clone(), span);
    let is_second = bin(
        BinOp::And,
        bin(BinOp::Xor, in_second, in_first, span),
        admissible,
        span,
    );

    let mask = |p| bin(BinOp::Sub, lit(0, span), p, span);
    let or = |a, b| bin(BinOp::Or, a, b, span);
    let first = |x| bin(BinOp::And, x, mask(is_first.clone()), span);
    let second = |x| bin(BinOp::And, x, mask(is_second.clone()), span);
    let step = |op, x| bin(op, x, low_amount.clone(), span);

    match op {
        BinOp::Shl => {
            let carry = bin(BinOp::Shr, lo.clone(), from_other, span);
            [
                first(step(BinOp::Shl, lo.clone())),
                or(
                    first(or(step(BinOp::Shl, hi), carry)),
                    second(step(BinOp::Shl, lo)),
                ),
            ]
        }
        BinOp::Shr | BinOp::Sar => {
            let carry = bin(BinOp::Shl, hi.clone(), from_other, span);
            let lower = or(
                first(or(step(BinOp::Shr, lo), carry)),
                second(step(op, hi.clone())),
            );
            if op == BinOp::Sar {
                let sign = bin(BinOp::Sar, hi.clone(), lit(31, span), span);
                let out_of_range = not(or(is_first.clone(), is_second.clone()), span);
                let all_but_first = not(is_first.clone(), span);
                let fill = |guard| bin(BinOp::And, sign.clone(), mask(guard), span);
                [
                    or(lower, fill(out_of_range)),
                    or(first(step(op, hi)), fill(all_but_first)),
                ]
            } else {
                [lower, first(step(op, hi))]
            }
        }
        _ => unreachable!("expected shift operator"),
    }
}

pub(crate) fn size(a: &Expr) -> usize {
    match &a.kind {
        ExprKind::Bin(_, a, b) => 1 + size(a) + size(b),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => 1 + size(a),
        ExprKind::Wide(_, args) => 1 + args.iter().map(size).sum::<usize>(),
        ExprKind::Var(_) | ExprKind::Lit(_) => 1,
    }
}
