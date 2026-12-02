//! The terms of the structural backend check ([`crate::backend_struct`]):
//! 32-bit words over opaque atoms, built only by constructors that keep
//! them in a normal form. Two terms in normal form that are equal as data
//! are equal as words; two that differ may still be equal words, and then
//! the check refuses (it is incomplete, never unsound).
//!
//! The normal form uses only identities of 32-bit words: `+` and `^` are
//! commutative and associative, `x + -x = 0` and `x ^ x = 0`, a sum is a
//! constant plus a combination of terms with nonzero coefficients, and an
//! exclusive or is a constant and a set of terms; `&`, `|` and `*` are
//! commutative (their operands are sorted) with their `0`, `1` and `u32::MAX`
//! identities (and `1 & b = b`, `(1 ^ b) & c = !b & c`, `!(1 ^ b) & c = b & c`
//! for 0/1 terms); `a & (u32::MAX ^ y)` is `a ^ (a & y)` and
//! `(u32::MAX ^ x) & (u32::MAX ^ y)` is `u32::MAX ^ x ^ y ^ (x & y)` when
//! `a`, `x` and `y` are leaves (AND-NOT, #760; [`term_range`] keeps
//! `u ^ (u & v) <=ᵤ u`, and `k ^ (k & v) <=ᵤ k` as its instance `u = k`);
//! `a | b` is `a ^ b` when no bit can be 1 in both
//! (`crate::backend_terms_bits::possible_bits`, #751); `a == b` is
//! `!(a ^ b)`; `a <ᵤ b` is `(!a) & b` when `term_max(b) <= 1` and `0 <ᵤ x`
//! is `!!x`; `not` strips zero-preserving
//! outer rotations (`rot(x, n)` and `k ^ rot(x, const)`); a shift by 32 or
//! more is 0 and by 0 is the word itself; a rotation by a constant is
//! canonicalized to a left rotation by 1..=31 and composed with an inner
//! constant rotation (cancelling mod 32). Constants fold by R-MIR's own
//! evaluation (`recant_mir::eval`).

use recant_mir::eval::{apply, eval};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};

/// A word, in normal form.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum T {
    /// A constant.
    Const(u32),
    /// An opaque word: a variable's word at the start of a step.
    Atom(u32),
    /// `k + Σ c·t`: no term a constant or a sum, sorted, no coefficient 0;
    /// not a lone term with coefficient 1 and k = 0.
    Sum(u32, Vec<(T, u32)>),
    /// `k ^ t1 ^ t2 ...`: no term a constant or an exclusive or, sorted,
    /// each once; not a lone term with k = 0.
    Xor(u32, Vec<T>),
    /// A binary operator of R-MIR other than `+`, `-`, `^` and `==` (its
    /// [`op_code`]), its operands sorted when it commutes.
    Bin(u8, Box<T>, Box<T>),
    /// `a == 0`, as 1 or 0.
    Not(Box<T>),
    /// A shift (left when `true`) by 1 to 31.
    Shift(bool, Box<T>, u32),
    /// A rotation (left when `true`) by the low 5 bits of the amount; a
    /// constant amount is always canonicalized to `left == true` with `1..=31`
    /// and composed with any inner constant rotation.
    Rot(bool, Box<T>, Box<T>),
}

/// The code of a binary operator in [`T::Bin`].
pub fn op_code(op: BinOp) -> u8 {
    match op {
        BinOp::Add => 0,
        BinOp::Sub => 1,
        BinOp::Xor => 2,
        BinOp::Eq => 3,
        BinOp::And => 4,
        BinOp::Or => 5,
        BinOp::Lt => 6,
        BinOp::Mul => 7,
    }
}

fn fold(op: BinOp, a: u32, b: u32) -> u32 {
    let e = Expr::Bin(op, Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b)));
    eval(&e, &|_| None).unwrap_or(0)
}

/// The constant and the coefficients of `t` as a sum.
fn linear(t: &T) -> (u32, Vec<(T, u32)>) {
    match t {
        T::Const(k) => (*k, Vec::new()),
        T::Sum(k, v) => (*k, v.clone()),
        _ => (0, vec![(t.clone(), 1)]),
    }
}

fn sum(k: u32, mut v: Vec<(T, u32)>) -> T {
    v.sort();
    let mut out: Vec<(T, u32)> = Vec::new();
    for (t, c) in v {
        match out.last_mut() {
            Some((u, d)) if *u == t => *d = d.wrapping_add(c),
            _ => out.push((t, c)),
        }
    }
    out.retain(|(_, c)| *c != 0);
    match (k, out.as_slice()) {
        (_, []) => T::Const(k),
        (0, [(t, 1)]) => t.clone(),
        _ => T::Sum(k, out),
    }
}

/// `a + b`.
pub fn add(a: &T, b: &T) -> T {
    let ((ka, mut va), (kb, vb)) = (linear(a), linear(b));
    va.extend(vb);
    sum(ka.wrapping_add(kb), va)
}

/// `c · a`.
pub fn scale(a: &T, c: u32) -> T {
    let (k, v) = linear(a);
    sum(
        k.wrapping_mul(c),
        v.into_iter().map(|(t, d)| (t, d.wrapping_mul(c))).collect(),
    )
}

/// `a ^ b`.
pub fn xor(a: &T, b: &T) -> T {
    let parts = |t: &T| match t {
        T::Const(k) => (*k, Vec::new()),
        T::Xor(k, v) => (*k, v.clone()),
        _ => (0, vec![t.clone()]),
    };
    let ((ka, mut va), (kb, vb)) = (parts(a), parts(b));
    va.extend(vb);
    va.sort();
    let mut out: Vec<T> = Vec::new();
    for t in va {
        if out.last() == Some(&t) {
            out.pop();
        } else {
            out.push(t);
        }
    }
    let k = ka ^ kb;
    match (k, out.as_slice()) {
        (_, []) => T::Const(k),
        (0, [t]) => t.clone(),
        _ => T::Xor(k, out),
    }
}

/// Unwrap an outer rotation (or `hi ^ rot(inner, k)`) when only testing `== 0`,
/// since rotation is a bijection preserving zero.
fn unrot_zero(t: &T) -> Option<T> {
    match t {
        T::Rot(_, inner, _) => Some((**inner).clone()),
        T::Xor(k, vs) if vs.len() == 1 => match &vs[0] {
            T::Rot(left, inner, n) => match n.as_ref() {
                T::Const(sh) => {
                    let k2 = if *left {
                        k.rotate_right(sh & 31)
                    } else {
                        k.rotate_left(sh & 31)
                    };
                    Some(xor(&T::Const(k2), inner))
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// `!a`: 1 when `a` is 0, else 0. Double negation `!!x` reduces to `x`
/// when `term_max(x) <= 1` (`x` is 0 or 1), and outer rotations strip under
/// zero-testing.
pub fn not(a: &T) -> T {
    if let Some(u) = unrot_zero(a) {
        return not(&u);
    }
    match a {
        T::Const(k) => T::Const(u32::from(*k == 0)),
        T::Not(inner) if term_max(inner) <= 1 => (**inner).clone(),
        _ => T::Not(Box::new(a.clone())),
    }
}

/// A constant or an atom, under `!` and shifts only: the operands the
/// AND-NOT rewrite of [`bin`] takes (#760).
fn is_leaf(t: &T) -> bool {
    match t {
        T::Const(_) | T::Atom(_) => true,
        T::Not(p) | T::Shift(_, p, _) => is_leaf(p),
        T::Sum(..) | T::Xor(..) | T::Bin(..) | T::Rot(..) => false,
    }
}

/// `a op b`.
pub fn bin(op: BinOp, a: &T, b: &T) -> T {
    match op {
        BinOp::Add => return add(a, b),
        BinOp::Sub => return add(a, &scale(b, u32::MAX)),
        BinOp::Xor => return xor(a, b),
        BinOp::Eq => return not(&xor(a, b)),
        _ => {}
    }
    if let (T::Const(x), T::Const(y)) = (a, b) {
        return T::Const(fold(op, *x, *y));
    }
    if op == BinOp::Lt {
        if term_max(b) <= 1 {
            return bin(BinOp::And, &not(a), b);
        }
        if *a == T::Const(0) {
            return not(&not(b));
        }
    }
    let (a, b) = match op {
        BinOp::Lt => (a, b),
        _ => (a.min(b), a.max(b)),
    };
    match op {
        BinOp::Mul => {
            if *a == T::Const(0) || *b == T::Const(0) {
                return T::Const(0);
            }
            if *a == T::Const(1) {
                return b.clone();
            }
            if *b == T::Const(1) {
                return a.clone();
            }
            if *a == T::Const(u32::MAX) {
                return scale(b, u32::MAX);
            }
            if *b == T::Const(u32::MAX) {
                return scale(a, u32::MAX);
            }
        }
        BinOp::Or => {
            if *a == T::Const(0) {
                return b.clone();
            }
            if *b == T::Const(0) {
                return a.clone();
            }
            if *a == T::Const(u32::MAX) || *b == T::Const(u32::MAX) {
                return T::Const(u32::MAX);
            }
            if crate::backend_terms_bits::possible_bits(a)
                & crate::backend_terms_bits::possible_bits(b)
                == 0
            {
                return xor(a, b);
            }
        }
        BinOp::And => {
            if *a == T::Const(0) || *b == T::Const(0) {
                return T::Const(0);
            }
            if *a == T::Const(u32::MAX) {
                return b.clone();
            }
            if *b == T::Const(u32::MAX) {
                return a.clone();
            }
            if *a == T::Const(1) && term_max(b) <= 1 {
                return b.clone();
            }
            if *b == T::Const(1) && term_max(a) <= 1 {
                return a.clone();
            }
            let neg_bool = |t: &T| match t {
                T::Sum(..) => {
                    let c = scale(t, u32::MAX);
                    (term_max(&c) <= 1).then_some(c)
                }
                _ => None,
            };
            match (neg_bool(a), neg_bool(b)) {
                (Some(c), None) => return bin(BinOp::Mul, &c, b),
                (None, Some(c)) => return bin(BinOp::Mul, &c, a),
                _ => {}
            }
            let bool_xor1 = |vs: &[T]| -> Option<T> {
                (!vs.is_empty() && vs.iter().all(|v| term_max(v) <= 1)).then(|| {
                    if vs.len() == 1 {
                        vs[0].clone()
                    } else {
                        T::Xor(0, vs.to_vec())
                    }
                })
            };
            let norm_bool_and = |t: &T| match t {
                T::Xor(1, vs) => bool_xor1(vs).map(|base| not(&base)),
                T::Not(inner) => match inner.as_ref() {
                    T::Xor(1, vs) => bool_xor1(vs),
                    _ => None,
                },
                _ => None,
            };
            if term_max(b) <= 1
                && let Some(na) = norm_bool_and(a)
            {
                return bin(BinOp::And, &na, b);
            }
            if term_max(a) <= 1
                && let Some(nb) = norm_bool_and(b)
            {
                return bin(BinOp::And, a, &nb);
            }
            // AND-NOT (#760): `a & (u32::MAX ^ y) = a ^ (a & y)`, and
            // `(MAX ^ x) & (MAX ^ y) = MAX ^ x ^ y ^ (x & y)`, only over
            // leaves ([`is_leaf`]): a rewritten result is an exclusive or,
            // never a leaf, so a chain of AND-NOTs rewrites once and its
            // term stays linear in the chain.
            let strip_not = |t: &T| match t {
                T::Xor(u32::MAX, vs) if !vs.is_empty() => Some(xor(t, &T::Const(u32::MAX))),
                _ => None,
            };
            match (strip_not(a), strip_not(b)) {
                (Some(ya), Some(yb)) if is_leaf(&ya) && is_leaf(&yb) => {
                    return xor(
                        &T::Const(u32::MAX),
                        &xor(&ya, &xor(&yb, &bin(BinOp::And, &ya, &yb))),
                    );
                }
                (Some(ya), None) if is_leaf(b) => return xor(b, &bin(BinOp::And, &ya, b)),
                (None, Some(yb)) if is_leaf(a) => return xor(a, &bin(BinOp::And, a, &yb)),
                _ => {}
            }
        }
        _ => {}
    }
    T::Bin(op_code(op), Box::new(a.clone()), Box::new(b.clone()))
}

/// `a << k` or `a >> k`.
pub fn shift(op: ShiftOp, a: &T, k: u32) -> T {
    match (a, k) {
        (_, 32..) => T::Const(0),
        (_, 0) => a.clone(),
        (T::Const(x), _) => {
            let e = Expr::Shift(op, Box::new(Expr::Lit(*x)), k);
            T::Const(eval(&e, &|_| None).unwrap_or(0))
        }
        _ => T::Shift(op == ShiftOp::Left, Box::new(a.clone()), k),
    }
}

/// `h op k` for an update operator.
pub fn update(op: UpdateOp, h: &T, k: &T) -> T {
    let left = match op {
        UpdateOp::Add => return add(h, k),
        UpdateOp::Sub => return add(h, &scale(k, u32::MAX)),
        UpdateOp::Xor => return xor(h, k),
        UpdateOp::Rotl => true,
        UpdateOp::Rotr => false,
    };
    match (h, k) {
        (T::Const(x), T::Const(n)) => T::Const(apply(op, *x, *n)),
        (_, T::Const(n)) => {
            let sh = (if left { *n } else { n.wrapping_neg() }) & 31;
            if sh == 0 {
                return h.clone();
            }
            if let T::Rot(true, inner, prev) = h
                && let T::Const(m) = prev.as_ref()
            {
                let total = m.wrapping_add(sh) & 31;
                return if total == 0 {
                    (**inner).clone()
                } else {
                    T::Rot(true, inner.clone(), Box::new(T::Const(total)))
                };
            }
            T::Rot(true, Box::new(h.clone()), Box::new(T::Const(sh)))
        }
        _ => T::Rot(left, Box::new(h.clone()), Box::new(k.clone())),
    }
}

/// The term of `e`, each value read by `read` (`None` when one is not
/// there).
pub fn expr(e: &Expr, read: &dyn Fn(Value) -> Option<T>) -> Option<T> {
    Some(match e {
        Expr::Lit(k) => T::Const(*k),
        Expr::Val(v) => read(*v)?,
        Expr::Bin(op, a, b) => bin(*op, &expr(a, read)?, &expr(b, read)?),
        Expr::Not(a) => not(&expr(a, read)?),
        Expr::Shift(op, a, k) => shift(*op, &expr(a, read)?, *k),
    })
}

/// `t` as an R-MIR expression over its atoms (atom i is `Value(i)`), so
/// that a side encodes it with R-MIR's own words (#358); `None` for a
/// rotation, which is an update and no expression.
pub fn to_expr(t: &T) -> Option<Expr> {
    let b = |e: Expr| Box::new(e);
    let chain = |op: BinOp, k: u32, es: Vec<Expr>| {
        es.into_iter()
            .fold(Expr::Lit(k), |acc, e| Expr::Bin(op, b(acc), b(e)))
    };
    Some(match t {
        T::Const(k) => Expr::Lit(*k),
        T::Atom(i) => Expr::Val(Value(*i)),
        T::Sum(k, v) => {
            let terms = v
                .iter()
                .map(|(x, c)| Some(Expr::Bin(BinOp::Mul, b(Expr::Lit(*c)), b(to_expr(x)?))))
                .collect::<Option<Vec<_>>>()?;
            chain(BinOp::Add, *k, terms)
        }
        T::Xor(k, v) => chain(
            BinOp::Xor,
            *k,
            v.iter().map(to_expr).collect::<Option<Vec<_>>>()?,
        ),
        T::Bin(code, x, y) => {
            let ops = [
                BinOp::Add,
                BinOp::Sub,
                BinOp::Xor,
                BinOp::Eq,
                BinOp::And,
                BinOp::Or,
                BinOp::Lt,
                BinOp::Mul,
            ];
            let op = *ops.iter().find(|o| op_code(**o) == *code)?;
            Expr::Bin(op, b(to_expr(x)?), b(to_expr(y)?))
        }
        T::Not(x) => Expr::Not(b(to_expr(x)?)),
        T::Shift(left, x, k) => {
            let op = match left {
                true => ShiftOp::Left,
                false => ShiftOp::Right,
            };
            Expr::Shift(op, b(to_expr(x)?), *k)
        }
        T::Rot(..) => return None,
    })
}

/// Smallest `2^k - 1` mask at least `m` (`0` for `0`).
pub(crate) fn bit_mask(m: u32) -> u32 {
    match m {
        0 => 0,
        _ => u32::MAX >> m.leading_zeros(),
    }
}

/// Conservative unsigned `(min, max)` interval of canonical term `t` (#490).
pub fn term_range(t: &T) -> (u32, u32) {
    let (lo, hi, _) = crate::backend_terms_bits::term_bounds(t);
    (lo, hi)
}

/// Conservative unsigned `(min, max)` interval from arithmetic/bitwise structure
/// alone, paired with child bounds in `backend_terms_bits::term_bounds`.
pub(crate) fn term_range_step(t: &T, child: impl Fn(&T) -> (u32, u32, u32)) -> (u32, u32) {
    let range = |x: &T| {
        let (lo, hi, _) = child(x);
        (lo, hi)
    };
    let max_of = |x: &T| child(x).1;
    match t {
        T::Const(k) => (*k, *k),
        T::Atom(_) | T::Rot(..) => (0, u32::MAX),
        T::Not(_) => (0, 1),
        T::Shift(_, _, 32..) => (0, 0),
        T::Shift(false, a, k) => {
            let (lo, hi) = range(a);
            (lo >> k, hi >> k)
        }
        T::Shift(true, a, k) => {
            let (lo, hi) = range(a);
            let max = u64::from(hi) << k;
            if max <= u64::from(u32::MAX) {
                (lo << k, max as u32)
            } else {
                (0, u32::MAX)
            }
        }
        T::Xor(k, ts) => {
            let mut hi = ts
                .iter()
                .fold(bit_mask(*k), |acc, x| acc | bit_mask(max_of(x)));
            let and_of = |t: &T, u: &T| matches!(t, T::Bin(4, p, q) if **p == *u || **q == *u);
            match (*k, ts.as_slice()) {
                (0, [u, v]) => {
                    if and_of(v, u) {
                        hi = hi.min(max_of(u));
                    }
                    if and_of(u, v) {
                        hi = hi.min(max_of(v));
                    }
                }
                (_, [t]) if *k != 0 && and_of(t, &T::Const(*k)) => hi = hi.min(*k),
                _ => {}
            }
            (0, hi)
        }
        T::Sum(k, ts) => {
            let (mut pmin, mut pmax) = (0i128, 0i128);
            let (mut nmin, mut nmax) = (0i128, 0i128);
            for (x, c) in ts {
                let (lo, hi) = range(x);
                if *c <= i32::MAX as u32 {
                    let w = i128::from(*c);
                    pmin = match pmin.checked_add(w * i128::from(lo)) {
                        Some(v) => v,
                        None => return (0, u32::MAX),
                    };
                    pmax = match pmax.checked_add(w * i128::from(hi)) {
                        Some(v) => v,
                        None => return (0, u32::MAX),
                    };
                } else {
                    let w = i128::from(c.wrapping_neg());
                    nmin = match nmin.checked_add(w * i128::from(lo)) {
                        Some(v) => v,
                        None => return (0, u32::MAX),
                    };
                    nmax = match nmax.checked_add(w * i128::from(hi)) {
                        Some(v) => v,
                        None => return (0, u32::MAX),
                    };
                }
            }
            if let (Some(base_lo), Some(pspan), Some(nspan)) = (
                i128::from(*k)
                    .checked_add(pmin)
                    .and_then(|v| v.checked_sub(nmax)),
                pmax.checked_sub(pmin),
                nmax.checked_sub(nmin),
            ) && let Some(span) = pspan.checked_add(nspan)
            {
                let lo = base_lo.rem_euclid(1i128 << 32);
                if let Some(hi) = lo.checked_add(span)
                    && hi <= i128::from(u32::MAX)
                {
                    return (lo as u32, hi as u32);
                }
            }
            (0, u32::MAX)
        }
        T::Bin(4, a, b) => {
            let ((_, ma), (_, mb)) = (range(a), range(b));
            (0, (bit_mask(ma) & bit_mask(mb)).min(ma).min(mb))
        }
        T::Bin(5, a, b) => {
            let ((_, ma), (_, mb)) = (range(a), range(b));
            (0, bit_mask(ma) | bit_mask(mb))
        }
        T::Bin(6, _, _) => (0, 1),
        T::Bin(7, a, b) => {
            let ((la, ha), (lb, hb)) = (range(a), range(b));
            let hi = u64::from(ha) * u64::from(hb);
            if hi <= u64::from(u32::MAX) {
                ((u64::from(la) * u64::from(lb)) as u32, hi as u32)
            } else {
                (0, u32::MAX)
            }
        }
        T::Bin(..) => (0, u32::MAX),
    }
}

/// Conservative unsigned upper bound of canonical term `t` (#490).
pub fn term_max(t: &T) -> u32 {
    term_range(t).1
}
