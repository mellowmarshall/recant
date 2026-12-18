use super::{Checked, Finding, Rule, idle_flow, idle_scope};
use crate::exit::Exit;
use crate::stages::fail;
use recant_ast::ast::{MemOp, Stmt, StmtKind};
use recant_ast::span::Span;
use recant_energy::{Params, WORD_BITS, calibrate::PICKS};
use recant_engine::ledger::null_stop_decision;
use recant_engine::prices::{Prices, Tables};
use recant_mir::{park, wf};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Price {
    set: String,
    threshold: f64,
    pair: f64,
    saving_per_cycle: f64,
}

pub(super) fn params(path: Option<&str>) -> Result<Option<Price>, Exit> {
    let p = match path {
        Some(path) => {
            let src = std::fs::read_to_string(path)
                .map_err(|e| fail(Exit::Usage, format!("{path}: {e}")))?;
            recant_energy::parse(&src).map_err(|e| fail(Exit::Usage, format!("{path}: {e}")))?
        }
        None => recant_energy::default_set(),
    };
    price(&p).map_err(|e| fail(Exit::Diagnostics, e))
}

fn price(p: &Params) -> Result<Option<Price>, String> {
    let name = &p.calibration.name;
    let Some(&(hz, _, _)) = PICKS.iter().find(|(_, pick, _)| pick == name) else {
        return Ok(None);
    };
    let prices = Prices::at(&Tables::committed()?, hz, name)?;
    let eta = p.eta.1.hi;
    let (_, (low, high)) = null_stop_decision(0.0, &prices, eta);
    let threshold = low.max(high);
    let pair = prices.restart.restart + prices.restart.switches;
    let hold = prices.at_eta(prices.hold, eta);
    let saving_per_cycle = hold.0.min(hold.1) - prices.restart.stopped;
    Ok(threshold.is_finite().then(|| Price {
        set: format!("{} {name}, eta {eta}", crate::profile_energy::word(p)),
        threshold,
        pair,
        saving_per_cycle,
    }))
}

/// The composite `burn` statements of a body: for each word that they
/// erase, the spans of the statements that erase it, and the spans of all
/// of them. A statement is composite when it burns more than two words or
/// burns through an exchange with data memory.
fn composite_burns(body: &[Stmt]) -> (BTreeMap<&str, BTreeSet<Span>>, BTreeSet<Span>) {
    let mut sites: BTreeMap<Span, (BTreeSet<&str>, bool)> = BTreeMap::new();
    let mut stack = vec![body];
    while let Some(body) = stack.pop() {
        for stmt in body {
            match &stmt.kind {
                StmtKind::Burn(x) => {
                    sites.entry(stmt.span).or_default().0.insert(&x.text);
                }
                StmtKind::Mem {
                    op: MemOp::Exch, ..
                } => sites.entry(stmt.span).or_default().1 = true,
                StmtKind::If { t, f, .. } => stack.extend([t.as_slice(), f.as_slice()]),
                StmtKind::Loop { b, r, .. } => stack.extend([b.as_slice(), r.as_slice()]),
                _ => {}
            }
        }
    }
    let mut own: BTreeMap<&str, BTreeSet<Span>> = BTreeMap::new();
    let mut erasures = BTreeSet::new();
    for (span, (words, exchange)) in sites {
        if words.len() > 2 || exchange && !words.is_empty() {
            erasures.insert(span);
            for word in words {
                own.entry(word).or_default().insert(span);
            }
        }
    }
    (own, erasures)
}

/// The smallest span that covers `spans`, and how many there are.
fn cover<'a>(spans: impl Iterator<Item = &'a Span>) -> (Span, usize) {
    let (mut start, mut end, mut count) = (usize::MAX, 0usize, 0usize);
    for span in spans {
        start = start.min(span.start);
        end = end.max(span.end);
        count += 1;
    }
    (Span::new(start, end), count)
}

/// The `idle-park` (LINT-003) findings of a module.
///
/// A word that no composite `burn` erased is reported when its idle span
/// has more steps than the break-even threshold. For a word that composite
/// `burn` statements erased, only the steps that the user can park count:
///
/// - when an instruction of the block touches the word after the span, the
///   instructions of the word's own composite `burn` statements are left
///   out (a field cannot be parked in the middle of its own record burn),
///   and the other steps, other composite burns too, count;
/// - when the word stays idle to the exit of the block, the instructions
///   of every composite `burn` statement are left out.
///
/// The finding then gives the count of the steps that remain, and the
/// smallest span that covers them (one span, also when they are not one
/// contiguous range). The scope check of `idle_scope` uses the whole
/// idle span.
pub(super) fn find(checked: &Checked, price: &Price) -> Vec<Finding> {
    let Ok(mir) = wf::check(&checked.mir) else {
        return Vec::new();
    };
    let (sums, _) = park::summaries(&mir);
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for (i, ((proc, info), map)) in mir
        .procs()
        .zip(checked.map.procs.iter().chain([&checked.map.main]))
        .enumerate()
    {
        if checked.library && i == checked.mir.procs.len() {
            continue;
        }
        let index = (i < checked.mir.procs.len()).then_some(i);
        let ast = checked.ast.procs.iter().find(|p| p.name.text == proc.name);
        let (own, erasures) = ast.map(|p| composite_burns(&p.body)).unwrap_or_default();
        let scopes =
            ast.map(|p| idle_scope::Scopes::new(checked.declared, &checked.ast.vars, &p.body));
        for idle in idle_flow::spans(proc, info, &sums, index, price.threshold) {
            let body = &map[idle.block].body[idle.first..=idle.last];
            let (span, _) = cover(body.iter().map(|src| &src.span));
            let var = &checked.mir.vars[idle.slot];
            if scopes.as_ref().is_some_and(|s| !s.open(idle.slot, span)) {
                continue;
            }
            let (span, steps) = match own.get(var.as_str()) {
                None => (span, idle.steps),
                Some(burns) => {
                    let skip = if idle.reused { burns } else { &erasures };
                    let parkable = body.iter().map(|src| &src.span);
                    let (span, steps) = cover(parkable.filter(|s| !skip.contains(s)));
                    if steps == 0 || steps as f64 <= price.threshold {
                        continue;
                    }
                    (span, steps)
                }
            };
            if var.starts_with('$') || !seen.insert((span, var, steps)) {
                continue;
            }
            let saving =
                WORD_BITS as f64 * (steps as f64 * price.saving_per_cycle - price.pair) / 1e-18;
            found.push(Finding {
                rule: Rule::IdlePark,
                span,
                message: format!(
                    "{var} holds zero and is idle for {} R-MIR steps (break-even {:.6} cycles, estimated saving {:.3} aJ per word, {})",
                    steps, price.threshold, saving, price.set
                ),
                suggestion: format!("Consider parkz {var} and wakez {var} around the idle span"),
                edit: None,
            });
        }
    }
    found
}
