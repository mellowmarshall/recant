//! The reader of R-MIR's textual form ([`crate::print`](mod@crate::print)
//! describes it). It reads what the printer writes; any layout with the
//! same lines and tokens reads the same.

use crate::ir::{
    BinOp, Block, Dir, Expr, Fork, Instr, Label, Lane, Link, MemOp, Module, Proc, Region, ShiftOp,
    UpdateOp, Value, Values,
};
use crate::print::{FLAG_OPS, MEM, RUN, flag_op};
use recant_ast::ast::{NOT_OP, Spelled};
use std::fmt;
use std::sync::Arc;

/// A reading error: the line (from 1) and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// The line.
    pub line: usize,
    /// What is wrong.
    pub msg: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.line, self.msg)
    }
}

/// The tokens of a line: `(`, `)`, `,` and `!` alone, other runs of
/// characters split at white space.
fn tokens(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        let single = matches!(c, '(' | ')' | ',' | '!');
        if c.is_whitespace() || single {
            if let Some(s) = start.take() {
                out.push(&line[s..i]);
            }
            if single {
                out.push(&line[i..i + 1]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(&line[s..]);
    }
    out
}

/// A cursor over one line's tokens.
struct Line<'t> {
    toks: Vec<&'t str>,
    at: usize,
    procs: &'t [String],
    /// The number of store variables: no run of values is longer.
    width: usize,
}

type R<T> = Result<T, String>;

impl<'t> Line<'t> {
    fn peek(&self) -> Option<&'t str> {
        self.toks.get(self.at).copied()
    }

    fn next(&mut self) -> R<&'t str> {
        let t = self.peek().ok_or("unexpected end of line")?;
        self.at += 1;
        Ok(t)
    }

    fn eat(&mut self, want: &str) -> R<()> {
        match self.next()? {
            t if t == want => Ok(()),
            t => Err(format!("expected `{want}`, found `{t}`")),
        }
    }

    fn done(&self) -> R<()> {
        match self.peek() {
            None => Ok(()),
            Some(t) => Err(format!("unexpected `{t}`")),
        }
    }

    fn num(t: &str, prefix: &str, what: &str) -> R<u32> {
        let s = t
            .strip_prefix(prefix)
            .ok_or_else(|| format!("expected {what}, found `{t}`"))?;
        match prefix {
            // value and label numbers are plain decimal, as printed
            "%" | "L" => s
                .parse()
                .ok()
                .filter(|n: &u32| n.to_string() == s)
                .ok_or_else(|| format!("`{t}` is not {what}")),
            _ => recant_ast::runs::word(s),
        }
    }

    fn value(&mut self) -> R<Value> {
        Ok(Value(Self::num(self.next()?, "%", "a value")?))
    }

    fn label(&mut self) -> R<Label> {
        Ok(Label(Self::num(self.next()?, "L", "a label")?))
    }

    fn values(&mut self) -> R<Values> {
        self.eat("(")?;
        let mut out = Values::new();
        while self.peek() != Some(")") {
            if !out.is_empty() {
                self.eat(",")?;
            }
            let t = self.next()?;
            match t.split_once("..") {
                Some((a, b)) => {
                    let (a, b) = (Self::num(a, "%", "a value")?, Self::num(b, "%", "a value")?);
                    let len = b.checked_sub(a).map(|d| d as usize + 1);
                    if !len.is_some_and(|n| (RUN..=self.width).contains(&n)) {
                        return Err(format!("`{t}` is not a run of values of the store"));
                    }
                    out.extend((a..=b).map(Value));
                }
                None => out.push(Value(Self::num(t, "%", "a value")?)),
            }
        }
        self.eat(")")?;
        Ok(out)
    }

    fn spelled<O: Spelled>(t: &str) -> Option<O> {
        O::ALL.iter().copied().find(|o| o.spelling() == t)
    }

    fn expr(&mut self) -> R<Expr> {
        let t = self.next()?;
        if t == NOT_OP {
            return Ok(Expr::Not(Box::new(self.expr()?)));
        }
        if t.starts_with('%') {
            return Ok(Expr::Val(Value(Self::num(t, "%", "a value")?)));
        }
        if let Some(lane) = Lane::all().find(|l| l.spelling() == t) {
            self.eat("(")?;
            let a0 = self.expr()?;
            self.eat(",")?;
            let a1 = self.expr()?;
            self.eat(",")?;
            let b0 = self.expr()?;
            self.eat(",")?;
            let b1 = self.expr()?;
            self.eat(")")?;
            return Ok(Expr::Wide(lane, Box::new([a0, a1, b0, b1])));
        }
        if t != "(" {
            return Ok(Expr::Lit(Self::num(t, "", "an expression")?));
        }
        let a = Box::new(self.expr()?);
        let op = self.next()?;
        let Some(bin) = Self::spelled::<BinOp>(op) else {
            return Err(format!("'{op}' is not an operator"));
        };
        let b = self.expr()?;
        let e = match (Self::spelled::<ShiftOp>(op), b) {
            (Some(shift), Expr::Lit(k)) => Expr::Shift(shift, a, k),
            (_, b) => Expr::Bin(bin, a, Box::new(b)),
        };
        self.eat(")")?;
        Ok(e)
    }

    fn region(&mut self) -> R<Region> {
        match self.next()? {
            "if" => Ok(Region::If),
            "loop" => Ok(Region::Loop),
            t => Err(format!("expected `if` or `loop`, found `{t}`")),
        }
    }

    fn fork_labels(&mut self, region: Region, cond: Expr) -> R<Fork> {
        let labels = [self.label()?, self.label()?];
        Ok(Fork {
            region,
            cond,
            labels,
            values: self.values()?,
        })
    }

    fn head(&mut self) -> R<Link> {
        if self.peek() == Some("begin") {
            self.at += 1;
            return Ok(Link::Ends(self.values()?));
        }
        let l = self.label()?;
        if self.peek() == Some("(") {
            let vs = self.values()?;
            self.eat("<-")?;
            return Ok(Link::Jump(l, vs));
        }
        let (l2, values) = (self.label()?, self.values()?);
        self.eat("<-")?;
        let region = self.region()?;
        let cond = self.expr()?;
        Ok(Link::Fork(Fork {
            region,
            cond,
            labels: [l, l2],
            values,
        }))
    }

    /// A tail, or `None` if the line is an instruction.
    fn tail(&mut self) -> R<Option<Link>> {
        Ok(Some(match self.peek() {
            Some("end") => {
                self.at += 1;
                Link::Ends(self.values()?)
            }
            Some("->") => {
                self.at += 1;
                Link::Jump(self.label()?, self.values()?)
            }
            Some("if" | "loop") => {
                let region = self.region()?;
                let cond = self.expr()?;
                self.eat("->")?;
                Link::Fork(self.fork_labels(region, cond)?)
            }
            _ => return Ok(None),
        }))
    }

    fn instr(&mut self) -> R<Instr> {
        if self.peek() == Some("(") {
            let dst = self.values()?;
            self.eat(":=")?;
            return match self.next()? {
                "swap" => match (dst, self.values()?) {
                    (d, s) if d.len() == 2 && s.len() == 2 => Ok(Instr::Swap {
                        dst: (d.at(0), d.at(1)),
                        src: (s.at(0), s.at(1)),
                    }),
                    _ => Err("a swap takes two values and gives two".into()),
                },
                w @ ("call" | "uncall") => {
                    let name = self.next()?;
                    let proc = self.procs.iter().position(|p| p == name);
                    Ok(Instr::Call {
                        dir: if w == "call" {
                            Dir::Forward
                        } else {
                            Dir::Backward
                        },
                        proc: proc.ok_or_else(|| format!("no procedure `{name}`"))?,
                        args: self.values()?,
                        results: dst,
                    })
                }
                t => Err(format!("expected `swap`, `call` or `uncall`, found `{t}`")),
            };
        }
        let dst = self.value()?;
        self.eat(":=")?;
        if let Some(&op) = FLAG_OPS.iter().find(|o| self.peek() == Some(flag_op(**o))) {
            self.at += 1;
            let src = self.value()?;
            return Ok(Instr::Flag { op, dst, src });
        }
        let src = self.value()?;
        let t = self.next()?;
        if self.peek() == Some(MEM) {
            self.at += 1;
            let op = [MemOp::Exch, MemOp::Xor]
                .into_iter()
                .find(|o| o.spelling() == t)
                .ok_or_else(|| format!("`{t}` is not a memory instruction"))?;
            let addr = self.expr()?;
            return Ok(Instr::Mem { op, dst, src, addr });
        }
        let op: UpdateOp = Self::spelled(t).ok_or_else(|| format!("`{t}` is not an update"))?;
        Ok(Instr::Update {
            op,
            dst,
            src,
            e: self.expr()?,
        })
    }
}

/// Read a module.
pub fn parse(src: &str) -> Result<Module, ParseError> {
    let lines: Vec<(usize, &str)> = src
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .filter(|(_, l)| !l.trim().is_empty())
        .collect();
    let mut names = Vec::new();
    for (_, l) in &lines {
        if let ["proc", name, ..] = tokens(l).as_slice() {
            names.push(name.to_string());
        }
    }
    // the table is every procedure but the last, which is main
    let procs = &names[..names.len().saturating_sub(1)];
    let mut vars: Option<Vec<String>> = None;
    let mut done: Vec<Proc> = Vec::new();
    let mut open: Option<(Link, Vec<Instr>)> = None;
    for &(n, text) in &lines {
        let err = |msg: String| ParseError { line: n, msg };
        let toks = tokens(text);
        match toks.first().copied() {
            Some("vars") if vars.is_none() && done.is_empty() => {
                vars = Some(toks[1..].iter().map(|s| s.to_string()).collect());
                continue;
            }
            Some("proc") if open.is_none() && toks.len() >= 2 => {
                let name = toks[1].to_string();
                let borrowed = match &toks[2..] {
                    [] => Vec::new(),
                    ["borrows", indices @ ..] if !indices.is_empty() => indices
                        .iter()
                        .map(|i| {
                            i.parse()
                                .map_err(|_| err(format!("invalid borrowed slot {i}")))
                        })
                        .collect::<Result<_, _>>()?,
                    _ => return Err(err("expected borrowed slot indices".into())),
                };
                done.push(Proc {
                    borrowed,
                    name,
                    blocks: Vec::new(),
                });
                continue;
            }
            _ => {}
        }
        let Some(proc) = done.last_mut() else {
            return Err(err("a block outside a procedure".into()));
        };
        let width = vars.as_ref().map_or(0, Vec::len);
        let mut line = Line {
            toks,
            at: 0,
            procs,
            width,
        };
        let indented = text.starts_with(char::is_whitespace);
        let mut step = || -> R<()> {
            match (open.take(), indented) {
                (None, false) => open = Some((line.head()?, Vec::new())),
                (Some((head, mut body)), true) => match line.tail()? {
                    Some(tail) => proc.blocks.push(Arc::new(Block { head, body, tail })),
                    None => {
                        body.push(line.instr()?);
                        open = Some((head, body));
                    }
                },
                (None, true) => return Err("an instruction outside a block".into()),
                (Some(_), false) => return Err("a head inside an open block".into()),
            }
            line.done()
        };
        step().map_err(err)?;
    }
    if open.is_some() {
        return Err(ParseError {
            line: src.lines().count(),
            msg: "the last block has no tail".into(),
        });
    }
    let main = done.pop().ok_or(ParseError {
        line: 1,
        msg: "no procedure".into(),
    })?;
    Ok(Module {
        vars: vars.unwrap_or_default(),
        procs: done,
        main,
    })
}
