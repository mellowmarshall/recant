//! PISA-T words in QF_BV: a register or memory word is a constant or a
//! defined 32-bit term, read from the instruction table of
//! `spec/isa/README.md` and the definitions of `spec/isa/isa.bend`
//! (`apply`, `unapply`, `ltu`, `rotlk`, `shlk`), not from the emulator's
//! code. Constants fold, so the words the control flow reads (BR, the link
//! register, the stack pointer, the immediates) stay constants and the PC
//! stays a known index; a word built from the start store is a term.
//!
//! A word known to be 0 or 1 (`SLTUX` into a zero register, or a copy of
//! one) carries the `Bool` that it is 1, so a `MAC` by it is the choice
//! `ite(flag, other, 0)`, as the R-MIR encoding writes a product by a
//! compare (crate `rmir_word`): the same word without a multiplier.

use crate::smtlib::{Script, Sort, app, eq, ite, lit, mul, not};

/// A word of the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    /// A known constant.
    C(u32),
    /// A term of sort `(_ BitVec 32)`: a declared or defined name.
    T(String),
}

impl Val {
    /// The SMT-LIB2 text of the word.
    pub fn term(&self) -> String {
        match self {
            Val::C(v) => lit(32, u64::from(*v)),
            Val::T(t) => t.clone(),
        }
    }
}

/// A condition: known, or a `Bool` term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    /// Known.
    K(bool),
    /// A `Bool` term.
    S(String),
}

impl Cond {
    /// The SMT-LIB2 text of the condition.
    pub fn term(&self) -> String {
        match self {
            Cond::K(b) => b.to_string(),
            Cond::S(t) => t.clone(),
        }
    }

    /// The negation.
    pub fn not(&self) -> Cond {
        match self {
            Cond::K(b) => Cond::K(!b),
            Cond::S(t) => Cond::S(not(t)),
        }
    }
}

/// The binary operations of the plain instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    /// `+` mod 2^32.
    Add,
    /// `-` mod 2^32.
    Sub,
    /// `^`.
    Xor,
    /// `&`.
    And,
    /// `|`.
    Or,
    /// `·`, the low 32 bits.
    Mul,
    /// `<ᵤ` as 1 or 0 (`ltu`).
    Ltu,
}

/// Defines words in a script, folding constants, and keeps the 0-or-1
/// flags.
pub struct Words<'s> {
    /// The script.
    pub s: &'s mut Script,
    flags: std::collections::HashMap<String, String>,
}

impl<'s> Words<'s> {
    /// Words defined in `s`.
    pub fn new(s: &'s mut Script) -> Self {
        Words {
            s,
            flags: Default::default(),
        }
    }

    fn def(&mut self, term: &str) -> Val {
        Val::T(self.s.define("p", Sort::Bv(32), term))
    }

    /// A fresh `Bool` name for `term` (a known condition stays known).
    pub fn guard(&mut self, c: &Cond) -> Cond {
        match c {
            Cond::K(_) => c.clone(),
            Cond::S(t) => Cond::S(self.s.define("q", Sort::Bool, t)),
        }
    }

    /// The `Bool` that `v` is 1, when `v` is known to be 0 or 1.
    fn flag(&self, v: &Val) -> Option<String> {
        match v {
            Val::C(0) => Some("false".to_string()),
            Val::C(1) => Some("true".to_string()),
            Val::C(_) => None,
            Val::T(t) => self.flags.get(t).cloned(),
        }
    }

    /// `a op b`.
    pub fn bin(&mut self, op: Bin, a: &Val, b: &Val) -> Val {
        use Val::C;
        match (op, a, b) {
            (Bin::Add, C(x), C(y)) => C(x.wrapping_add(*y)),
            (Bin::Sub, C(x), C(y)) => C(x.wrapping_sub(*y)),
            (Bin::Xor, C(x), C(y)) => C(x ^ y),
            (Bin::And, C(x), C(y)) => C(x & y),
            (Bin::Or, C(x), C(y)) => C(x | y),
            (Bin::Mul, C(x), C(y)) => C(x.wrapping_mul(*y)),
            (Bin::Ltu, C(x), C(y)) => C(u32::from(x < y)),
            (Bin::Add | Bin::Xor | Bin::Or, C(0), v)
            | (Bin::Add | Bin::Sub | Bin::Xor | Bin::Or, v, C(0)) => v.clone(),
            (Bin::And | Bin::Mul, C(0), _) | (Bin::And | Bin::Mul, _, C(0)) => C(0),
            (Bin::Ltu, _, C(0)) => C(0),
            (Bin::Mul, x, y) => match (self.flag(x), self.flag(y)) {
                (Some(f), _) => self.def(&ite(&f, &y.term(), &lit(32, 0))),
                (_, Some(f)) => self.def(&ite(&f, &x.term(), &lit(32, 0))),
                _ => self.def(&mul(32, &x.term(), &y.term())),
            },
            (Bin::Ltu, x, y) => {
                let c = app("bvult", &[&x.term(), &y.term()]);
                let w = self.def(&ite(&c, &lit(32, 1), &lit(32, 0)));
                if let Val::T(n) = &w {
                    self.flags.insert(n.clone(), c);
                }
                w
            }
            (op, x, y) => {
                let f = match op {
                    Bin::Add => "bvadd",
                    Bin::Sub => "bvsub",
                    Bin::Xor => "bvxor",
                    Bin::And => "bvand",
                    _ => "bvor",
                };
                self.def(&app(f, &[&x.term(), &y.term()]))
            }
        }
    }

    /// `ite(g, a, b)`: two paths' words joined on the first path's guard
    /// `g`; the join of two flags is a flag. (`d ^= v` into a zero register
    /// folds to `v` itself, so it keeps `v`'s flag with no work.)
    pub fn merge(&mut self, g: &str, a: &Val, b: &Val) -> Val {
        if a == b {
            return a.clone();
        }
        let w = self.def(&ite(g, &a.term(), &b.term()));
        if let (Some(fa), Some(fb), Val::T(n)) = (self.flag(a), self.flag(b), &w) {
            self.flags.insert(n.clone(), ite(g, &fa, &fb));
        }
        w
    }

    /// `-v` mod 2^32.
    pub fn neg(&mut self, v: &Val) -> Val {
        match v {
            Val::C(x) => Val::C(x.wrapping_neg()),
            Val::T(t) => self.def(&app("bvneg", &[t])),
        }
    }

    /// `v << k` (`left`) or `v >> k` (logical), `k` < 32 (`shlk`, `shrk`).
    pub fn shift(&mut self, v: &Val, left: bool, k: u32) -> Val {
        match (v, left) {
            (_, _) if k == 0 => v.clone(),
            (Val::C(x), true) => Val::C(x << k),
            (Val::C(x), false) => Val::C(x >> k),
            (Val::T(t), true) => self.def(&app("bvshl", &[t, &lit(32, u64::from(k))])),
            (Val::T(t), false) => self.def(&app("bvlshr", &[t, &lit(32, u64::from(k))])),
        }
    }

    /// `v` rotated left (`left`) or right by `k` < 32 (`rotlk`, `rotrk`).
    pub fn rotate(&mut self, v: &Val, left: bool, k: u32) -> Val {
        match (v, left) {
            (_, _) if k == 0 => v.clone(),
            (Val::C(x), true) => Val::C(x.rotate_left(k)),
            (Val::C(x), false) => Val::C(x.rotate_right(k)),
            (Val::T(t), true) => self.def(&format!("((_ rotate_left {k}) {t})")),
            (Val::T(t), false) => self.def(&format!("((_ rotate_right {k}) {t})")),
        }
    }

    /// `v ≠ 0` (`nonzero`).
    pub fn nonzero(&self, v: &Val) -> Cond {
        match v {
            Val::C(x) => Cond::K(*x != 0),
            Val::T(t) => Cond::S(not(&eq(t, &lit(32, 0)))),
        }
    }

    /// `v > 0` signed (`gtz`).
    pub fn gtz(&self, v: &Val) -> Cond {
        match v {
            Val::C(x) => Cond::K((*x as i32) > 0),
            Val::T(t) => Cond::S(app("bvsgt", &[t, &lit(32, 0)])),
        }
    }

    /// `ite(c, a, b)` for a condition.
    pub fn choose(&mut self, c: &Cond, a: &Val, b: &Val) -> Val {
        match c {
            Cond::K(true) => a.clone(),
            Cond::K(false) => b.clone(),
            Cond::S(t) => self.merge(&t.clone(), a, b),
        }
    }
}
