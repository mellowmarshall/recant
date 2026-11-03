//! The textual form of R-MIR. [`crate::parse`](mod@crate::parse) reads it
//! back: `parse(print(m)) == m`. One line per head, instruction and tail:
//!
//! ```text
//! vars x y
//!
//! proc main
//! begin(%0, %1)
//!   %2 := %0 += (%1 * 3)
//!   if (%2 == 12) -> L0 L1 (%2, %1)
//! L0(%3, %4) <-
//!   (%5, %6) := swap(%3, %4)
//!   -> L2(%5, %6)
//! L1(%7, %8) <-
//!   (%9, %10) := call p(%7, %8)
//!   -> L3(%9, %10)
//! L2 L3 (%11, %12) <- if (%11 == 12)
//!   end(%11, %12)
//! ```
//!
//! Heads start in the first column; instructions and tails are indented.
//! `%N` is a value and `LN` a label of the procedure. Every binary
//! expression is in parentheses; `!` is logical not. Operators are spelled
//! as in the surface syntax (the grammar's terminals).

use crate::ir::{Block, Dir, Expr, Fork, Instr, Link, Module, Region, Value};
use recant_syntax::ast::Spelled;
use recant_syntax::grammar::Rule;

/// The text of a module.
pub fn print(m: &Module) -> String {
    let mut out = format!("vars {}\n", m.vars.join(" "));
    for p in m.procs.iter().chain([&m.main]) {
        out += &format!("\nproc {}\n", p.name);
        for b in &p.blocks {
            block(m, b, &mut out);
        }
    }
    out
}

fn values(vs: &[Value]) -> String {
    let vs: Vec<String> = vs.iter().map(|v| format!("%{}", v.0)).collect();
    format!("({})", vs.join(", "))
}

/// The text of an expression.
pub fn expr(e: &Expr) -> String {
    match e {
        Expr::Lit(v) => v.to_string(),
        Expr::Val(v) => format!("%{}", v.0),
        Expr::Bin(op, a, b) => format!("({} {} {})", expr(a), op.text(), expr(b)),
        Expr::Not(a) => format!("{}{}", Rule::Not.terminal().unwrap_or_default(), expr(a)),
        Expr::Shift(op, a, k) => format!("({} {} {k})", expr(a), op.text()),
    }
}

fn region(r: Region) -> &'static str {
    match r {
        Region::If => "if",
        Region::Loop => "loop",
    }
}

fn fork_labels(f: &Fork) -> String {
    format!(
        "L{} L{} {}",
        f.labels[0].0,
        f.labels[1].0,
        values(&f.values)
    )
}

fn block(m: &Module, b: &Block, out: &mut String) {
    *out += &match &b.head {
        Link::Ends(vs) => format!("begin{}\n", values(vs)),
        Link::Jump(l, vs) => format!("L{}{} <-\n", l.0, values(vs)),
        Link::Fork(f) => format!(
            "{} <- {} {}\n",
            fork_labels(f),
            region(f.region),
            expr(&f.cond)
        ),
    };
    for i in &b.body {
        *out += &format!("  {}\n", instr(m, i));
    }
    *out += &match &b.tail {
        Link::Ends(vs) => format!("  end{}\n", values(vs)),
        Link::Jump(l, vs) => format!("  -> L{}{}\n", l.0, values(vs)),
        Link::Fork(f) => format!(
            "  {} {} -> {}\n",
            region(f.region),
            expr(&f.cond),
            fork_labels(f)
        ),
    };
}

fn instr(m: &Module, i: &Instr) -> String {
    match i {
        Instr::Update { op, dst, src, e } => {
            format!("%{} := %{} {} {}", dst.0, src.0, op.text(), expr(e))
        }
        Instr::Swap { dst, src } => format!(
            "{} := swap{}",
            values(&[dst.0, dst.1]),
            values(&[src.0, src.1])
        ),
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            let word = match dir {
                Dir::Forward => "call",
                Dir::Backward => "uncall",
            };
            let name = m.procs.get(*proc).map_or("?", |p| p.name.as_str());
            format!("{} := {word} {name}{}", values(results), values(args))
        }
    }
}
