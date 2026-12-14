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
//! `%N` is a value and `LN` a label of the procedure; in a value list,
//! `%A..%B` stands for the eight or more values `%A` to `%B` in order. Every binary
//! expression is in parentheses; `!` is logical not. Operators are spelled
//! as in the surface syntax (the grammar's terminals).

use crate::ir::{Block, Dir, Expr, FlagOp, Fork, Instr, Link, Module, Region, Value};
use recant_ast::ast::{NOT_OP, Spelled};

/// The text of a module.
pub fn print(m: &Module) -> String {
    let mut out = format!("vars {}\n", m.vars.join(" "));
    for p in m.procs.iter().chain([&m.main]) {
        out += &format!("\nproc {}", p.name);
        if !p.borrowed.is_empty() {
            out += " borrows";
            for slot in &p.borrowed {
                out += &format!(" {slot}");
            }
        }
        out.push('\n');
        for b in &p.blocks {
            block(m, b, &mut out);
        }
    }
    out
}

/// The shortest run of consecutive values that prints as `%a..%b`.
pub const RUN: usize = 8;

/// A value list: each run of [`RUN`] or more consecutive values as
/// `%a..%b` (#2074), so a link of a long store prints in a few words.
fn values(vs: &[Value]) -> String {
    let mut parts = Vec::new();
    let mut k = 0;
    while k < vs.len() {
        let run = vs[k..]
            .iter()
            .zip(vs[k].0..=u32::MAX)
            .take_while(|(v, n)| v.0 == *n)
            .count();
        if run >= RUN {
            parts.push(format!("%{}..%{}", vs[k].0, vs[k + run - 1].0));
            k += run;
        } else {
            parts.push(format!("%{}", vs[k].0));
            k += 1;
        }
    }
    format!("({})", parts.join(", "))
}

/// The text of an expression.
pub fn expr(e: &Expr) -> String {
    match e {
        Expr::Lit(v) => v.to_string(),
        Expr::Val(v) => format!("%{}", v.0),
        Expr::Bin(op, a, b) => format!("({} {} {})", expr(a), op.spelling(), expr(b)),
        Expr::Not(a) => format!("{}{}", NOT_OP, expr(a)),
        Expr::Shift(op, a, k) => format!("({} {} {k})", expr(a), op.spelling()),
        Expr::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            format!(
                "{}({}, {}, {}, {})",
                lane.spelling(),
                expr(a0),
                expr(a1),
                expr(b0),
                expr(b1)
            )
        }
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
    *out += &format!("{}\n", head(&b.head));
    for i in &b.body {
        *out += &format!("  {}\n", instr(m, i));
    }
    *out += &format!("  {}\n", tail(&b.tail));
}

#[doc = "The canonical text of a block head."]
pub fn head(link: &Link) -> String {
    match link {
        Link::Ends(vs) => format!("begin{}", values(vs)),
        Link::Jump(l, vs) => format!("L{}{} <-", l.0, values(vs)),
        Link::Fork(f) => format!(
            "{} <- {} {}",
            fork_labels(f),
            region(f.region),
            expr(&f.cond)
        ),
    }
}

#[doc = "The canonical text of a block tail."]
pub fn tail(link: &Link) -> String {
    match link {
        Link::Ends(vs) => format!("end{}", values(vs)),
        Link::Jump(l, vs) => format!("-> L{}{}", l.0, values(vs)),
        Link::Fork(f) => format!(
            "{} {} -> {}",
            region(f.region),
            expr(&f.cond),
            fork_labels(f)
        ),
    }
}

#[doc = "The canonical text of an instruction."]
pub fn instr(m: &Module, i: &Instr) -> String {
    match i {
        Instr::Update { op, dst, src, e } => {
            format!("%{} := %{} {} {}", dst.0, src.0, op.spelling(), expr(e))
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
        Instr::Mem { op, dst, src, addr } => {
            format!(
                "%{} := %{} {} {MEM} {}",
                dst.0,
                src.0,
                op.spelling(),
                expr(addr)
            )
        }
        Instr::Flag { op, dst, src } => format!("%{} := {} %{}", dst.0, flag_op(*op), src.0),
    }
}

/// The word that names an instruction's kind: `update`, `swap`, `call`,
/// `uncall`, the memory operator or the flag word.
pub fn instr_word(i: &Instr) -> &'static str {
    match i {
        Instr::Update { .. } => "update",
        Instr::Swap { .. } => "swap",
        Instr::Call {
            dir: Dir::Forward, ..
        } => "call",
        Instr::Call {
            dir: Dir::Backward, ..
        } => "uncall",
        Instr::Mem { op, .. } => op.spelling(),
        Instr::Flag { op, .. } => flag_op(*op),
    }
}

/// The word that marks a data-memory operand: `%1 := %0 <=> mem %2`.
pub const MEM: &str = "mem";

/// The word of a flag instruction (`unburn` is R-MIR's own: the surface
/// syntax has no inverse of `burn`).
pub fn flag_op(op: FlagOp) -> &'static str {
    match op {
        FlagOp::Park { z: false } => "park",
        FlagOp::Park { z: true } => "parkz",
        FlagOp::Wake { z: false } => "wake",
        FlagOp::Wake { z: true } => "wakez",
        FlagOp::Burn => "burn",
        FlagOp::Unburn => "unburn",
        FlagOp::InExch => "in_exch",
        FlagOp::InEnd => "in_end",
        FlagOp::OutCommit => "out_commit",
        FlagOp::UnInExch => "un_in_exch",
        FlagOp::UnInEnd => "un_in_end",
        FlagOp::UnOutCommit => "un_out_commit",
    }
}

/// Every flag instruction, for the reader.
pub const FLAG_OPS: [FlagOp; 12] = [
    FlagOp::Park { z: false },
    FlagOp::Park { z: true },
    FlagOp::Wake { z: false },
    FlagOp::Wake { z: true },
    FlagOp::Burn,
    FlagOp::Unburn,
    FlagOp::InExch,
    FlagOp::InEnd,
    FlagOp::OutCommit,
    FlagOp::UnInExch,
    FlagOp::UnInEnd,
    FlagOp::UnOutCommit,
];
