//! The rule language of the e-graph (issue #152): patterns over R-MIR
//! expressions, with side conditions, read from text.
//!
//! A pattern is written as R-MIR prints an expression
//! (`recant_mir::print::expr`): every binary operation in parentheses,
//! `!` for logical not, operators spelled as in the surface syntax
//! (`recant_syntax::ast::Spelled`, so no operator list is restated here).
//! It adds:
//!
//! - `?x`: any expression (a *variable*);
//! - `$a`: any constant (a *parameter*): in the left side it takes a class
//!   whose word is known, or a shift's amount;
//! - `ctz(k)`: the number of trailing zero bits of a constant (32 for 0);
//! - a shift by a constant expression (`(?x << ($a + $b))`), in the right
//!   side only.
//!
//! A part of the right side, or a condition, that reads no variable is a
//! constant: it is computed from the parameters with `recant_mir::eval`,
//! the interpreter's own operators (a shift by 32 or more gives 0). A
//! condition is either such a constant, which must not be 0, or
//! `disjoint(?x, ?y)`: the two words never both set one bit
//! (`crate::egraph` decides it from what it knows of each class).

use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use recant_syntax::ast::Spelled;
use recant_syntax::grammar::Rule as Production;
use std::fmt;

/// A pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pat {
    /// Variable `i` (`?name`, numbered in order of first use).
    Var(usize),
    /// Parameter `i` (`$name`).
    Param(usize),
    /// A literal word.
    Lit(u32),
    /// `(a op b)`.
    Bin(BinOp, Box<Pat>, Box<Pat>),
    /// `!a`.
    Not(Box<Pat>),
    /// `(a << k)` or `(a >> k)`, `k` a constant pattern.
    Shift(ShiftOp, Box<Pat>, Box<Pat>),
    /// `ctz(k)`, `k` a constant pattern.
    Ctz(Box<Pat>),
}

/// A side condition of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    /// A constant pattern that must not be 0.
    Holds(Pat),
    /// The words of two variables never both set one bit.
    Disjoint(usize, usize),
}

/// A rewrite rule: `lhs` may be replaced by `rhs` wherever every
/// condition holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// Its name.
    pub name: &'static str,
    /// The left side.
    pub lhs: Pat,
    /// The right side.
    pub rhs: Pat,
    /// The side conditions.
    pub conds: Vec<Cond>,
    /// The variables' names, by number.
    pub vars: Vec<String>,
    /// The parameters' names, by number.
    pub params: Vec<String>,
}

impl Pat {
    /// Does the pattern read a variable?
    pub fn has_var(&self) -> bool {
        match self {
            Pat::Var(_) => true,
            Pat::Param(_) | Pat::Lit(_) => false,
            Pat::Bin(_, a, b) | Pat::Shift(_, a, b) => a.has_var() || b.has_var(),
            Pat::Not(a) | Pat::Ctz(a) => a.has_var(),
        }
    }

    fn each(&self, f: &mut impl FnMut(&Pat)) {
        f(self);
        match self {
            Pat::Var(_) | Pat::Param(_) | Pat::Lit(_) => {}
            Pat::Bin(_, a, b) | Pat::Shift(_, a, b) => {
                a.each(f);
                b.each(f);
            }
            Pat::Not(a) | Pat::Ctz(a) => a.each(f),
        }
    }
}

/// The word of a constant pattern, from the parameters' words; `None`
/// when it reads a variable or an unbound parameter.
pub fn konst(p: &Pat, params: &[Option<u32>]) -> Option<u32> {
    let none = |_| None;
    Some(match p {
        Pat::Var(_) => return None,
        Pat::Param(i) => params.get(*i).copied().flatten()?,
        Pat::Lit(k) => *k,
        Pat::Bin(op, a, b) => {
            let (a, b) = (konst(a, params)?, konst(b, params)?);
            eval(
                &Expr::Bin(*op, Box::new(Expr::Lit(a)), Box::new(Expr::Lit(b))),
                &none,
            )?
        }
        Pat::Not(a) => eval(&Expr::Not(Box::new(Expr::Lit(konst(a, params)?))), &none)?,
        Pat::Shift(op, a, k) => {
            let (a, k) = (konst(a, params)?, konst(k, params)?);
            eval(&Expr::Shift(*op, Box::new(Expr::Lit(a)), k), &none)?
        }
        Pat::Ctz(a) => konst(a, params)?.trailing_zeros(),
    })
}

/// What a right side is built into: R-MIR expressions (`Expr`) or the
/// e-graph's classes.
pub trait Build {
    /// A built term.
    type T: Clone;
    /// A literal.
    fn lit(&mut self, k: u32) -> Self::T;
    /// `(a op b)`.
    fn bin(&mut self, op: BinOp, a: Self::T, b: Self::T) -> Self::T;
    /// `!a`.
    fn not(&mut self, a: Self::T) -> Self::T;
    /// A shift by `k`.
    fn shift(&mut self, op: ShiftOp, a: Self::T, k: u32) -> Self::T;
}

/// Build `p` with the variables' terms `vars` and the parameters' words
/// `params`; its constant parts are computed ([`konst`]). `None` when it
/// reads an unbound variable or parameter.
pub fn build<B: Build>(
    p: &Pat,
    vars: &[Option<B::T>],
    params: &[Option<u32>],
    b: &mut B,
) -> Option<B::T> {
    if !p.has_var() {
        return Some(b.lit(konst(p, params)?));
    }
    Some(match p {
        Pat::Var(i) => vars.get(*i).cloned().flatten()?,
        Pat::Bin(op, x, y) => {
            let (x, y) = (build(x, vars, params, b)?, build(y, vars, params, b)?);
            b.bin(*op, x, y)
        }
        Pat::Not(x) => {
            let x = build(x, vars, params, b)?;
            b.not(x)
        }
        Pat::Shift(op, x, k) => {
            let x = build(x, vars, params, b)?;
            b.shift(*op, x, konst(k, params)?)
        }
        // a shift amount or a ctz that reads a variable is refused by `Rule::parse`
        Pat::Param(_) | Pat::Lit(_) | Pat::Ctz(_) => return None,
    })
}

/// Building R-MIR expressions.
pub struct Exprs;

impl Build for Exprs {
    type T = Expr;
    fn lit(&mut self, k: u32) -> Expr {
        Expr::Lit(k)
    }
    fn bin(&mut self, op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::Bin(op, Box::new(a), Box::new(b))
    }
    fn not(&mut self, a: Expr) -> Expr {
        Expr::Not(Box::new(a))
    }
    fn shift(&mut self, op: ShiftOp, a: Expr, k: u32) -> Expr {
        Expr::Shift(op, Box::new(a), k)
    }
}

/// The word `ctz` names a constant's trailing zeros.
const CTZ: &str = "ctz";

/// A reader of one rule's texts: the names seen so far.
struct Reader<'s> {
    toks: Vec<&'s str>,
    at: usize,
    vars: Vec<String>,
    params: Vec<String>,
    /// May new names be bound (the left side)?
    binding: bool,
}

/// The tokens of a pattern: parentheses, `,`, operators (the longest
/// spelling first), and words.
fn tokens(s: &str) -> Result<Vec<&str>, String> {
    let not = Production::Not.terminal().unwrap_or_default();
    let mut ops: Vec<&str> = BinOp::ALL
        .iter()
        .filter(|o| !o.is_partial())
        .map(|o| o.text())
        .collect();
    ops.extend(["(", ")", ",", not]);
    ops.sort_by_key(|o| std::cmp::Reverse(o.len()));
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let word = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "?$_".contains(c)))
            .unwrap_or(rest.len());
        let len = match ops.iter().find(|o| rest.starts_with(**o)) {
            Some(o) if word == 0 => o.len(),
            _ if word > 0 => word,
            _ => return Err(format!("`{s}`: unexpected `{rest}`")),
        };
        out.push(&rest[..len]);
        rest = rest[len..].trim_start();
    }
    Ok(out)
}

impl<'s> Reader<'s> {
    fn next(&mut self) -> Result<&'s str, String> {
        let t = self.toks.get(self.at).copied().ok_or("unexpected end")?;
        self.at += 1;
        Ok(t)
    }

    fn expect(&mut self, t: &str) -> Result<(), String> {
        match self.next()? {
            got if got == t => Ok(()),
            got => Err(format!("`{t}` expected, `{got}` found")),
        }
    }

    fn name(&mut self, n: &str, params: bool) -> Result<usize, String> {
        let (names, binding) = match params {
            true => (&mut self.params, self.binding),
            false => (&mut self.vars, self.binding),
        };
        if let Some(i) = names.iter().position(|m| m == n) {
            return Ok(i);
        }
        if !binding {
            return Err(format!("`{n}` is not bound by the left side"));
        }
        names.push(n.to_string());
        Ok(names.len() - 1)
    }

    fn pat(&mut self) -> Result<Pat, String> {
        let not = Production::Not.terminal().unwrap_or_default();
        let t = self.next()?;
        if t == not {
            return Ok(Pat::Not(Box::new(self.pat()?)));
        }
        if t == CTZ {
            self.expect("(")?;
            let k = self.pat()?;
            self.expect(")")?;
            return Ok(Pat::Ctz(Box::new(k)));
        }
        if t == "(" {
            let a = self.pat()?;
            let op = self.next()?;
            let b = self.pat()?;
            self.expect(")")?;
            let (a, b) = (Box::new(a), Box::new(b));
            if let Some(o) = ShiftOp::ALL.iter().find(|o| o.text() == op) {
                return Ok(Pat::Shift(*o, a, b));
            }
            if let Some(o) = BinOp::ALL
                .iter()
                .find(|o| !o.is_partial() && o.text() == op)
            {
                return Ok(Pat::Bin(*o, a, b));
            }
            return Err(format!("`{op}` is not an operator"));
        }
        if let Some(n) = t.strip_prefix('?') {
            return Ok(Pat::Var(self.name(n, false)?));
        }
        if let Some(n) = t.strip_prefix('$') {
            return Ok(Pat::Param(self.name(n, true)?));
        }
        let k = match t.strip_prefix("0x") {
            Some(h) => u32::from_str_radix(h, 16),
            None => t.parse(),
        };
        k.map(Pat::Lit).map_err(|_| format!("`{t}` is not a word"))
    }

    /// The whole of `text` as one pattern.
    fn read(&mut self, text: &'s str) -> Result<Pat, String> {
        self.toks = tokens(text)?;
        self.at = 0;
        let p = self.pat()?;
        match self.at == self.toks.len() {
            true => Ok(p),
            false => Err(format!("`{text}`: text after the pattern")),
        }
    }
}

/// The word that names the disjointness condition.
const DISJOINT: &str = "disjoint";

impl Rule {
    /// The rule `name` from its texts: `lhs`, `rhs` and each condition.
    /// The left side binds every name; it has no `ctz`, a shift amount
    /// there is a parameter or a literal, and it is not a bare variable or
    /// constant. A condition reads no variable, unless it is
    /// `disjoint(?x, ?y)`.
    pub fn parse(name: &'static str, lhs: &str, rhs: &str, conds: &[&str]) -> Result<Rule, String> {
        let at = |e: String| format!("rule {name}: {e}");
        let mut r = Reader {
            toks: Vec::new(),
            at: 0,
            vars: Vec::new(),
            params: Vec::new(),
            binding: true,
        };
        let l = r.read(lhs).map_err(at)?;
        let mut bad = None;
        l.each(&mut |p| match p {
            Pat::Ctz(_) => bad = Some("a ctz"),
            Pat::Shift(_, _, k) if !matches!(**k, Pat::Param(_) | Pat::Lit(_)) => {
                bad = Some("a shift amount that is not a parameter or a literal")
            }
            _ => {}
        });
        if matches!(l, Pat::Var(_) | Pat::Param(_) | Pat::Lit(_)) {
            bad = Some("nothing but a variable or a constant");
        }
        if let Some(b) = bad {
            return Err(at(format!("the left side has {b}")));
        }
        r.binding = false;
        let rhs = r.read(rhs).map_err(at)?;
        rhs.each(&mut |p| match p {
            Pat::Shift(_, _, k) | Pat::Ctz(k) if k.has_var() => {
                bad = Some("a shift amount or a ctz that reads a variable")
            }
            _ => {}
        });
        let mut cs = Vec::new();
        for c in conds {
            let toks = tokens(c).map_err(at)?;
            cs.push(match toks.as_slice() {
                [d, "(", x, ",", y, ")"] if *d == DISJOINT => {
                    let var = |r: &mut Reader, t: &str| match t.strip_prefix('?') {
                        Some(n) => r.name(n, false),
                        None => Err(format!("`{t}` is not a variable")),
                    };
                    Cond::Disjoint(var(&mut r, x).map_err(at)?, var(&mut r, y).map_err(at)?)
                }
                _ => {
                    let p = r.read(c).map_err(at)?;
                    if p.has_var() {
                        bad = Some("a condition that reads a variable");
                    }
                    Cond::Holds(p)
                }
            });
        }
        if let Some(b) = bad {
            return Err(at(format!("the right side or a condition has {b}")));
        }
        Ok(Rule {
            name,
            lhs: l,
            rhs,
            conds: cs,
            vars: r.vars,
            params: r.params,
        })
    }
}

impl fmt::Display for Pat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let not = Production::Not.terminal().unwrap_or_default();
        match self {
            Pat::Var(i) => write!(f, "?{i}"),
            Pat::Param(i) => write!(f, "${i}"),
            Pat::Lit(k) => write!(f, "{k}"),
            Pat::Bin(op, a, b) => write!(f, "({a} {} {b})", op.text()),
            Pat::Not(a) => write!(f, "{not}{a}"),
            Pat::Shift(op, a, k) => write!(f, "({a} {} {k})", op.text()),
            Pat::Ctz(a) => write!(f, "{CTZ}({a})"),
        }
    }
}
