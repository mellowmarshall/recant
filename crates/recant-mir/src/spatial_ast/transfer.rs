use super::{RingLayout, Transfer};
use crate::spatial::ChannelSpec;
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Stmt, StmtKind, UpdateOp};
use std::ops::Range;

fn variable(expr: &Expr, name: &str) -> bool {
    matches!(&expr.kind, ExprKind::Var(x) if x.text == name)
}

fn comparison(expr: &Expr, op: BinOp, name: &str, value: u32) -> bool {
    matches!(&expr.kind, ExprKind::Bin(bin, x, n)
        if *bin == op && variable(x, name) && n.kind == ExprKind::Lit(value))
}

fn guard(stmt: &Stmt) -> Option<&Expr> {
    let StmtKind::If { c, t, f, d } = &stmt.kind else {
        return None;
    };
    let skip = |body: &[Stmt]| matches!(body, [s] if s.kind == StmtKind::Skip);
    (c.kind == ExprKind::Lit(1) && skip(t) && skip(f)).then_some(d)
}

fn update(stmt: &Stmt, name: &str, delta: UpdateOp, value: u32) -> bool {
    matches!(&stmt.kind, StmtKind::Update { op, x, e }
        if *op == delta && x.text == name && e.kind == ExprKind::Lit(value))
}

fn advance(stmt: &Stmt, cursor: &str, capacity: u32) -> bool {
    let StmtKind::If { c, t, f, d } = &stmt.kind else {
        return false;
    };
    comparison(c, BinOp::Eq, cursor, capacity - 1)
        && matches!(&t[..], [s] if update(s, cursor, UpdateOp::Sub, capacity - 1))
        && matches!(&f[..], [s] if update(s, cursor, UpdateOp::Add, 1))
        && comparison(d, BinOp::Eq, cursor, 0)
}

fn exchange<'a>(
    group: &'a [Stmt],
    cursor: &str,
    array: &Range<usize>,
    vars: usize,
) -> Option<&'a String> {
    let [before, access, after] = group else {
        return None;
    };
    let StmtKind::Mem {
        op: MemOp::Exch,
        x,
        e,
    } = &access.kind
    else {
        return None;
    };
    let base = array.start - vars;
    let address = if base == 0 {
        variable(e, cursor)
    } else {
        matches!(&e.kind, ExprKind::Bin(BinOp::Add, offset, index)
            if offset.kind == ExprKind::Lit(base as u32) && variable(index, cursor))
    };
    (address
        && comparison(guard(before)?, BinOp::Lt, cursor, array.len() as u32)
        && before == after)
        .then_some(&x.text)
}

pub(super) fn word<'a>(
    group: &'a [Stmt],
    transfer: Transfer,
    stream: &ChannelSpec,
    ring: &RingLayout,
    vars: usize,
) -> Option<&'a String> {
    let field = |suffix| format!("$stream${}${suffix}", stream.name);
    let count = field("count");
    let capacity = stream.capacity as u32;
    let (room, body) = group.split_first()?;
    let room = guard(room)?;
    let (cursor, delta, zero, body) = if transfer == Transfer::Send {
        if !comparison(room, BinOp::Lt, &count, capacity) {
            return None;
        }
        let (zero, body) = body.split_last()?;
        (field("tail"), UpdateOp::Add, zero, body)
    } else {
        if !matches!(&room.kind, ExprKind::Bin(BinOp::Lt, n, x)
            if n.kind == ExprKind::Lit(0) && variable(x, &count))
        {
            return None;
        }
        let (zero, body) = body.split_first()?;
        (field("head"), UpdateOp::Sub, zero, body)
    };
    let (access, rest) = body.split_at_checked(3)?;
    let word = exchange(access, &cursor, &ring.buffer, vars)?;
    let [step, change, rest @ ..] = rest else {
        return None;
    };
    if !comparison(guard(zero)?, BinOp::Eq, word, 0)
        || !advance(step, &cursor, capacity)
        || !update(change, &count, delta, 1)
    {
        return None;
    }
    if transfer != Transfer::Commit {
        return rest.is_empty().then_some(word);
    }
    let (commit, rest) = rest.split_first()?;
    let (access, rest) = rest.split_at_checked(3)?;
    let [increment, clear] = rest else {
        return None;
    };
    let written = field("written");
    let (_, receipts) = ring.receipts.as_ref()?;
    (matches!(&commit.kind, StmtKind::OutCommit(x) if x.text == *word)
        && exchange(access, &written, receipts, vars)? == word
        && update(increment, &written, UpdateOp::Add, 1)
        && zero == clear)
        .then_some(word)
}
