use crate::ast::StmtKind as K;
use crate::ast::{Expr, ExprKind, Procedure, Program, Stmt, StmtKind};
use crate::check::MAIN;
use crate::contracts::{LoopSpec, Loops};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// The slots (store indexes `slots`) of `program` that are zero when its
/// `main`, the subject, starts: exactly those of `main` and the
/// procedures it reaches, since a local's slot is zero outside its scope
/// and no scope of theirs is open at the subject's entry, less those of a
/// procedure that reaches `owner` (the subject procedure of a contract
/// without parameters, whose recursive call may enter it inside a scope).
/// A parameterized procedure is never recursive (`R-WF-013`): its owner
/// is `None`.
pub(crate) fn entry_zero(
    program: &Program,
    slots: Range<usize>,
    owner: Option<&str>,
) -> Vec<usize> {
    let by: HashMap<&str, &Procedure> = (program.procs.iter())
        .map(|p| (p.name.text.as_str(), p))
        .collect();
    let main = by.get(MAIN).map_or(&[][..], |p| &p.body[..]);
    let (used, _) = closure(&by, main);
    let mut open: HashSet<&str> = HashSet::new();
    if let Some(q) = owner {
        for p in program.procs.iter().filter(|p| p.name.text != MAIN) {
            if closure(&by, &p.body).1.contains(q) {
                names(&p.body, &mut open, &mut Vec::new());
            }
        }
    }
    slots
        .filter(|&i| {
            let w = program.vars[i].text.as_str();
            used.contains(w) && !open.contains(w)
        })
        .collect()
}

/// The store words `body` and the procedures it reaches name, and the
/// procedures it reaches.
fn closure<'a>(
    by: &HashMap<&str, &'a Procedure>,
    body: &'a [Stmt],
) -> (HashSet<&'a str>, HashSet<&'a str>) {
    let (mut words, mut calls, mut seen) = (HashSet::new(), Vec::new(), HashSet::new());
    names(body, &mut words, &mut calls);
    while let Some(c) = calls.pop() {
        if seen.insert(c)
            && let Some(p) = by.get(c)
        {
            names(&p.body, &mut words, &mut calls);
        }
    }
    (words, seen)
}

/// The store words `b` names into `words`, the procedures it calls into
/// `calls`.
fn names<'a>(b: &'a [Stmt], words: &mut HashSet<&'a str>, calls: &mut Vec<&'a str>) {
    for s in b {
        match &s.kind {
            K::Skip => {}
            K::Update { x, e, .. } | K::Mem { x, e, .. } => {
                words.insert(&x.text);
                expr_names(e, words);
            }
            K::Swap(x, y) => {
                words.insert(&x.text);
                words.insert(&y.text);
            }
            K::Park { x, .. }
            | K::Wake { x, .. }
            | K::Burn(x)
            | K::InExch(x)
            | K::InEnd(x)
            | K::OutCommit(x) => {
                words.insert(&x.text);
            }
            K::If { c, t, f, d } => {
                expr_names(c, words);
                expr_names(d, words);
                names(t, words, calls);
                names(f, words, calls);
            }
            K::Loop { a, b, r, c } => {
                expr_names(a, words);
                expr_names(c, words);
                names(b, words, calls);
                names(r, words, calls);
            }
            K::Call(p) | K::Uncall(p) => calls.push(&p.text),
        }
    }
}

fn expr_names<'a>(e: &'a Expr, words: &mut HashSet<&'a str>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => {
            words.insert(&x.text);
        }
        ExprKind::Bin(_, a, b) => {
            expr_names(a, words);
            expr_names(b, words);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_names(a, words),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| expr_names(a, words)),
    }
}
/// The number of loops of `body`.
fn count(body: &[Stmt]) -> usize {
    (body.iter())
        .map(|s| match &s.kind {
            StmtKind::If { t, f, .. } => count(t) + count(f),
            StmtKind::Loop { b, r, .. } => 1 + count(b) + count(r),
            _ => 0,
        })
        .sum()
}

/// The specs of each procedure of `program`, from `table`: a procedure
/// whose entry does not match its loops has none.
pub(crate) fn aligned(program: &Program, table: &Loops) -> Vec<Vec<Option<LoopSpec>>> {
    (program.procs.iter())
        .map(|q| {
            let n = count(&q.body);
            (table.get(&q.name.text))
                .filter(|l| l.len() == n)
                .cloned()
                .unwrap_or_else(|| vec![None; n])
        })
        .collect()
}
