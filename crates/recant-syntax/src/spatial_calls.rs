use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::{Reader, kids};
use crate::spatial::SpatialGraph;
use crate::spatial_check::method_endpoint;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{BTreeMap, VecDeque};

type Callers = BTreeMap<String, Vec<(String, Span)>>;

pub(crate) struct Order {
    pub(crate) ready: Vec<String>,
    pub(crate) blocked: Vec<String>,
}

fn dependencies(
    r: &Reader<'_>,
    node: &Cst,
    calls: &mut BTreeMap<String, Span>,
) -> Result<(), Diagnostic> {
    if matches!(node.rule, CallStatement | UncallStatement) {
        let id = kids(node, Identifier)
            .first()
            .copied()
            .ok_or_else(|| r.odd(node))?;
        let name = r.name(id)?;
        calls.entry(name.text).or_insert(name.span);
        return Ok(());
    }
    for child in &node.kids {
        dependencies(r, child, calls)?;
    }
    Ok(())
}

fn isolation(callers: &Callers, owners: BTreeMap<String, &str>) -> Result<(), Diagnostic> {
    let mut pending: VecDeque<_> = owners.keys().cloned().collect();
    let mut reaches: BTreeMap<_, _> = owners
        .iter()
        .map(|(n, &region)| (n.clone(), Some(region)))
        .collect();
    while let Some(name) = pending.pop_front() {
        let region = reaches[&name];
        for (caller, span) in callers.get(&name).into_iter().flatten() {
            if let Some(&owner) = owners.get(caller)
                && region != Some(owner)
            {
                return Err(Diagnostic::new(
                    Code::CrossRegionAccess,
                    *span,
                    format!("a call from region `{owner}` reaches another region"),
                ));
            }
            let next = match reaches.get(caller) {
                Some(current) if current.is_none() || *current == region => continue,
                Some(_) => None,
                None => region,
            };
            reaches.insert(caller.clone(), next);
            pending.push_back(caller.clone());
        }
    }
    Ok(())
}

pub(crate) fn order(
    r: &Reader<'_>,
    procs: &BTreeMap<String, &Cst>,
    graph: &SpatialGraph,
) -> Result<Order, Diagnostic> {
    let mut callers = Callers::new();
    let mut counts = BTreeMap::new();
    let mut owners = BTreeMap::new();
    let mut pending = VecDeque::new();
    for (name, proc) in procs {
        let span = r.span(proc);
        let owner = graph
            .regions
            .iter()
            .find(|reg| reg.span.start <= span.start && span.end <= reg.span.end)
            .map(|reg| reg.name.as_str())
            .or_else(|| method_endpoint(proc, r.toks, &graph.channels));
        if let Some(owner) = owner {
            owners.insert(name.clone(), owner);
        }
        let mut calls = BTreeMap::new();
        dependencies(r, proc, &mut calls)?;
        calls.retain(|n, _| procs.contains_key(n));
        if calls.is_empty() {
            pending.push_back(name.clone());
        }
        counts.insert(name.clone(), calls.len());
        for (dep, span) in calls {
            callers.entry(dep).or_default().push((name.clone(), span));
        }
    }
    isolation(&callers, owners)?;
    let mut ready = Vec::new();
    while let Some(name) = pending.pop_front() {
        for (caller, _) in callers.remove(&name).unwrap_or_default() {
            let count = counts.get_mut(&caller).expect("known caller");
            *count -= 1;
            if *count == 0 {
                pending.push_back(caller);
            }
        }
        ready.push(name);
    }
    let blocked = counts
        .into_iter()
        .filter_map(|(n, count)| (count > 0).then_some(n))
        .collect();
    Ok(Order { ready, blocked })
}
