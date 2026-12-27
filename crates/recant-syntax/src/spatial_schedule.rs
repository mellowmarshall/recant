#![doc = "Law L13 schedule analysis. Compose prefix extrema instead of expanding loops or call paths."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::spatial::SpatialGraph;
use crate::spatial_check::{endpoint_alias, ownership};
use crate::spatial_moves::Moves;
use crate::spatial_parse::constant;
use crate::structs::StructLayout;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::BTreeMap;

fn imbalance(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::ChannelImbalance, span, message)
}

/// Relative to the entry count, the least and greatest occupancies reached
/// on any path, the common exit displacement, and the maximum output size.
#[derive(Clone, Default)]
struct Balance {
    min: i64,
    max: i64,
    delta: i64,
    commits: u64,
    low: Span,
    high: Span,
}

impl Balance {
    fn append(&mut self, rhs: &Self) {
        let low = self.delta.saturating_add(rhs.min);
        let high = self.delta.saturating_add(rhs.max);
        if low < self.min {
            self.min = low;
            self.low = rhs.low;
        }
        if high > self.max {
            self.max = high;
            self.high = rhs.high;
        }
        self.delta = self.delta.saturating_add(rhs.delta);
        self.commits = self.commits.saturating_add(rhs.commits);
    }

    fn invert(&mut self, span: Span) -> Result<(), Diagnostic> {
        if self.commits != 0 {
            return Err(imbalance(
                span,
                "cannot reverse a schedule across a commit horizon",
            ));
        }
        self.min = self.min.saturating_sub(self.delta);
        self.max = self.max.saturating_sub(self.delta);
        self.delta = self.delta.saturating_neg();
        self.low = span;
        self.high = span;
        Ok(())
    }
}

#[derive(Clone, Default)]
struct Summary {
    queues: BTreeMap<String, Balance>,
    moves: Moves,
}

impl Summary {
    fn append(&mut self, next: Self) -> Result<(), Diagnostic> {
        for (name, balance) in next.queues {
            self.queues.entry(name).or_default().append(&balance);
        }
        self.moves.append(next.moves)
    }

    fn branch(&mut self, mut other: Self, span: Span) -> Result<(), Diagnostic> {
        for name in other.queues.keys() {
            self.queues.entry(name.clone()).or_default();
        }
        for (name, a) in &mut self.queues {
            let b = other.queues.remove(name).unwrap_or_default();
            if a.delta != b.delta {
                return Err(imbalance(
                    span,
                    format!("branches leave different counts on channel `{name}`"),
                ));
            }
            if b.min < a.min {
                a.min = b.min;
                a.low = b.low;
            }
            if b.max > a.max {
                a.max = b.max;
                a.high = b.high;
            }
            a.commits = a.commits.max(b.commits);
        }
        self.moves.branch(other.moves);
        Ok(())
    }

    fn repeat(mut self, count: Option<i128>, span: Span) -> Result<Self, Diagnostic> {
        if count == Some(0) {
            return Ok(Self::default());
        }
        if count == Some(1) {
            return Ok(self);
        }
        self.moves.append(self.moves.clone())?;
        for (name, b) in &mut self.queues {
            if count.is_none() && (b.delta != 0 || b.commits != 0) {
                return Err(imbalance(
                    span,
                    format!("channel `{name}` requires a bounded transfer count"),
                ));
            }
            let n = i64::try_from(count.unwrap_or(1)).unwrap_or(i64::MAX);
            let shift = b.delta.saturating_mul(n - 1);
            b.min = b.min.saturating_add(shift.min(0));
            b.max = b.max.saturating_add(shift.max(0));
            b.delta = b.delta.saturating_mul(n);
            b.commits = b.commits.saturating_mul(n as u64);
        }
        Ok(self)
    }
}

struct Schedule<'a> {
    r: Reader<'a>,
    layout: &'a StructLayout,
    procs: BTreeMap<String, &'a Cst>,
    summaries: BTreeMap<String, Summary>,
}

impl Schedule<'_> {
    fn trips(&self, node: &Cst) -> Option<i128> {
        let [a, b] = kids(node, Expression)[..] else {
            return None;
        };
        let lo = constant(&self.r, a, self.layout)?;
        let hi = constant(&self.r, b, self.layout)?;
        let end = i128::from(hi) + i128::from(!kids(node, InclusiveRange).is_empty());
        let mods = self.r.range_modifiers(node).ok()?;
        let stride = mods.stride(self.layout, self.r.span(node)).ok()?;
        Some(mods.sequence(i128::from(lo), end, stride).count)
    }

    fn analyze(&self, node: &Cst) -> Result<Summary, Diagnostic> {
        let r = &self.r;
        let span = r.span(node);
        let mut result = Summary::default();
        match node.rule {
            ChannelStatement => {
                let name = r.name(kids(node, Identifier)[0])?.text;
                let op = r.toks[node.start].text.as_str();
                let delta = if op == "send" { 1i64 } else { -1 };
                result.queues.insert(
                    name,
                    Balance {
                        min: delta.min(0),
                        max: delta.max(0),
                        delta,
                        commits: u64::from(op == "commit"),
                        low: span,
                        high: span,
                    },
                );
            }
            CallStatement | UncallStatement => {
                if let Some(id) = kids(node, Identifier).first() {
                    let name = r.name(id)?.text;
                    if let Some(summary) = self.summaries.get(&name) {
                        result = summary.clone();
                        if node.rule == UncallStatement {
                            for balance in result.queues.values_mut() {
                                balance.invert(span)?;
                            }
                        }
                        result.moves.call(r, self.procs[&name], node)?;
                    }
                }
                return Ok(result);
            }
            IfStatement | ModernIfLet | MatchStatement => {
                let rule = if node.rule == MatchStatement {
                    MatchArm
                } else {
                    Statements
                };
                let mut arms = kids(node, rule).into_iter();
                if let Some(first) = arms.next() {
                    result = self.analyze(first)?;
                    if rule == Statements && arms.len() == 0 {
                        result.branch(Summary::default(), span)?;
                    }
                    for arm in arms {
                        result.branch(self.analyze(arm)?, span)?;
                    }
                }
                return Ok(result);
            }
            WithStatement => {
                let [setup, body] = kids(node, Statements)[..] else {
                    return Err(r.odd(node));
                };
                let setup_effect = self.analyze(setup)?;
                if let Some(b) = setup_effect.queues.values().next() {
                    return Err(ownership(
                        if b.min < 0 { b.low } else { b.high },
                        "channel operations are forbidden in a with setup, including calls",
                    ));
                }
                return self.analyze(body);
            }
            LoopStatement => {
                let mut parts = kids(node, Statements).into_iter();
                let body = self.analyze(parts.next().ok_or_else(|| r.odd(node))?)?;
                let mut cycle = body.clone();
                if let Some(step) = parts.next() {
                    cycle.append(self.analyze(step)?)?;
                }
                result = cycle.repeat(None, span)?;
                result.append(body)?;
                return Ok(result);
            }
            Statements | Statement | LocalStatement | ForStatement | MatchArm | Procedure => {
                for child in &node.kids {
                    if matches!(child.rule, Statement | Statements) || node.rule == Statement {
                        result.append(self.analyze(child)?)?;
                    }
                }
                if matches!(node.rule, LocalStatement | ForStatement)
                    && let Some(id) = kids(node, Identifier).first()
                {
                    result.moves.forget(&r.name(id)?.text);
                }
                if node.rule == ForStatement {
                    return result.repeat(self.trips(node), span);
                }
                return Ok(result);
            }
            _ => {}
        }
        result.moves = Moves::statement(r, node);
        Ok(result)
    }
}

fn check_endpoints<'a>(
    r: &Reader<'a>,
    node: &Cst,
    procedure: &'a str,
    owners: &mut BTreeMap<(&'a str, bool), &'a str>,
) -> Result<(), Diagnostic> {
    if node.rule == ChannelStatement {
        let channel = r.toks[kids(node, Identifier)[0].start].text.as_str();
        let send = r.toks[node.start].text == "send";
        if let Some(previous) = owners.insert((channel, send), procedure)
            && previous != procedure
        {
            return Err(endpoint_alias(r.span(node), previous, channel));
        }
        return Ok(());
    }
    for child in &node.kids {
        check_endpoints(r, child, procedure, owners)?;
    }
    Ok(())
}

/// Analyze each procedure once, with its callees already summarized.
pub(crate) fn check(
    tree: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    graph: &SpatialGraph,
) -> Result<BTreeMap<String, u32>, Diagnostic> {
    let r = Reader::new(tokens);
    let mut procs = BTreeMap::new();
    for proc in kids(tree, Procedure) {
        procs.insert(r.name(kids(proc, Identifier)[0])?.text, proc);
    }
    let mut owners = BTreeMap::new();
    for (name, proc) in &procs {
        check_endpoints(&r, proc, name, &mut owners)?;
    }
    let order = crate::spatial_calls::order(&r, &procs, graph)?;
    let mut schedule = Schedule {
        r,
        layout,
        procs,
        summaries: BTreeMap::new(),
    };
    for name in order.ready {
        let proc = schedule.procs[&name];
        let summary = schedule.analyze(proc)?;
        summary.moves.parameters(&schedule.r, proc)?;
        schedule.summaries.insert(name, summary);
    }
    let mut recursive = None;
    for name in order.blocked {
        let proc = schedule.procs[&name];
        let summary = schedule.analyze(proc)?;
        summary.moves.parameters(&schedule.r, proc)?;
        if !summary.queues.is_empty() {
            recursive.get_or_insert(schedule.r.span(proc));
        }
    }
    if let Some(span) = recursive {
        return Err(imbalance(
            span,
            "a channel schedule cannot depend on recursion",
        ));
    }
    let mut commits = BTreeMap::new();
    for ch in &graph.channels {
        let Some(first) = ch.sites.first() else {
            continue;
        };
        let Some(main) = schedule.summaries.get("main") else {
            return Err(imbalance(
                first.span,
                "a spatial schedule needs a non-recursive main call graph",
            ));
        };
        let Some(b) = main.queues.get(&ch.name) else {
            return Err(imbalance(
                first.span,
                format!("channel `{}` is never scheduled by main", ch.name),
            ));
        };
        if b.min < 0 {
            return Err(imbalance(
                b.low,
                format!("channel `{}` would block on an empty FIFO", ch.name),
            ));
        }
        if b.max > i64::from(ch.capacity) {
            return Err(imbalance(
                b.high,
                format!("channel `{}` exceeds capacity {}", ch.name, ch.capacity),
            ));
        }
        if b.delta != 0 {
            return Err(imbalance(
                b.high,
                format!("channel `{}` has {} unconsumed elements", ch.name, b.delta),
            ));
        }
        commits.insert(
            ch.name.clone(),
            u32::try_from(b.commits)
                .map_err(|_| imbalance(first.span, "too many commits for the output store"))?,
        );
    }
    Ok(commits)
}
