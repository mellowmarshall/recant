//! The reader of core terms' text (core.bend syntax) for
//! [`crate::core_terms::read`]: tokens, the constructors of `Stmt` and
//! `Exp`, and the derived forms, which are read from their definitions in
//! spec/core/core.bend with their `Nat` parameters bound.

use crate::core_terms::{Bin, Exp, Form, Op, ReadError, Stmt};
use std::collections::HashMap;

/// spec/core/core.bend, where the derived forms are defined.
const CORE: &str = include_str!("../../../spec/core/core.bend");

/// A reader of one term: its tokens, the `Nat` parameters bound in it, and
/// the forms numbered so far in the procedure.
pub(crate) struct Reader {
    tokens: Vec<String>,
    at: usize,
    bound: HashMap<String, usize>,
    pub(crate) forms: u32,
}

impl Reader {
    pub(crate) fn new(text: &str, bound: HashMap<String, usize>) -> Self {
        let mut tokens = Vec::new();
        let mut cur = String::new();
        for ch in text.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                cur.push(ch);
                continue;
            }
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            if !ch.is_whitespace() {
                tokens.push(ch.to_string());
            }
        }
        if !cur.is_empty() {
            tokens.push(cur);
        }
        Reader {
            tokens,
            at: 0,
            bound,
            forms: 0,
        }
    }

    fn next(&mut self) -> Result<String, ReadError> {
        let t = self.tokens.get(self.at).cloned();
        self.at += 1;
        t.ok_or_else(|| ReadError("the term ends early".to_string()))
    }

    pub(crate) fn punct(&mut self, p: &str) -> Result<(), ReadError> {
        match self.next()? {
            t if t == p => Ok(()),
            t => Err(ReadError(format!("`{t}` where `{p}` belongs"))),
        }
    }

    pub(crate) fn ident(&mut self) -> Result<String, ReadError> {
        self.next()
    }

    pub(crate) fn end(&self) -> Result<(), ReadError> {
        match self.tokens.get(self.at) {
            None => Ok(()),
            Some(t) => Err(ReadError(format!("`{t}` after the term"))),
        }
    }

    /// A `Nat`: `<digits>n`, or a bound parameter.
    fn nat(&mut self) -> Result<usize, ReadError> {
        let t = self.next()?;
        if let Some(v) = self.bound.get(&t) {
            return Ok(*v);
        }
        t.strip_suffix('n')
            .and_then(|d| d.parse().ok())
            .ok_or_else(|| ReadError(format!("`{t}` is not a Nat")))
    }

    /// The arguments of a constructor, after its name: `{a, b, ...}`.
    fn args<T>(
        &mut self,
        n: usize,
        mut each: impl FnMut(&mut Self, usize) -> Result<T, ReadError>,
    ) -> Result<Vec<T>, ReadError> {
        self.punct("{")?;
        let mut out = Vec::new();
        for i in 0..n {
            if i > 0 {
                self.punct(",")?;
            }
            out.push(each(self, i)?);
        }
        self.punct("}")?;
        Ok(out)
    }

    pub(crate) fn stmt(&mut self) -> Result<Stmt, ReadError> {
        let name = self.ident()?;
        let form = |r: &mut Self| {
            r.forms += 1;
            Form {
                k: r.forms - 1,
                inverted: false,
            }
        };
        Ok(match name.as_str() {
            "SSkip" => {
                self.args(0, |_, _| Ok(()))?;
                Stmt::Skip
            }
            "SUpd" => {
                self.punct("{")?;
                let op = match self.ident()?.as_str() {
                    "OAdd" => Op::Add,
                    "OSub" => Op::Sub,
                    "OXor" => Op::Xor,
                    "ORotl" => Op::Rotl,
                    "ORotr" => Op::Rotr,
                    o => return Err(ReadError(format!("`{o}` is not an `Op`"))),
                };
                self.args(0, |_, _| Ok(()))?;
                self.punct(",")?;
                let x = self.nat()?;
                self.punct(",")?;
                let e = self.exp()?;
                self.punct("}")?;
                Stmt::Upd(op, x, e)
            }
            "SSeq" => {
                let mut v = self.args(2, |r, _| r.stmt())?.into_iter();
                let (a, b) = (v.next(), v.next());
                Stmt::Seq(
                    Box::new(a.unwrap_or(Stmt::Skip)),
                    Box::new(b.unwrap_or(Stmt::Skip)),
                )
            }
            "SIf" => {
                let form = form(self);
                self.punct("{")?;
                let c = self.exp()?;
                self.punct(",")?;
                let t = Box::new(self.stmt()?);
                self.punct(",")?;
                let f = Box::new(self.stmt()?);
                self.punct(",")?;
                let d = self.exp()?;
                self.punct("}")?;
                Stmt::If { c, t, f, d, form }
            }
            "SLoop" => {
                let form = form(self);
                self.punct("{")?;
                let a = self.exp()?;
                self.punct(",")?;
                let b = Box::new(self.stmt()?);
                self.punct(",")?;
                let r = Box::new(self.stmt()?);
                self.punct(",")?;
                let c = self.exp()?;
                self.punct("}")?;
                Stmt::Loop { a, b, r, c, form }
            }
            "SExch" | "SMxor" => {
                self.punct("{")?;
                let x = self.nat()?;
                self.punct(",")?;
                let e = self.exp()?;
                self.punct("}")?;
                match name.as_str() {
                    "SExch" => Stmt::Exch(x, e),
                    _ => Stmt::Mxor(x, e),
                }
            }
            "SPark" | "SWake" => {
                self.punct("{")?;
                let z = match self.ident()?.as_str() {
                    "True" => true,
                    "False" => false,
                    b => return Err(ReadError(format!("`{b}` is not a `Bool`"))),
                };
                self.args(0, |_, _| Ok(()))?;
                self.punct(",")?;
                let x = self.nat()?;
                self.punct("}")?;
                match name.as_str() {
                    "SPark" => Stmt::Park(z, x),
                    _ => Stmt::Wake(z, x),
                }
            }
            "SBurn" | "SUnburn" => {
                let x = self.args(1, |r, _| r.nat())?[0];
                match name.as_str() {
                    "SBurn" => Stmt::Burn(x),
                    _ => Stmt::Unburn(x),
                }
            }
            "SCall" | "SUncall" => {
                let p = self.args(1, |r, _| r.nat())?[0];
                match name.as_str() {
                    "SCall" => Stmt::Call(p),
                    _ => Stmt::Uncall(p),
                }
            }
            _ => self.derived(&name)?,
        })
    }

    /// A call of a core.bend definition that gives a `Stmt`, read from its
    /// body there with its `Nat` arguments bound.
    fn derived(&mut self, name: &str) -> Result<Stmt, ReadError> {
        let head = format!("\ndef {name}(");
        let at = CORE
            .find(&head)
            .ok_or_else(|| ReadError(format!("`{name}` is not a core.bend definition")))?;
        let def = &CORE[at + head.len()..];
        let (sig, rest) = def
            .split_once('\n')
            .ok_or_else(|| ReadError(format!("core.bend `{name}` has no body")))?;
        let (params, ret) = sig
            .split_once(')')
            .ok_or_else(|| ReadError(format!("core.bend `{name}`: no parameter list")))?;
        if ret.trim() != "-> Stmt:" {
            return Err(ReadError(format!(
                "core.bend `{name}` does not give a Stmt"
            )));
        }
        let names: Vec<String> = params
            .split(',')
            .map(|p| {
                let (n, ty) = p.split_once(':').unwrap_or((p, ""));
                (n.trim().trim_start_matches('+').to_string(), ty.trim())
            })
            .map(|(n, ty)| match ty {
                "Nat" => Ok(n),
                _ => Err(ReadError(format!(
                    "core.bend `{name}`: parameter `{n}: {ty}`"
                ))),
            })
            .collect::<Result<_, _>>()?;
        let args = self.call_args(names.len())?;
        let body: String = rest
            .lines()
            .take_while(|l| l.starts_with(' '))
            .collect::<Vec<_>>()
            .join("\n");
        let mut inner = Reader::new(&body, names.into_iter().zip(args).collect());
        inner.forms = self.forms;
        let s = inner.stmt()?;
        inner.end()?;
        self.forms = inner.forms;
        Ok(s)
    }

    /// `(n1, n2, ...)`: `n` `Nat` arguments.
    fn call_args(&mut self, n: usize) -> Result<Vec<usize>, ReadError> {
        self.punct("(")?;
        let mut out = Vec::new();
        for i in 0..n {
            if i > 0 {
                self.punct(",")?;
            }
            out.push(self.nat()?);
        }
        self.punct(")")?;
        Ok(out)
    }

    fn exp(&mut self) -> Result<Exp, ReadError> {
        let name = self.ident()?;
        let bin = |b| Some(b);
        let kind = match name.as_str() {
            "EAdd" => bin(Bin::Add),
            "ESub" => bin(Bin::Sub),
            "EXor" => bin(Bin::Xor),
            "EAnd" => bin(Bin::And),
            "EOr" => bin(Bin::Or),
            "EEq" => bin(Bin::Eq),
            "ELt" => bin(Bin::Lt),
            "EMul" => bin(Bin::Mul),
            "EShlw" => bin(Bin::Shl),
            "EShrw" => bin(Bin::Shr),
            "ESarw" => bin(Bin::Sar),
            _ => None,
        };
        if let Some(b) = kind {
            let mut v = self.args(2, |r, _| r.exp())?.into_iter();
            let (x, y) = (v.next(), v.next());
            return Ok(Exp::Bin(
                b,
                Box::new(x.unwrap_or(Exp::Lit(0))),
                Box::new(y.unwrap_or(Exp::Lit(0))),
            ));
        }
        Ok(match name.as_str() {
            "ELit" => {
                self.punct("{")?;
                if self.ident()? != "lit" {
                    return Err(ReadError("a literal is not `lit(v)`".to_string()));
                }
                self.punct("(")?;
                let t = self.next()?;
                let v = t
                    .parse()
                    .map_err(|e| ReadError(format!("`{t}` is not a U32: {e}")))?;
                self.punct(")")?;
                self.punct("}")?;
                Exp::Lit(v)
            }
            "EVar" => Exp::Var(self.args(1, |r, _| r.nat())?[0]),
            "ENot" => Exp::Not(Box::new(self.args(1, |r, _| r.exp())?.remove(0))),
            "EShl" | "EShr" => {
                self.punct("{")?;
                let a = Box::new(self.exp()?);
                self.punct(",")?;
                let k = self.nat()?;
                self.punct("}")?;
                let k = u32::try_from(k).unwrap_or(u32::MAX);
                match name.as_str() {
                    "EShl" => Exp::Shl(a, k),
                    _ => Exp::Shr(a, k),
                }
            }
            e => return Err(ReadError(format!("`{e}` is not an `Exp`"))),
        })
    }
}
