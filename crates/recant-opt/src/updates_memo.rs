//! Canonical structural e-graph memoization and deterministic parallel
//! pre-saturation for [`crate::updates`].

use crate::egraph::EGraph;
use crate::extract::{self, Choice};
use crate::pass::Place;
use crate::pipeline_flags;
use crate::rules::rules;
use crate::saturate::{self, Stop};
use crate::shape::{Check, Shape};
use recant_mir::ir::{Expr, Instr, Module, UpdateOp};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const PAR_SHAPE_THRESHOLD: usize = 4;
pub(crate) const MAX_OPT_WORKERS: usize = 12;

/// Resolve the worker thread count for a parallel precomputation stage.
pub(crate) fn resolve_workers(
    work_items: usize,
    threshold: usize,
    override_workers: Option<usize>,
) -> usize {
    if work_items < 2 {
        return 1;
    }
    if let Some(n) = override_workers {
        return n.clamp(1, MAX_OPT_WORKERS).min(work_items);
    }
    if work_items < threshold {
        return 1;
    }
    let avail = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    avail.clamp(1, MAX_OPT_WORKERS).min(work_items)
}

/// Cached saturation, extraction, and sampled-check metadata for one
/// `(UpdateOp, canonical Expr)` entry.
pub(crate) struct Found {
    pub(crate) stop: Stop,
    pub(crate) nodes: usize,
    pub(crate) choice: Option<Choice>,
    pub(crate) checked: Option<(Check, bool)>,
}

/// Fast path for a literal operand `x op= k`, requiring no e-graph work.
pub(crate) fn literal_found(op: UpdateOp, k: u32) -> Found {
    let choice = (recant_mir::eval::apply(op, 1, k) == 1).then_some(Choice::Drop);
    Found {
        stop: Stop::Saturated,
        nodes: 1,
        choice,
        checked: None,
    }
}

/// Fallback single-entry saturation and extraction for one `(op, shape_expr)`.
pub(crate) fn saturate_one(op: UpdateOp, e: &Expr, vars: usize) -> Found {
    if let Expr::Lit(k) = *e {
        return literal_found(op, k);
    }
    let mut g = EGraph::new();
    let root = g.add_expr(e);
    let stop = saturate::saturate(&mut g, rules());
    let choice = match stop {
        Stop::Conflict => None,
        _ => extract::best(&g, root, vars, op, e),
    };
    Found {
        stop,
        nodes: g.size(),
        choice,
        checked: None,
    }
}

struct ShapeTask {
    expr: Expr,
    ops: Vec<UpdateOp>,
}

fn collect_tasks(m: &Module) -> Vec<ShapeTask> {
    let mut index: HashMap<Expr, usize> = HashMap::new();
    let mut tasks: Vec<ShapeTask> = Vec::new();
    for place in Place::all(m) {
        let proc = place.of(m);
        for b in &proc.blocks {
            if pipeline_flags::block_skips(b) {
                continue;
            }
            for ins in b.body.iter().rev() {
                let Instr::Update { op, e, .. } = ins else {
                    continue;
                };
                if matches!(e, Expr::Val(_) | Expr::Lit(_)) || e.can_assert() {
                    continue;
                }
                let shape = Shape::of(e);
                if let Some(&idx) = index.get(&shape.expr) {
                    if !tasks[idx].ops.contains(op) {
                        tasks[idx].ops.push(*op);
                    }
                } else {
                    let idx = tasks.len();
                    index.insert(shape.expr.clone(), idx);
                    tasks.push(ShapeTask {
                        expr: shape.expr,
                        ops: vec![*op],
                    });
                }
            }
        }
    }
    tasks
}

type ShapeResults = Vec<(UpdateOp, Found)>;

fn saturate_task(task: &ShapeTask, vars: usize) -> ShapeResults {
    let mut g = EGraph::new();
    let root = g.add_expr(&task.expr);
    let (stop, work) = recant_meter::measure(|| saturate::saturate(&mut g, rules()));
    for _ in 1..task.ops.len() {
        recant_meter::charge_work(&work);
    }
    let nodes = g.size();
    let choices = match stop {
        Stop::Conflict => vec![None; task.ops.len()],
        _ => extract::best_many(&g, root, vars, &task.ops, &task.expr),
    };
    task.ops
        .iter()
        .copied()
        .zip(choices)
        .map(|(op, choice)| {
            (
                op,
                Found {
                    stop,
                    nodes,
                    choice,
                    checked: None,
                },
            )
        })
        .collect()
}

/// Pre-saturate and extract every unique canonical update operand shape across
/// all eligible blocks in `m`, deduplicating saturation across `UpdateOp`s and
/// fanning out deterministically across bounded worker threads when work
/// exceeds [`PAR_SHAPE_THRESHOLD`].
pub(crate) fn precompute_shapes(
    m: &Module,
    workers_override: Option<usize>,
) -> HashMap<(UpdateOp, Expr), Found> {
    let tasks = collect_tasks(m);
    if tasks.is_empty() {
        return HashMap::new();
    }
    let vars = m.vars.len();
    let total_entries: usize = tasks.iter().map(|t| t.ops.len()).sum();
    let mut out = HashMap::with_capacity(total_entries);
    let workers = resolve_workers(tasks.len(), PAR_SHAPE_THRESHOLD, workers_override);
    if workers <= 1 {
        for task in tasks {
            let results = saturate_task(&task, vars);
            for (op, found) in results {
                out.insert((op, task.expr.clone()), found);
            }
        }
        return out;
    }
    let _ = rules();
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_unstable_by_key(|&i| std::cmp::Reverse(extract::size(&tasks[i].expr)));
    let next = AtomicUsize::new(0);
    let run_worker = || {
        let mut local = Vec::new();
        loop {
            let pos = next.fetch_add(1, Ordering::Relaxed);
            let Some(&idx) = order.get(pos) else {
                break;
            };
            local.push((idx, saturate_task(&tasks[idx], vars)));
        }
        local
    };
    let chunks: Vec<Vec<(usize, ShapeResults)>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            handles.push(s.spawn(recant_meter::carry(run_worker)));
        }
        let first = run_worker();
        let mut collected = Vec::with_capacity(workers);
        collected.push(first);
        for h in handles {
            collected.push(h.join().expect("update saturation worker panicked"));
        }
        collected
    });
    for chunk in chunks {
        for (idx, results) in chunk {
            let expr = &tasks[idx].expr;
            for (op, found) in results {
                out.insert((op, expr.clone()), found);
            }
        }
    }
    out
}
