use recant_ast::ast::{BinOp, Expr, ExprKind, Program, Spelled, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use recant_mir::eval::{apply, eval};
use recant_mir::invert;
use recant_mir::ir::Expr as MirExpr;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, PartialEq, Eq)]
struct Update {
    inverse: UpdateOp,
    expr: Expr,
    reads: HashSet<String>,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Fact {
    word: Option<u32>,
    update: Option<Update>,
}

type Facts = HashMap<String, Fact>;

pub(super) struct Proof {
    source: Option<(UpdateOp, Span)>,
    replacements: BTreeMap<usize, StmtKind>,
}

impl Proof {
    pub(super) fn source_operand(&self) -> Option<(&'static str, Span)> {
        self.source.map(|(op, span)| (op.spelling(), span))
    }

    pub(super) fn normalized(&self, original: &Program, span: Span) -> Option<Program> {
        let mut normalized = original.clone();
        let mut count = 0;
        for (p, proc) in normalized.procs.iter_mut().enumerate() {
            let mut stack = vec![&mut proc.body];
            while let Some(body) = stack.pop() {
                for stmt in body {
                    if stmt.span == span && matches!(stmt.kind, StmtKind::Burn(_)) {
                        stmt.kind = self.replacements.get(&p)?.clone();
                        count += 1;
                    }
                    match &mut stmt.kind {
                        StmtKind::If { t, f, .. } => stack.extend([t, f]),
                        StmtKind::Loop { b, r, .. } => stack.extend([b, r]),
                        _ => {}
                    }
                }
            }
        }
        (count == self.replacements.len()).then_some(normalized)
    }
}

pub(super) fn prove(p: &Program) -> BTreeMap<Span, Proof> {
    let inverse = inverse_callees(p);
    let mut seen = BTreeMap::new();
    for (i, proc) in p.procs.iter().enumerate() {
        let mut scan = Scan {
            proc: i,
            allow: !inverse.contains(proc.name.text.as_str()),
            seen: &mut seen,
        };
        scan.body(&proc.body, &mut Facts::new());
    }
    seen.into_iter()
        .filter_map(|(span, proof)| Some((span, proof?)))
        .collect()
}

fn inverse_callees(p: &Program) -> HashSet<&str> {
    let mut callees = HashMap::<&str, Vec<&str>>::new();
    let mut todo = Vec::new();
    for proc in &p.procs {
        let mut stack = vec![proc.body.as_slice()];
        let targets = callees.entry(&proc.name.text).or_default();
        while let Some(body) = stack.pop() {
            for stmt in body {
                match &stmt.kind {
                    StmtKind::Call(name) => targets.push(&name.text),
                    StmtKind::Uncall(name) => {
                        targets.push(&name.text);
                        todo.push(name.text.as_str());
                    }
                    StmtKind::If { t, f, .. } => stack.extend([t.as_slice(), f.as_slice()]),
                    StmtKind::Loop { b, r, .. } => stack.extend([b.as_slice(), r.as_slice()]),
                    _ => {}
                }
            }
        }
    }
    let mut inverse = HashSet::new();
    while let Some(name) = todo.pop() {
        if inverse.insert(name) {
            todo.extend(callees.get(name).into_iter().flatten().copied());
        }
    }
    inverse
}

struct Scan<'a> {
    proc: usize,
    allow: bool,
    seen: &'a mut BTreeMap<Span, Option<Proof>>,
}

impl Scan<'_> {
    fn body(&mut self, body: &[Stmt], facts: &mut Facts) {
        for stmt in body {
            match &stmt.kind {
                StmtKind::Update { op, x, e } => update(facts, &x.text, *op, e),
                StmtKind::Swap(x, y) => {
                    let left = facts.get(&x.text).and_then(|fact| fact.word);
                    let right = facts.get(&y.text).and_then(|fact| fact.word);
                    put(facts, &x.text, right);
                    put(facts, &y.text, left);
                }
                StmtKind::Mem { x, .. } | StmtKind::InExch(x) | StmtKind::InEnd(x) => {
                    put(facts, &x.text, None)
                }
                StmtKind::Park { z, x } | StmtKind::Wake { z, x } => {
                    if *z {
                        refine_word(facts, &x.text, 0);
                    }
                }
                StmtKind::Burn(x) => {
                    self.burn(stmt, facts);
                    put(facts, &x.text, Some(0));
                }
                StmtKind::Call(_) | StmtKind::Uncall(_) => facts.clear(),
                StmtKind::Skip | StmtKind::OutCommit(_) => {}
                StmtKind::If { c, t, f, d } => {
                    let condition = constant(c, facts);
                    let mut otherwise = facts.clone();
                    refine(facts, c, true);
                    refine(&mut otherwise, c, false);
                    self.body(t, facts);
                    self.body(f, &mut otherwise);
                    refine(facts, d, true);
                    refine(&mut otherwise, d, false);
                    match condition {
                        Some(0) => *facts = otherwise,
                        Some(_) => {}
                        None => facts.retain(|name, known| otherwise.get(name) == Some(known)),
                    }
                }
                StmtKind::Loop { b, r, c, .. } => {
                    forget_writes(facts, b);
                    forget_writes(facts, r);
                    let mut part = facts.clone();
                    self.body(b, &mut part);
                    refine(&mut part, c, false);
                    self.body(r, &mut part);
                    refine(facts, c, true);
                }
            }
        }
    }

    fn burn(&mut self, stmt: &Stmt, facts: &Facts) {
        let StmtKind::Burn(x) = &stmt.kind else {
            return;
        };
        let replacement = facts.get(&x.text).and_then(|fact| {
            if !self.allow {
                return None;
            }
            if fact.word == Some(0) {
                Some((None, StmtKind::Skip))
            } else {
                let update = fact.update.as_ref()?;
                Some((
                    Some((update.inverse, update.expr.span)),
                    StmtKind::Update {
                        op: update.inverse,
                        x: x.clone(),
                        e: update.expr.clone(),
                    },
                ))
            }
        });
        let Some((source, kind)) = replacement else {
            self.seen.insert(stmt.span, None);
            return;
        };
        let entry = self.seen.entry(stmt.span).or_insert_with(|| {
            Some(Proof {
                source,
                replacements: BTreeMap::new(),
            })
        });
        if let Some(proof) = entry
            && (source != proof.source || proof.replacements.insert(self.proc, kind).is_some())
        {
            *entry = None;
        }
    }
}

fn forget_writes(facts: &mut Facts, body: &[Stmt]) {
    let mut stack = vec![body];
    while let Some(body) = stack.pop() {
        for stmt in body {
            match &stmt.kind {
                StmtKind::Update { x, .. }
                | StmtKind::Mem { x, .. }
                | StmtKind::Burn(x)
                | StmtKind::InExch(x)
                | StmtKind::InEnd(x)
                | StmtKind::Park { x, .. }
                | StmtKind::Wake { x, .. } => {
                    put(facts, &x.text, None);
                }
                StmtKind::Swap(x, y) => {
                    put(facts, &x.text, None);
                    put(facts, &y.text, None);
                }
                StmtKind::If { t, f, .. } => stack.extend([t.as_slice(), f.as_slice()]),
                StmtKind::Loop { b, r, .. } => stack.extend([b.as_slice(), r.as_slice()]),
                StmtKind::Call(_) | StmtKind::Uncall(_) => {
                    facts.clear();
                    return;
                }
                StmtKind::Skip | StmtKind::OutCommit(_) => {}
            }
        }
    }
}

fn put(facts: &mut Facts, name: &str, word: Option<u32>) {
    facts.retain(|key, fact| {
        if key == name {
            return false;
        }
        if fact
            .update
            .as_ref()
            .is_some_and(|update| update.reads.contains(name))
        {
            fact.update = None;
        }
        fact.word.is_some() || fact.update.is_some()
    });
    if let Some(word) = word {
        refine_word(facts, name, word);
    }
}

fn refine_word(facts: &mut Facts, name: &str, word: u32) {
    facts.entry(name.to_owned()).or_default().word = Some(word);
}

fn refine(facts: &mut Facts, cond: &Expr, truth: bool) {
    match &cond.kind {
        ExprKind::Var(x) if !truth => refine_word(facts, &x.text, 0),
        ExprKind::Not(inner) => refine(facts, inner, !truth),
        ExprKind::Bin(BinOp::Eq, a, b) if truth => {
            for (var, value) in [(a, b), (b, a)] {
                if let ExprKind::Var(name) = &var.kind
                    && let Some(word) = constant(value, facts)
                {
                    refine_word(facts, &name.text, word);
                }
            }
        }
        _ => {}
    }
}

fn update(facts: &mut Facts, x: &str, op: UpdateOp, expr: &Expr) {
    let previous = facts.get(x).cloned().unwrap_or_default();
    let word = previous
        .word
        .zip(constant(expr, facts))
        .map(|(a, b)| apply(op, a, b));
    let undone = previous
        .update
        .as_ref()
        .is_some_and(|u| u.inverse == op && same_expr(&u.expr, expr));
    put(facts, x, if undone { Some(0) } else { word });
    if previous.word == Some(0)
        && matches!(op, UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor)
        && word != Some(0)
    {
        let mut reads = HashSet::new();
        let _ = mir_expr(expr, &mut |name| {
            reads.insert(name.to_owned());
            Some(0)
        });
        facts.entry(x.to_owned()).or_default().update = Some(Update {
            inverse: invert::op(op),
            expr: expr.clone(),
            reads,
        });
    }
}

fn same_expr(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Lit(a), ExprKind::Lit(b)) => a == b,
        (ExprKind::Var(a), ExprKind::Var(b)) => a.text == b.text,
        (ExprKind::Not(a), ExprKind::Not(b)) => same_expr(a, b),
        (ExprKind::Bin(a, al, ar), ExprKind::Bin(b, bl, br)) => {
            a == b && same_expr(al, bl) && same_expr(ar, br)
        }
        (ExprKind::Shift(a, x, n), ExprKind::Shift(b, y, k)) => a == b && n == k && same_expr(x, y),
        (ExprKind::Wide(a, x), ExprKind::Wide(b, y)) => {
            a == b && x.iter().zip(y.iter()).all(|(x, y)| same_expr(x, y))
        }
        _ => false,
    }
}

fn constant(expr: &Expr, facts: &Facts) -> Option<u32> {
    eval(&mir_expr(expr, &mut |name| facts.get(name)?.word)?, &|_| {
        None
    })
}

fn mir_expr(expr: &Expr, read: &mut impl FnMut(&str) -> Option<u32>) -> Option<MirExpr> {
    Some(match &expr.kind {
        ExprKind::Lit(x) => MirExpr::Lit(*x),
        ExprKind::Var(x) => MirExpr::Lit(read(&x.text)?),
        ExprKind::Not(x) => MirExpr::Not(Box::new(mir_expr(x, read)?)),
        ExprKind::Bin(op, a, b) => MirExpr::Bin(
            *op,
            Box::new(mir_expr(a, read)?),
            Box::new(mir_expr(b, read)?),
        ),
        ExprKind::Shift(op, x, n) => MirExpr::Shift(*op, Box::new(mir_expr(x, read)?), *n),
        ExprKind::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let args = [a0, a1, b0, b1].map(|a| mir_expr(a, read));
            let [a0, a1, b0, b1] = args;
            MirExpr::Wide(*lane, Box::new([a0?, a1?, b0?, b1?]))
        }
    })
}
