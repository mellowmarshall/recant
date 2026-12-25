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
    let used = reachable_words(&by, main);
    let mut open: HashSet<&str> = HashSet::new();
    if let Some(q) = owner {
        let reaches = reverse_reaches(&by, q);
        let mut calls = Vec::new();
        for p in program.procs.iter().filter(|p| p.name.text != MAIN) {
            if reaches.contains(p.name.text.as_str()) {
                calls.clear();
                names(&p.body, &mut open, &mut calls);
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

/// The store words `body` and the procedures it reaches name.
fn reachable_words<'a>(by: &HashMap<&str, &'a Procedure>, body: &'a [Stmt]) -> HashSet<&'a str> {
    let (mut words, mut calls, mut seen) = (HashSet::new(), Vec::new(), HashSet::new());
    names(body, &mut words, &mut calls);
    while let Some(c) = calls.pop() {
        if seen.insert(c)
            && let Some(p) = by.get(c)
        {
            names(&p.body, &mut words, &mut calls);
        }
    }
    words
}

/// The procedures of `by` that reach `target` in one or more calls.
fn reverse_reaches<'a>(by: &HashMap<&'a str, &'a Procedure>, target: &str) -> HashSet<&'a str> {
    let mut rev: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    let mut calls = Vec::new();
    for (&caller, proc) in by {
        proc_calls(&proc.body, &mut calls);
        for callee in calls.drain(..) {
            rev.entry(callee).or_default().push(caller);
        }
    }
    let mut reaches: HashSet<&'a str> = HashSet::new();
    let mut stack: Vec<&'a str> = Vec::new();
    if let Some(callers) = rev.get(target) {
        for &caller in callers {
            if reaches.insert(caller) {
                stack.push(caller);
            }
        }
    }
    while let Some(node) = stack.pop() {
        if let Some(callers) = rev.get(node) {
            for &caller in callers {
                if reaches.insert(caller) {
                    stack.push(caller);
                }
            }
        }
    }
    reaches
}

/// The direct procedure calls and uncalls inside `b`.
fn proc_calls<'a>(b: &'a [Stmt], calls: &mut Vec<&'a str>) {
    for s in b {
        match &s.kind {
            K::If { t, f, .. } => {
                proc_calls(t, calls);
                proc_calls(f, calls);
            }
            K::Loop { b, r, .. } => {
                proc_calls(b, calls);
                proc_calls(r, calls);
            }
            K::Call(p) | K::Uncall(p) => calls.push(&p.text),
            _ => {}
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Name;
    use crate::span::Span;

    fn name(text: &str) -> Name {
        Name {
            text: text.to_string(),
            span: Span::default(),
        }
    }

    fn lit0() -> Expr {
        Expr {
            kind: ExprKind::Lit(0),
            span: Span::default(),
        }
    }

    fn stmt(kind: StmtKind) -> Stmt {
        Stmt {
            kind,
            span: Span::default(),
        }
    }

    fn burn(x: &str) -> Stmt {
        stmt(K::Burn(name(x)))
    }

    fn call(p: &str) -> Stmt {
        stmt(K::Call(name(p)))
    }

    fn uncall(p: &str) -> Stmt {
        stmt(K::Uncall(name(p)))
    }

    fn proc(p: &str, body: Vec<Stmt>) -> Procedure {
        Procedure {
            name: name(p),
            body,
            span: Span::default(),
        }
    }

    fn ref_reaches<'a>(by: &HashMap<&str, &'a Procedure>, body: &'a [Stmt], q: &str) -> bool {
        let (mut words, mut calls, mut seen) = (HashSet::new(), Vec::new(), HashSet::new());
        names(body, &mut words, &mut calls);
        while let Some(c) = calls.pop() {
            if seen.insert(c)
                && let Some(p) = by.get(c)
            {
                names(&p.body, &mut words, &mut calls);
            }
        }
        seen.contains(q)
    }

    fn ref_entry_zero(p: &Program, slots: Range<usize>, owner: Option<&str>) -> Vec<usize> {
        let mut by = HashMap::new();
        for q in &p.procs {
            by.insert(q.name.text.as_str(), q);
        }
        let main = by.get(MAIN).map_or(&[][..], |q| &q.body[..]);
        let used = reachable_words(&by, main);
        let mut open = HashSet::new();
        if let Some(q) = owner {
            for proc in p.procs.iter().filter(|proc| proc.name.text != MAIN) {
                if ref_reaches(&by, &proc.body, q) {
                    names(&proc.body, &mut open, &mut Vec::new());
                }
            }
        }
        slots
            .filter(|&i| {
                let w = p.vars[i].text.as_str();
                used.contains(w) && !open.contains(w)
            })
            .collect()
    }

    #[test]
    fn entry_zero_reverse_graph_matches_reference_across_call_shapes() {
        let vars = ["v0", "v1", "v2", "v3", "v4", "v5", "v6"];
        let p = Program {
            vars: vars.iter().map(|v| name(v)).collect(),
            procs: vec![
                proc("leaf", vec![burn("v1")]),
                proc(
                    "mid",
                    vec![
                        burn("v2"),
                        stmt(K::If {
                            c: lit0(),
                            t: vec![call("leaf")],
                            f: vec![uncall("a")],
                            d: lit0(),
                        }),
                    ],
                ),
                proc("rec", vec![burn("v3"), call("rec"), call("leaf")]),
                proc(
                    "a",
                    vec![
                        burn("v4"),
                        stmt(K::Loop {
                            a: lit0(),
                            b: vec![call("b")],
                            r: vec![call("leaf")],
                            c: lit0(),
                        }),
                    ],
                ),
                proc("b", vec![burn("v5"), uncall("a")]),
                proc("dead", vec![burn("v6"), call("leaf")]),
                proc(MAIN, vec![burn("v0"), call("mid"), call("rec")]),
            ],
            span: Span::default(),
        };

        assert_eq!(entry_zero(&p, 0..7, None), [0, 1, 2, 3, 4, 5]);
        assert_eq!(entry_zero(&p, 0..7, Some("leaf")), [0, 1]);
        assert_eq!(entry_zero(&p, 0..7, Some("rec")), [0, 1, 2, 4, 5]);
        assert_eq!(entry_zero(&p, 0..7, Some("a")), [0, 1, 3]);
        assert_eq!(entry_zero(&p, 0..7, Some("mid")), [0, 1, 2, 3, 4, 5]);
        assert_eq!(entry_zero(&p, 1..6, Some("b")), [1, 3]);

        for owner in [
            None,
            Some(MAIN),
            Some("leaf"),
            Some("mid"),
            Some("rec"),
            Some("a"),
            Some("b"),
            Some("dead"),
            Some("ghost"),
        ] {
            assert_eq!(
                entry_zero(&p, 0..7, owner),
                ref_entry_zero(&p, 0..7, owner),
                "owner={owner:?}"
            );
        }
    }
}
