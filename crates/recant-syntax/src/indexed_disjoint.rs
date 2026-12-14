use recant_ast::ast::{BinOp, Expr, ExprKind, Lane, ShiftOp};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn disjoint(lhs: &Expr, rhs: &Expr) -> bool {
    let a = canonical(lhs);
    let b = canonical(rhs);
    let aff_a = Affine::from_atom(&a);
    let aff_b = Affine::from_atom(&b);
    if affine_disjoint(&aff_a, &aff_b) {
        return true;
    }
    if XorForm::from_atom(&a).disjoint(&XorForm::from_atom(&b)) {
        return true;
    }
    let bits_a = KnownBits::from_atom(&a).meet(aff_a.known_bits());
    let bits_b = KnownBits::from_atom(&b).meet(aff_b.known_bits());
    bits_a.disjoint(bits_b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpKey(BinOp);

impl Ord for OpKey {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.0 as u8).cmp(&(other.0 as u8))
    }
}

impl PartialOrd for OpKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShiftKey(ShiftOp);

impl Ord for ShiftKey {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.0 as u8).cmp(&(other.0 as u8))
    }
}

impl PartialOrd for ShiftKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Atom {
    Lit(u32),
    Var(String),
    Bin(OpKey, Box<Atom>, Box<Atom>),
    Not(Box<Atom>),
    Shift(ShiftKey, Box<Atom>, u32),
    Wide(Lane, Box<[Atom; 4]>),
}

fn canonical(expr: &Expr) -> Atom {
    match &expr.kind {
        ExprKind::Lit(v) => Atom::Lit(*v),
        ExprKind::Var(n) => Atom::Var(n.text.clone()),
        ExprKind::Not(a) => match canonical(a) {
            Atom::Lit(v) => Atom::Lit(u32::from(v == 0)),
            other => Atom::Not(Box::new(other)),
        },
        ExprKind::Shift(op, a, k) => canonical_shift(*op, canonical(a), *k),
        ExprKind::Bin(op, a, b) => canonical_bin(*op, canonical(a), canonical(b)),
        ExprKind::Wide(lane, args) => {
            let args = args.each_ref().map(canonical);
            let words = args.each_ref().map(|a| match a {
                Atom::Lit(v) => Some(*v),
                _ => None,
            });
            match words.into_iter().collect::<Option<Vec<u32>>>() {
                Some(w) if let Some(v) = lane.word([w[0], w[1], w[2], w[3]]) => Atom::Lit(v),
                _ => Atom::Wide(*lane, Box::new(args)),
            }
        }
    }
}

fn canonical_shift(op: ShiftOp, a: Atom, k: u32) -> Atom {
    if k == 0 {
        return a;
    }
    if k >= 32 {
        return Atom::Lit(0);
    }
    if let Atom::Lit(v) = a {
        return Atom::Lit(match op {
            ShiftOp::Left => v << k,
            ShiftOp::Right => v >> k,
        });
    }
    Atom::Shift(ShiftKey(op), Box::new(a), k)
}

fn canonical_bin(op: BinOp, mut a: Atom, mut b: Atom) -> Atom {
    if let (Atom::Lit(av), Atom::Lit(bv)) = (&a, &b)
        && let Some(folded) = op.word(*av, *bv)
    {
        return Atom::Lit(folded);
    }
    if let Atom::Lit(k) = b {
        match op {
            BinOp::Shl => return canonical_shift(ShiftOp::Left, a, k),
            BinOp::Shr => return canonical_shift(ShiftOp::Right, a, k),
            BinOp::Sar if k == 0 => return a,
            _ => {}
        }
    }
    if matches!(
        op,
        BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Eq
    ) && a > b
    {
        std::mem::swap(&mut a, &mut b);
    }
    match (op, &a, &b) {
        (BinOp::Add | BinOp::Xor | BinOp::Or, Atom::Lit(0), _) => b,
        (BinOp::Add | BinOp::Sub | BinOp::Xor | BinOp::Or, _, Atom::Lit(0)) => a,
        (BinOp::Mul | BinOp::And, Atom::Lit(0), _) | (BinOp::Mul | BinOp::And, _, Atom::Lit(0)) => {
            Atom::Lit(0)
        }
        (BinOp::Mul, Atom::Lit(1), _) => b,
        (BinOp::Mul, _, Atom::Lit(1)) => a,
        (BinOp::And, Atom::Lit(u32::MAX), _) => b,
        (BinOp::And, _, Atom::Lit(u32::MAX)) => a,
        (BinOp::Or, Atom::Lit(u32::MAX), _) | (BinOp::Or, _, Atom::Lit(u32::MAX)) => {
            Atom::Lit(u32::MAX)
        }
        (BinOp::Sub | BinOp::Xor | BinOp::Lt, x, y) if x == y => Atom::Lit(0),
        (BinOp::Eq, x, y) if x == y => Atom::Lit(1),
        (BinOp::And | BinOp::Or, x, y) if x == y => a,
        _ => Atom::Bin(OpKey(op), Box::new(a), Box::new(b)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Affine {
    offset: u32,
    terms: BTreeMap<Atom, u32>,
}

impl Affine {
    fn constant(offset: u32) -> Self {
        Self {
            offset,
            terms: BTreeMap::new(),
        }
    }

    fn term(atom: Atom) -> Self {
        match atom {
            Atom::Lit(v) => Self::constant(v),
            other => Self {
                offset: 0,
                terms: BTreeMap::from([(other, 1)]),
            },
        }
    }

    fn from_atom(atom: &Atom) -> Self {
        match atom {
            Atom::Lit(v) => Self::constant(*v),
            Atom::Bin(OpKey(BinOp::Add), a, b) => Self::from_atom(a).add(Self::from_atom(b)),
            Atom::Bin(OpKey(BinOp::Sub), a, b) => Self::from_atom(a).sub(Self::from_atom(b)),
            Atom::Bin(OpKey(BinOp::Mul), a, b) => {
                let (la, lb) = (Self::from_atom(a), Self::from_atom(b));
                if la.terms.is_empty() {
                    lb.scale(la.offset)
                } else if lb.terms.is_empty() {
                    la.scale(lb.offset)
                } else {
                    Self::term(atom.clone())
                }
            }
            Atom::Shift(ShiftKey(ShiftOp::Left), a, k) => {
                if *k >= 32 {
                    Self::constant(0)
                } else {
                    Self::from_atom(a).scale(1u32 << *k)
                }
            }
            Atom::Bin(OpKey(BinOp::Shl), a, b) => {
                let lb = Self::from_atom(b);
                if lb.terms.is_empty() {
                    if lb.offset >= 32 {
                        Self::constant(0)
                    } else {
                        Self::from_atom(a).scale(1u32 << lb.offset)
                    }
                } else {
                    Self::term(atom.clone())
                }
            }
            Atom::Bin(OpKey(BinOp::Xor), a, b) => {
                let (la, lb) = (Self::from_atom(a), Self::from_atom(b));
                if la.terms.is_empty() && la.offset == 0 {
                    lb
                } else if lb.terms.is_empty() && lb.offset == 0 {
                    la
                } else if la == lb {
                    Self::constant(0)
                } else {
                    Self::term(atom.clone())
                }
            }
            _ => Self::term(atom.clone()),
        }
    }

    fn add(mut self, rhs: Self) -> Self {
        self.offset = self.offset.wrapping_add(rhs.offset);
        for (atom, coeff) in rhs.terms {
            let next = self
                .terms
                .get(&atom)
                .copied()
                .unwrap_or(0)
                .wrapping_add(coeff);
            if next == 0 {
                self.terms.remove(&atom);
            } else {
                self.terms.insert(atom, next);
            }
        }
        self
    }

    fn sub(self, mut rhs: Self) -> Self {
        rhs.offset = rhs.offset.wrapping_neg();
        for coeff in rhs.terms.values_mut() {
            *coeff = coeff.wrapping_neg();
        }
        self.add(rhs)
    }

    fn scale(mut self, k: u32) -> Self {
        if k == 0 {
            return Self::constant(0);
        }
        self.offset = self.offset.wrapping_mul(k);
        self.terms.retain(|_, coeff| {
            *coeff = coeff.wrapping_mul(k);
            *coeff != 0
        });
        self
    }

    fn coeff_gcd_tz(&self) -> u32 {
        self.terms
            .values()
            .fold(0u32, |acc, &c| acc | c)
            .trailing_zeros()
    }

    fn known_bits(&self) -> KnownBits {
        let mask = low_bits_mask(self.coeff_gcd_tz());
        KnownBits {
            zero: (!self.offset) & mask,
            one: self.offset & mask,
        }
    }
}

fn low_bits_mask(bits: u32) -> u32 {
    u32::MAX.checked_shr(32 - bits).unwrap_or(0)
}

fn affine_disjoint(lhs: &Affine, rhs: &Affine) -> bool {
    let diff = lhs.clone().sub(rhs.clone());
    (diff.offset & low_bits_mask(diff.coeff_gcd_tz())) != 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct XorForm {
    mask: u32,
    terms: BTreeSet<Affine>,
}

impl XorForm {
    fn constant(mask: u32) -> Self {
        Self {
            mask,
            terms: BTreeSet::new(),
        }
    }

    fn from_atom(atom: &Atom) -> Self {
        match atom {
            Atom::Lit(v) => Self::constant(*v),
            Atom::Bin(OpKey(BinOp::Xor), a, b) => Self::from_atom(a).xor(Self::from_atom(b)),
            _ => {
                let aff = Affine::from_atom(atom);
                if aff.terms.is_empty() {
                    Self::constant(aff.offset)
                } else {
                    Self {
                        mask: 0,
                        terms: BTreeSet::from([aff]),
                    }
                }
            }
        }
    }

    fn xor(mut self, rhs: Self) -> Self {
        self.mask ^= rhs.mask;
        for term in rhs.terms {
            if !self.terms.remove(&term) {
                self.terms.insert(term);
            }
        }
        self
    }

    fn disjoint(&self, other: &Self) -> bool {
        self.terms == other.terms && self.mask != other.mask
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KnownBits {
    zero: u32,
    one: u32,
}

impl KnownBits {
    const UNKNOWN: Self = Self { zero: 0, one: 0 };
    const BOOL: Self = Self {
        zero: !1u32,
        one: 0,
    };

    fn constant(v: u32) -> Self {
        Self { zero: !v, one: v }
    }

    fn as_const(self) -> Option<u32> {
        ((self.zero | self.one) == u32::MAX).then_some(self.one)
    }

    fn meet(self, other: Self) -> Self {
        let (zero, one) = (self.zero | other.zero, self.one | other.one);
        if (zero & one) == 0 {
            Self { zero, one }
        } else {
            self
        }
    }

    fn disjoint(self, other: Self) -> bool {
        ((self.one & other.zero) | (self.zero & other.one)) != 0
    }

    fn from_atom(atom: &Atom) -> Self {
        match atom {
            Atom::Lit(v) => Self::constant(*v),
            Atom::Var(_) | Atom::Wide(..) => Self::UNKNOWN,
            Atom::Not(a) => Self::from_atom(a).logical_not(),
            Atom::Shift(ShiftKey(ShiftOp::Left), a, k) => Self::from_atom(a).shl(*k),
            Atom::Shift(ShiftKey(ShiftOp::Right), a, k) => Self::from_atom(a).shr(*k),
            Atom::Bin(OpKey(op), a, b) => {
                let (ka, kb) = (Self::from_atom(a), Self::from_atom(b));
                if let (Some(av), Some(bv)) = (ka.as_const(), kb.as_const())
                    && let Some(v) = op.word(av, bv)
                {
                    return Self::constant(v);
                }
                match op {
                    BinOp::Add if a == b => ka.shl(1),
                    BinOp::Add => ka.add_carry(kb, 0),
                    BinOp::Sub if a == b => Self::constant(0),
                    BinOp::Sub => ka.add_carry(
                        Self {
                            zero: kb.one,
                            one: kb.zero,
                        },
                        1,
                    ),
                    BinOp::Mul => ka.mul(kb),
                    BinOp::And => Self {
                        zero: ka.zero | kb.zero,
                        one: ka.one & kb.one,
                    },
                    BinOp::Or => Self {
                        zero: ka.zero & kb.zero,
                        one: ka.one | kb.one,
                    },
                    BinOp::Xor if a == b => Self::constant(0),
                    BinOp::Xor => Self {
                        zero: (ka.zero & kb.zero) | (ka.one & kb.one),
                        one: (ka.one & kb.zero) | (ka.zero & kb.one),
                    },
                    BinOp::Shl => kb.as_const().map_or(Self::UNKNOWN, |k| ka.shl(k)),
                    BinOp::Shr => kb.as_const().map_or(Self::UNKNOWN, |k| ka.shr(k)),
                    BinOp::Sar => kb.as_const().map_or(Self::UNKNOWN, |k| ka.sar(k)),
                    BinOp::Eq if a == b => Self::constant(1),
                    BinOp::Eq if ka.disjoint(kb) => Self::constant(0),
                    BinOp::Lt if a == b => Self::constant(0),
                    BinOp::Eq | BinOp::Lt => Self::BOOL,
                    BinOp::Div => kb
                        .as_const()
                        .filter(|&k| k.is_power_of_two())
                        .map_or(Self::UNKNOWN, |k| ka.shr(k.trailing_zeros())),
                    BinOp::Rem => kb
                        .as_const()
                        .filter(|&k| k > 0)
                        .map_or(Self::UNKNOWN, |k| ka.rem_const(k)),
                    BinOp::SDiv | BinOp::SRem => Self::UNKNOWN,
                }
            }
        }
    }

    fn logical_not(self) -> Self {
        if self.one != 0 {
            Self::constant(0)
        } else if self.zero == u32::MAX {
            Self::constant(1)
        } else {
            Self::BOOL
        }
    }

    fn shl(self, k: u32) -> Self {
        if k >= 32 {
            return Self::constant(0);
        }
        Self {
            zero: (self.zero << k) | low_bits_mask(k),
            one: self.one << k,
        }
    }

    fn shr(self, k: u32) -> Self {
        if k >= 32 {
            return Self::constant(0);
        }
        let high_zeros = u32::MAX.checked_shl(32 - k).unwrap_or(0);
        Self {
            zero: (self.zero >> k) | high_zeros,
            one: self.one >> k,
        }
    }

    fn sar(self, k: u32) -> Self {
        let s = k.min(31);
        let high_mask = u32::MAX.checked_shl(32 - s).unwrap_or(0);
        Self {
            zero: (self.zero >> s)
                | if (self.zero & 0x8000_0000) != 0 {
                    high_mask
                } else {
                    0
                },
            one: (self.one >> s)
                | if (self.one & 0x8000_0000) != 0 {
                    high_mask
                } else {
                    0
                },
        }
    }

    fn add_carry(self, rhs: Self, carry_in: u32) -> Self {
        let (a_max, b_max) = (!self.zero, !rhs.zero);
        let min_sum = self.one.wrapping_add(rhs.one).wrapping_add(carry_in);
        let max_sum = a_max.wrapping_add(b_max).wrapping_add(carry_in);
        let min_carry = min_sum ^ self.one ^ rhs.one;
        let max_carry = max_sum ^ a_max ^ b_max;
        let known = !(!(self.zero | self.one) | !(rhs.zero | rhs.one) | (min_carry ^ max_carry));
        Self {
            zero: (!min_sum) & known,
            one: min_sum & known,
        }
    }

    fn mul(self, rhs: Self) -> Self {
        let (tz_a, tz_b) = (self.zero.trailing_ones(), rhs.zero.trailing_ones());
        let tz = tz_a.saturating_add(tz_b).min(32);
        let one = if tz_a < 32
            && tz_b < 32
            && tz < 32
            && ((self.one >> tz_a) & 1) == 1
            && ((rhs.one >> tz_b) & 1) == 1
        {
            1u32 << tz
        } else {
            0
        };
        Self {
            zero: low_bits_mask(tz),
            one,
        }
    }

    fn rem_const(self, k: u32) -> Self {
        if k.is_power_of_two() {
            let mask = k - 1;
            return Self {
                zero: self.zero | !mask,
                one: self.one & mask,
            };
        }
        let max_rem = k - 1;
        let mask = u32::MAX.checked_shr(max_rem.leading_zeros()).unwrap_or(0);
        Self {
            zero: !mask,
            one: 0,
        }
    }
}
