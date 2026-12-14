#![doc = "The lane forms of the 64-bit lowering of `recant-syntax` (`wide64.rs`, `wide_stmt.rs`, `signed.rs`), rebuilt over R-MIR with the same literal folding. A lane pair is read as one 64-bit operation only when it is equal to the form rebuilt from its own operands."]

use recant_mir::ir::{BinOp, Expr, ShiftOp};

pub(crate) type Pair = [Expr; 2];

pub(crate) const SIGN: u32 = 0x8000_0000;

pub(crate) fn lit(w: u32) -> Expr {
    Expr::Lit(w)
}

fn node(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}

pub(crate) fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    if let (Expr::Lit(x), Expr::Lit(y)) = (&a, &b)
        && let Some(w) = op.word(*x, *y)
    {
        return lit(w);
    }
    if op == BinOp::Lt && (b == lit(0) || a == lit(u32::MAX)) {
        return lit(0);
    }
    if let Expr::Lit(k) = b {
        match op {
            BinOp::Shl => return shift(a, ShiftOp::Left, k),
            BinOp::Shr => return shift(a, ShiftOp::Right, k),
            BinOp::Sar => return sar(a, k),
            _ => {}
        }
    }
    node(op, a, b)
}

fn shift(a: Expr, op: ShiftOp, k: u32) -> Expr {
    if let Expr::Lit(w) = a {
        let word = match op {
            ShiftOp::Left => w.checked_shl(k),
            ShiftOp::Right => w.checked_shr(k),
        };
        return lit(word.unwrap_or(0));
    }
    Expr::Shift(op, Box::new(a), k)
}

fn biased(a: Expr) -> Expr {
    match a {
        Expr::Lit(w) => lit(w ^ SIGN),
        a => node(BinOp::Xor, a, lit(SIGN)),
    }
}

fn sar(a: Expr, k: u32) -> Expr {
    let j = k.min(31);
    let shifted = Expr::Shift(ShiftOp::Right, Box::new(biased(a)), j);
    node(BinOp::Sub, shifted, lit(SIGN >> j))
}

fn not(a: Expr) -> Expr {
    match a {
        Expr::Lit(w) => lit(u32::from(w == 0)),
        a => Expr::Not(Box::new(a)),
    }
}

fn and16(a: Expr) -> Expr {
    bin(BinOp::And, a, lit(0xffff))
}

fn hi16(a: Expr) -> Expr {
    shift(a, ShiftOp::Right, 16)
}

pub(crate) fn mulhi(a0: Expr, b0: Expr) -> Expr {
    let product = |a, b| bin(BinOp::Mul, a, b);
    let plus = |a, b| bin(BinOp::Add, a, b);
    let (a0_lo, a0_hi) = (and16(a0.clone()), hi16(a0));
    let (b0_lo, b0_hi) = (and16(b0.clone()), hi16(b0));
    let carry0 = hi16(product(a0_lo.clone(), b0_lo.clone()));
    let middle = plus(product(a0_hi.clone(), b0_lo), carry0);
    let carry1 = hi16(plus(product(a0_lo, b0_hi.clone()), and16(middle.clone())));
    plus(product(a0_hi, b0_hi), plus(hi16(middle), carry1))
}

pub(crate) fn mul([a0, a1]: Pair, [b0, b1]: Pair) -> Pair {
    let product = |a, b| bin(BinOp::Mul, a, b);
    let plus = |a, b| bin(BinOp::Add, a, b);
    let lo = product(a0.clone(), b0.clone());
    let cross = plus(product(a0.clone(), b1), product(a1, b0.clone()));
    [lo, plus(mulhi(a0, b0), cross)]
}

pub(crate) fn shift_wide(op: BinOp, [lo, hi]: Pair, [amount, amount_hi]: Pair) -> Pair {
    let low_amount = bin(BinOp::And, amount.clone(), lit(31));
    let from_other = bin(BinOp::Sub, lit(32), low_amount.clone());
    let in_first = bin(BinOp::Lt, amount.clone(), lit(32));
    let in_second = bin(BinOp::Lt, amount, lit(64));
    let admissible = bin(BinOp::Eq, amount_hi, lit(0));
    let is_first = bin(BinOp::And, in_first.clone(), admissible.clone());
    let is_second = bin(BinOp::And, bin(BinOp::Xor, in_second, in_first), admissible);
    let mask = |p| bin(BinOp::Sub, lit(0), p);
    let or = |a, b| bin(BinOp::Or, a, b);
    let first = |x| bin(BinOp::And, x, mask(is_first.clone()));
    let second = |x| bin(BinOp::And, x, mask(is_second.clone()));
    let step = |op, x| bin(op, x, low_amount.clone());
    if op == BinOp::Shl {
        let carry = bin(BinOp::Shr, lo.clone(), from_other);
        return [
            first(step(BinOp::Shl, lo.clone())),
            or(
                first(or(step(BinOp::Shl, hi), carry)),
                second(step(BinOp::Shl, lo)),
            ),
        ];
    }
    let carry = bin(BinOp::Shl, hi.clone(), from_other);
    let lower = or(
        first(or(step(BinOp::Shr, lo), carry)),
        second(step(op, hi.clone())),
    );
    if op != BinOp::Sar {
        return [lower, first(step(op, hi))];
    }
    let sign = bin(BinOp::Sar, hi.clone(), lit(31));
    let out_of_range = not(or(is_first.clone(), is_second.clone()));
    let all_but_first = not(is_first.clone());
    let fill = |guard| bin(BinOp::And, sign.clone(), mask(guard));
    [
        or(lower, fill(out_of_range)),
        or(first(step(op, hi)), fill(all_but_first)),
    ]
}

pub(crate) fn rotation(amount: Expr) -> [Expr; 2] {
    let shift = bin(BinOp::And, amount.clone(), lit(31));
    let swap_all = bin(BinOp::And, bin(BinOp::Shr, amount, lit(5)), lit(1));
    let low_mask = bin(BinOp::Sub, bin(BinOp::Shl, lit(1), shift.clone()), lit(1));
    let mask = bin(BinOp::Xor, low_mask, bin(BinOp::Sub, lit(0), swap_all));
    [shift, mask]
}
