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
//!
//! **Undone steps fold.** The same term is defined once, and a step that
//! undoes an earlier one gives back the earlier word itself: (x + y) − y =
//! x, (x − y) + y = x, (x ^ y) ^ y = x, −(−x) = x, a rotation back, and the
//! `NEG; MAC; NEG` inverse of `MAC`, −(x + p) + p = −x, and run backward,
//! −(x − p) − p = −x. Each is an identity
//! of words mod 2^32, so the terms mean what they did; but a register that
//! code uncomputes is the constant 0 again, not a term equal to 0, so a
//! compare later computed into it keeps its flag. And `v <ᵤ 1` is written
//! `v = 0`, or `a = k` when `v` is `a ^ k`: the `==` of the source as the
//! R-MIR encoding writes it.

use crate::smtlib::{Script, Sort, app, eq, ite, lit, mul, not};
use std::collections::HashMap;

/// A 16-bit field sign-extended to 32 bits.
pub fn sext16(v: u32) -> u32 {
    i32::from(v as u16 as i16) as u32
}

/// A field of one program word whose bits are a term: a 32-bit word below
/// 2^width, the field's width (a rule lemma's immediate or shift amount,
/// `backend_consts`). The step reads it as it reads the field
/// (`pisa_step`); a step that reads it otherwise is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Free {
    /// The program index of the word.
    pub at: u32,
    /// The field's name.
    pub field: &'static str,
    /// Its bits, zero-extended to 32.
    pub term: String,
}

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
    flags: HashMap<String, String>,
    /// The name of each defined term.
    named: HashMap<String, String>,
    /// The steps that undo a defined word: (`'+'`, `'-'`, `'^'`, `'n'` for
    /// `NEG`, `'l'` or `'r'` for a rotation; the word; the operand) to the
    /// word before the step.
    undo: HashMap<(char, String, String), Val>,
    /// The operands of each word defined as an exclusive-or.
    xors: HashMap<String, (Val, Val)>,
    /// Constant left-rotation chains: `t = rotl(base, r)` with `0 < r < 32`.
    rots: HashMap<String, (Val, u32)>,
    /// Conditional choices: `t = ite(g, then, else)`.
    ites: HashMap<String, (String, Val, Val)>,
}

impl<'s> Words<'s> {
    /// Words defined in `s`.
    pub fn new(s: &'s mut Script) -> Self {
        Words {
            s,
            flags: Default::default(),
            named: Default::default(),
            undo: Default::default(),
            xors: Default::default(),
            rots: Default::default(),
            ites: Default::default(),
        }
    }

    fn def(&mut self, term: &str) -> Val {
        if let Some(n) = self.named.get(term) {
            return Val::T(n.clone());
        }
        let n = self.s.define("p", Sort::Bv(32), term);
        self.named.insert(term.to_string(), n.clone());
        Val::T(n)
    }

    /// The word before the step `(op, w, y)`, when `w` is the word an
    /// earlier step it undoes made.
    fn undone(&self, op: char, w: &Val, y: &Val) -> Option<Val> {
        self.undo.get(&(op, w.term(), y.term())).cloned()
    }

    /// Remember that the step `(op, w, y)` gives back `x`.
    fn remember(&mut self, op: char, w: &Val, y: &Val, x: &Val) {
        if let Val::T(_) = w {
            self.undo.insert((op, w.term(), y.term()), x.clone());
        }
    }

    /// `a op b`, as the step that undoes an earlier one when it is one
    /// (module doc).
    pub fn bin(&mut self, op: Bin, a: &Val, b: &Val) -> Val {
        for (x, y) in [(a, b), (b, a)] {
            let back = match op {
                Bin::Add => self.undone('+', x, y),
                Bin::Sub if x == a => self.undone('-', x, y),
                Bin::Xor => self.undone('^', x, y),
                _ => None,
            };
            if let Some(v) = back {
                return v;
            }
            // -(v + y) + y = -v (the inverse of MAC) and -(v - y) - y = -v
            // (the same, run backward)
            let undo = match op {
                Bin::Add => '-',
                Bin::Sub if x == a => '+',
                _ => continue,
            };
            let minus = self
                .undone('n', x, &Val::C(0))
                .and_then(|w| self.undone(undo, &w, y));
            if let Some(v) = minus {
                return self.neg(&v);
            }
        }
        let w = self.fold(op, a, b);
        match op {
            Bin::Add => {
                self.remember('-', &w, b, a);
                self.remember('-', &w, a, b);
            }
            Bin::Sub => self.remember('+', &w, b, a),
            Bin::Xor => {
                self.remember('^', &w, b, a);
                self.remember('^', &w, a, b);
                if let Val::T(n) = &w {
                    self.xors.insert(n.clone(), (a.clone(), b.clone()));
                }
            }
            _ => {}
        }
        w
    }

    /// `v <ᵤ 1` as `v = 0`, and as `a = k` when `v` is `a ^ k` for a
    /// constant `k` (`SLTUX` from the `==` of `spec/lang`, written as the
    /// R-MIR encoding writes it).
    fn below_one(&self, v: &Val) -> String {
        match self.xors.get(&v.term()) {
            Some((a, Val::C(k))) | Some((Val::C(k), a)) => eq(&a.term(), &lit(32, u64::from(*k))),
            _ => eq(&v.term(), &lit(32, 0)),
        }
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

    /// `a op b`, constants folded.
    fn fold(&mut self, op: Bin, a: &Val, b: &Val) -> Val {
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
            (Bin::And, x, y) => {
                let neg_flag =
                    |v: &Val| self.undone('n', v, &Val::C(0)).and_then(|u| self.flag(&u));
                match (neg_flag(x), neg_flag(y)) {
                    (Some(f), _) => self.def(&ite(&f, &y.term(), &lit(32, 0))),
                    (_, Some(f)) => self.def(&ite(&f, &x.term(), &lit(32, 0))),
                    _ => self.def(&app("bvand", &[&x.term(), &y.term()])),
                }
            }
            (Bin::Ltu, x, y) => {
                let c = match y {
                    C(1) => self.below_one(x),
                    _ => app("bvult", &[&x.term(), &y.term()]),
                };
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
        let a = match a {
            Val::T(t) => match self.ites.get(t) {
                Some((ga, ta, _)) if ga == g => ta.clone(),
                _ => a.clone(),
            },
            _ => a.clone(),
        };
        let b = match b {
            Val::T(t) => match self.ites.get(t) {
                Some((gb, _, fb)) if gb == g => fb.clone(),
                _ => b.clone(),
            },
            _ => b.clone(),
        };
        if a == b {
            return a;
        }
        let w = self.def(&ite(g, &a.term(), &b.term()));
        if let Val::T(n) = &w {
            self.ites
                .insert(n.clone(), (g.to_string(), a.clone(), b.clone()));
            if let (Some(fa), Some(fb)) = (self.flag(&a), self.flag(&b)) {
                self.flags.insert(n.clone(), ite(g, &fa, &fb));
            }
        }
        w
    }

    /// The low 16 bits of `v` sign-extended to 32 (`ADDI`'s immediate).
    pub fn sext16(&mut self, v: &Val) -> Val {
        match v {
            Val::C(x) => Val::C(sext16(*x)),
            Val::T(t) => self.def(&format!("((_ sign_extend 16) ((_ extract 15 0) {t}))")),
        }
    }

    /// `-v` mod 2^32.
    pub fn neg(&mut self, v: &Val) -> Val {
        if let Some(x) = self.undone('n', v, &Val::C(0)) {
            return x;
        }
        let w = match v {
            Val::C(x) => Val::C(x.wrapping_neg()),
            Val::T(t) => self.def(&app("bvneg", &[t])),
        };
        self.remember('n', &w, &Val::C(0), v);
        w
    }

    /// `v << k` (`left`) or `v >> k` (logical), `k` < 32 (`shlk`, `shrk`):
    /// a number, or a term below 32 (a free `sh` field, [`Free`]).
    pub fn shift(&mut self, v: &Val, left: bool, k: &Val) -> Val {
        let f = if left { "bvshl" } else { "bvlshr" };
        match (v, k) {
            (_, Val::C(0)) => v.clone(),
            (Val::C(x), Val::C(k)) if left => Val::C(x << k),
            (Val::C(x), Val::C(k)) => Val::C(x >> k),
            _ => self.def(&app(f, &[&v.term(), &k.term()])),
        }
    }

    /// `v` rotated left (`left`) or right by `k` < 32 (`rotlk`, `rotrk`):
    /// a number, or a term below 32 (a free `sh` field, [`Free`]).
    pub fn rotate(&mut self, v: &Val, left: bool, k: &Val) -> Val {
        let (this, back) = if left { ('l', 'r') } else { ('r', 'l') };
        if let Some(x) = self.undone(this, v, k) {
            return x;
        }
        if let Val::C(n) = *k {
            let step = if left { n & 31 } else { (32 - (n & 31)) & 31 };
            if step == 0 {
                return v.clone();
            }
            let (base, r0) = match v {
                Val::T(t) => self.rots.get(t).cloned().unwrap_or_else(|| (v.clone(), 0)),
                _ => (v.clone(), 0),
            };
            let r = (r0 + step) & 31;
            if r == 0 {
                return base;
            }
            let w = self.rotated(&base, true, &Val::C(r));
            if let Val::T(t) = &w {
                self.rots.insert(t.clone(), (base, r));
            }
            self.remember(back, &w, k, v);
            return w;
        }
        let w = self.rotated(v, left, k);
        self.remember(back, &w, k, v);
        w
    }

    fn rotated(&mut self, v: &Val, left: bool, k: &Val) -> Val {
        match (v, k) {
            (_, Val::C(0)) => v.clone(),
            (Val::C(x), Val::C(k)) if left => Val::C(x.rotate_left(*k)),
            (Val::C(x), Val::C(k)) => Val::C(x.rotate_right(*k)),
            (Val::T(t), Val::C(k)) if left => self.def(&format!("((_ rotate_left {k}) {t})")),
            (Val::T(t), Val::C(k)) => self.def(&format!("((_ rotate_right {k}) {t})")),
            // by a term n < 32: the bits moved by n and by 32 - n (a shift
            // by 32 is 0, so n = 0 gives `v`)
            _ => {
                let (v, n) = (v.term(), k.term());
                let (there, wrap) = if left {
                    ("bvshl", "bvlshr")
                } else {
                    ("bvlshr", "bvshl")
                };
                let rest = app("bvsub", &[&lit(32, 32), &n]);
                self.def(&app(
                    "bvor",
                    &[&app(there, &[&v, &n]), &app(wrap, &[&v, &rest])],
                ))
            }
        }
    }

    /// `v ≠ 0` (`nonzero`).
    pub fn nonzero(&self, v: &Val) -> Cond {
        match v {
            Val::C(x) => Cond::K(*x != 0),
            Val::T(t) => match self.flags.get(t) {
                Some(f) => Cond::S(f.clone()),
                None => Cond::S(not(&eq(t, &lit(32, 0)))),
            },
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
