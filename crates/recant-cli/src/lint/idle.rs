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

/// The words that the composite `burn` statements of a body erase, and the
/// spans of those statements. A statement is composite when it burns more
/// than two words or burns through an exchange with data memory.
fn composite_burns(body: &[Stmt]) -> (BTreeSet<&str>, BTreeSet<Span>) {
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
    let mut erased = BTreeSet::new();
    let mut erasures = BTreeSet::new();
    for (span, (words, exchange)) in sites {
        if words.len() > 2 || exchange && !words.is_empty() {
            erasures.insert(span);
            erased.extend(words);
        }
    }
    (erased, erasures)
}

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
        let (erased, erasures) = ast.map(|p| composite_burns(&p.body)).unwrap_or_default();
        let scopes =
            ast.map(|p| idle_scope::Scopes::new(checked.declared, &checked.ast.vars, &p.body));
        for idle in idle_flow::spans(proc, info, &sums, index, price.threshold) {
            let body = &map[idle.block].body[idle.first..=idle.last];
            let mut start = usize::MAX;
            let mut end = 0usize;
            for src in body {
                start = start.min(src.span.start);
                end = end.max(src.span.end);
            }
            let span = Span::new(start, end);
            let var = &checked.mir.vars[idle.slot];
            if scopes.as_ref().is_some_and(|s| !s.open(idle.slot, span)) {
                continue;
            }
            if erased.contains(var.as_str()) && body.iter().all(|s| erasures.contains(&s.span)) {
                continue;
            }
            if var.starts_with('$') || !seen.insert((span, var, idle.steps)) {
                continue;
            }
            let saving = WORD_BITS as f64
                * (idle.steps as f64 * price.saving_per_cycle - price.pair)
                / 1e-18;
            found.push(Finding {
                rule: Rule::IdlePark,
                span,
                message: format!(
                    "{var} holds zero and is idle for {} R-MIR steps (break-even {:.6} cycles, estimated saving {:.3} aJ per word, {})",
                    idle.steps, price.threshold, saving, price.set
                ),
                suggestion: format!("Consider parkz {var} and wakez {var} around the idle span"),
                edit: None,
            });
        }
    }
    found
}
