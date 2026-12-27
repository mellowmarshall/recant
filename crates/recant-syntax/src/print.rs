//! The printer: writes a program back as source that parses to the same
//! tree. Every terminal comes from the grammar tables, and an operand is
//! parenthesized only where the grammar's operator levels
//! ([`crate::levels`]) need it, so the printed program nests no deeper than
//! the tree. An empty statement list, which the parser never makes but a
//! tree built by hand can hold (the lifter's loops with no return part),
//! prints as `skip`: the source must have a statement there, and `skip`
//! lowers to the same R-MIR as nothing.

use recant_ast::ast::{Expr, ExprKind, MemOp, Program, Spelled, Stmt};

use crate::grammar::{
    COMMA, DOT, KW_BURN, KW_CALL, KW_DO, KW_ELSE, KW_FI, KW_FROM, KW_IF, KW_LOOP, KW_PROCEDURE,
    KW_THEN, KW_UNCALL, KW_UNTIL, LEFT_BRACKET, LEFT_PARENTHESIS, MEMORY, NOT, PARK, PARK_ZERO,
    RIGHT_BRACKET, RIGHT_PARENTHESIS, SEMICOLON, SKIP_STATEMENT, SWAP_OPERATOR, WAKE, WAKE_ZERO,
    XOR_ASSIGN,
};
use crate::levels::{Level, levels};
use recant_ast::ast::StmtKind;
use std::collections::{HashMap, HashSet};

/// The source text of `p`.
pub fn print(p: &Program) -> String {
    let mut o = String::new();
    if !p.vars.is_empty() {
        let names: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();
        o += &names.join(" ");
        o += "\n";
    }
    for q in &p.procs {
        o += &format!("\n{KW_PROCEDURE} {}\n", q.name.text);
        stmts(&q.body, 1, &mut o);
        o += "\n";
    }
    printable_slots(p, o)
}

fn printable_slots(p: &Program, text: String) -> String {
    let private = p
        .vars
        .iter()
        .filter(|name| name.text.contains('$') || name.text.contains("::"))
        .chain(
            p.procs
                .iter()
                .map(|proc| &proc.name)
                .filter(|name| name.text.contains('$')),
        );
    if private.clone().next().is_none() {
        return text;
    }
    let mut taken: HashSet<String> = p
        .vars
        .iter()
        .map(|v| v.text.clone())
        .chain(p.procs.iter().map(|proc| proc.name.text.clone()))
        .collect();
    let mut aliases = HashMap::new();
    let mut next_branch = 0;
    let mut next_temp = 0;
    for slot in private {
        let name = if slot.text.starts_with("$branch") {
            loop {
                let candidate = format!("_branch_token{next_branch}");
                next_branch += 1;
                if taken.insert(candidate.clone()) {
                    break candidate;
                }
            }
        } else {
            let base: String = slot
                .text
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            if taken.insert(base.clone()) {
                base
            } else {
                loop {
                    let candidate = format!("{base}_{next_temp}");
                    next_temp += 1;
                    if taken.insert(candidate.clone()) {
                        break candidate;
                    }
                }
            }
        };
        aliases.insert(slot.text.as_str(), name);
    }
    let mut out = String::with_capacity(text.len());
    let delimiter = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.' | ':'));
    for piece in text.split_inclusive(delimiter) {
        let word = piece.trim_end_matches(delimiter);
        if let Some(alias) = aliases.get(word) {
            out.push_str(alias);
            out.push_str(&piece[word.len()..]);
        } else {
            out.push_str(piece);
        }
    }
    out
}

fn stmts(body: &[Stmt], depth: usize, o: &mut String) {
    if body.is_empty() {
        line(depth, o, SKIP_STATEMENT);
    }
    for (i, s) in body.iter().enumerate() {
        if i > 0 {
            *o += SEMICOLON;
            *o += "\n";
        }
        stmt(s, depth, o);
    }
}

fn line(depth: usize, o: &mut String, text: &str) {
    *o += &"  ".repeat(depth);
    *o += text;
}

fn stmt(s: &Stmt, depth: usize, o: &mut String) {
    let block = |head: String, a: &[Stmt], mid: &str, b: &[Stmt], tail: String, o: &mut String| {
        line(depth, o, &head);
        *o += "\n";
        stmts(a, depth + 1, o);
        *o += "\n";
        line(depth, o, mid);
        *o += "\n";
        stmts(b, depth + 1, o);
        *o += "\n";
        line(depth, o, &tail);
    };
    match &s.kind {
        StmtKind::Skip => line(depth, o, SKIP_STATEMENT),
        StmtKind::Update { op, x, e } => line(
            depth,
            o,
            &format!("{} {} {}", x.text, op.spelling(), expr(e)),
        ),
        StmtKind::Swap(x, y) => line(depth, o, &format!("{} {SWAP_OPERATOR} {}", x.text, y.text)),
        StmtKind::Mem { op, x, e } => {
            let op = match op {
                MemOp::Exch => SWAP_OPERATOR,
                MemOp::Xor => XOR_ASSIGN,
            };
            let word = format!("{MEMORY}{LEFT_BRACKET}{}{RIGHT_BRACKET}", expr(e));
            line(depth, o, &format!("{} {op} {word}", x.text))
        }
        StmtKind::Park { z, x } => line(
            depth,
            o,
            &format!("{} {}", [PARK, PARK_ZERO][usize::from(*z)], x.text),
        ),
        StmtKind::Wake { z, x } => line(
            depth,
            o,
            &format!("{} {}", [WAKE, WAKE_ZERO][usize::from(*z)], x.text),
        ),
        StmtKind::Burn(x) => line(depth, o, &format!("{KW_BURN} {}", x.text)),
        StmtKind::InExch(x) => line(
            depth,
            o,
            &format!("{} {}", crate::grammar::INPUT_EXCHANGE, x.text),
        ),
        StmtKind::InEnd(x) => line(
            depth,
            o,
            &format!("{} {}", crate::grammar::INPUT_END, x.text),
        ),
        StmtKind::OutCommit(x) => line(
            depth,
            o,
            &format!("{} {}", crate::grammar::OUTPUT_COMMIT, x.text),
        ),
        StmtKind::If { c, t, f, d } => block(
            format!("{KW_IF} {} {KW_THEN}", expr(c)),
            t,
            KW_ELSE,
            f,
            format!("{KW_FI} {}", expr(d)),
            o,
        ),
        StmtKind::Call(p) => line(depth, o, &format!("{KW_CALL} {}", p.text)),
        StmtKind::Uncall(p) => line(depth, o, &format!("{KW_UNCALL} {}", p.text)),
        StmtKind::Loop { a, b, r, c } => block(
            format!("{KW_FROM} {} {KW_DO}", expr(a)),
            b,
            KW_LOOP,
            r,
            format!("{KW_UNTIL} {}", expr(c)),
            o,
        ),
    }
}

fn table() -> &'static [Level] {
    static LEVELS: recant_meter::Once<Vec<Level>> = recant_meter::Once::new();
    LEVELS.get_or_init(levels)
}

/// The level of `e` (an index into [`table`], loosest first), or `None`
/// for an atom.
fn level(e: &Expr) -> Option<usize> {
    let op = match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) | ExprKind::Wide(..) => return None,
        ExprKind::Bin(op, ..) => op.spelling(),
        ExprKind::Shift(op, ..) => op.spelling(),
        ExprKind::Not(_) => return table().iter().position(|l| l.prefix),
    };
    table()
        .iter()
        .position(|l| !l.prefix && l.ops.contains(&op))
}

/// `e` as an operand that may stand at its place only if `fits(level)`.
fn operand(e: &Expr, fits: impl Fn(usize) -> bool) -> String {
    match level(e) {
        Some(l) if !fits(l) => format!("{LEFT_PARENTHESIS}{}{RIGHT_PARENTHESIS}", expr(e)),
        _ => expr(e),
    }
}

/// The text of `e`.
fn expr(e: &Expr) -> String {
    let here = level(e).unwrap_or(usize::MAX);
    let chains = table().get(here).is_some_and(|l| l.chains);
    // a left operand may be at this level when the level chains (left
    // grouping); a right operand must bind tighter
    let left = |l: usize| l > here || (l == here && chains);
    let right = |l: usize| l > here;
    match &e.kind {
        ExprKind::Lit(v) => v.to_string(),
        ExprKind::Var(x) => x.text.clone(),
        ExprKind::Bin(op, a, b) => {
            format!(
                "{} {} {}",
                operand(a, left),
                op.spelling(),
                operand(b, right)
            )
        }
        ExprKind::Not(a) => format!("{NOT}{}", operand(a, |l| l >= here)),
        ExprKind::Shift(op, a, k) => format!("{} {} {k}", operand(a, left), op.spelling()),
        ExprKind::Wide(lane, args) => {
            let args: Vec<String> = args.iter().map(expr).collect();
            let half = if lane.hi { "hi" } else { "lo" };
            format!(
                "{}{DOT}{half}{LEFT_PARENTHESIS}{}{RIGHT_PARENTHESIS}",
                lane.op.spelling(),
                args.join(&format!("{COMMA} "))
            )
        }
    }
}
