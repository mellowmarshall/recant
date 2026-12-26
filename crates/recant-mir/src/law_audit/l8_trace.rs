//! Compare each public equivalence class against one baseline. Equality is
//! transitive, so only two traces need to be resident at a time.

use super::{LawAuditConfig, LawVerdict};
use crate::cost::{self, ProcId};
use crate::eval;
use crate::interp::{Seen, Site};
use crate::invert::{self, Oriented};
use crate::ir::{BinOp, Dir, Expr, FlagOp, Link, MemOp, Value, Values, WideOp};
use crate::wf::Checked;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub(super) struct Trace {
    pc: Vec<(ProcId, Site)>,
    pub(super) accesses: Vec<(bool, u32)>,
}

impl Trace {
    /// Sites include block ends, so empty arms, back edges and returns count.
    pub(super) fn record(&mut self, step: Seen<'_>) {
        self.pc.push((step.proc, step.site));
    }

    pub(super) fn compare(&self, other: &Self, a: usize, b: usize, verdict: &mut LawVerdict) {
        if self.pc != other.pc {
            verdict.fail(format!("PC trace diverged for inputs {a} and {b}"));
        } else if self.accesses != other.accesses {
            verdict.fail(format!(
                "memory access trace diverged for inputs {a} and {b}"
            ));
        }
    }
}

pub(super) fn groups(
    cfg: &LawAuditConfig,
    width: usize,
    verdict: &mut LawVerdict,
) -> Vec<Vec<usize>> {
    if !cfg.has_secrets() {
        return vec![(0..cfg.inputs.len()).collect()];
    }
    let mut by_public = BTreeMap::<Vec<u32>, Vec<usize>>::new();
    for (i, input) in cfg.inputs.iter().enumerate() {
        let mut public = input.clone();
        for &slot in &cfg.secret_vars {
            public[slot] = 0;
        }
        for &addr in &cfg.secret_memory {
            public[width + addr] = 0;
        }
        by_public.entry(public).or_default().push(i);
    }
    let mut groups: Vec<_> = by_public.into_values().collect();
    groups.sort_by_key(|g| g[0]);
    for group in &groups {
        let first = group[0];
        if group.iter().all(|&i| cfg.inputs[i] == cfg.inputs[first]) {
            verdict.fail(format!(
                "input {first} lacks a distinct secret variant with identical public inputs"
            ));
        }
    }
    groups
}

/// An SSA definition has separate dependencies in each activation direction.
type Context = (ProcId, Dir);
type Node = (Context, Value);

#[derive(Default)]
struct Dependencies {
    edges: HashMap<Node, Vec<Node>>,
    secrets: Vec<Node>,
    sinks: Vec<(Node, Site, &'static str)>,
    calls: Vec<Context>,
}

fn each_partial_operand(e: &Expr, f: &mut impl FnMut(Value)) {
    match e {
        Expr::Lit(_) | Expr::Val(_) => {}
        Expr::Not(a) | Expr::Shift(_, a, _) => each_partial_operand(a, f),
        Expr::Bin(op, a, b) => {
            match op {
                BinOp::Div | BinOp::Rem => b.each_value(f),
                BinOp::SDiv | BinOp::SRem => {
                    b.each_value(f);
                    if !matches!(eval::eval(b, &|_| None), Some(d) if d != 0 && d != u32::MAX) {
                        a.each_value(f);
                    }
                }
                _ => {}
            }
            each_partial_operand(a, f);
            each_partial_operand(b, f);
        }
        Expr::Wide(lane, args) => {
            match lane.op {
                WideOp::Div | WideOp::Rem => {
                    args[2].each_value(f);
                    args[3].each_value(f);
                }
                WideOp::SDiv | WideOp::SRem => {
                    args[2].each_value(f);
                    args[3].each_value(f);
                    if !matches!(
                        (
                            eval::eval(&args[2], &|_| None),
                            eval::eval(&args[3], &|_| None),
                        ),
                        (Some(lo), Some(hi))
                            if (lo != 0 || hi != 0) && (lo != u32::MAX || hi != u32::MAX)
                    ) {
                        args[0].each_value(f);
                        args[1].each_value(f);
                    }
                }
                WideOp::MulHi | WideOp::SMulHi => {}
            }
            args.iter().for_each(|arg| each_partial_operand(arg, f));
        }
    }
}

impl Dependencies {
    fn transfer(&mut self, from: Context, src: &Values, to: Context, dst: &Values) {
        for (a, b) in src.iter().zip(dst.iter()) {
            self.edges.entry((from, a)).or_default().push((to, b));
        }
    }

    fn procedure(&mut self, c: &Checked<'_>, cfg: &LawAuditConfig, ctx: Context) {
        let (id, dir) = ctx;
        let p = cost::proc(c.module(), id);
        let info = id.map_or(&c.main, |i| &c.procs[i]);
        for (b, block) in p.blocks.iter().enumerate() {
            for (k, i) in block.body.iter().enumerate() {
                let mut flow = |a, b| self.edges.entry((ctx, a)).or_default().push((ctx, b));
                match Oriented::of(i, dir) {
                    Oriented::Update { src, e, dst, .. } => {
                        flow(src, dst);
                        e.each_value(&mut |v| flow(v, dst));
                        each_partial_operand(e, &mut |v| {
                            self.sinks
                                .push(((ctx, v), Site::Instr(b, k), "partial arithmetic"))
                        });
                    }
                    Oriented::Swap { src, dst } => {
                        flow(src.0, dst.1);
                        flow(src.1, dst.0);
                    }
                    Oriented::Flag { src, dst, op } => {
                        if matches!(
                            op,
                            FlagOp::Park { z: true } | FlagOp::Wake { z: true } | FlagOp::InExch
                        ) {
                            self.sinks
                                .push(((ctx, src), Site::Instr(b, k), "null check"));
                        }
                        if !matches!(op, FlagOp::Burn | FlagOp::InExch) {
                            flow(src, dst);
                        }
                    }
                    Oriented::Mem { op, src, dst, addr } => {
                        addr.each_value(&mut |v| {
                            self.sinks
                                .push(((ctx, v), Site::Instr(b, k), "memory address"))
                        });
                        if op == MemOp::Xor {
                            flow(src, dst);
                        }
                        if let Some(a) = eval::eval(addr, &|_| None)
                            && cfg.secret_memory.contains(&(a as usize))
                        {
                            self.secrets.push((ctx, dst));
                        }
                    }
                    Oriented::Call {
                        proc,
                        dir,
                        args,
                        results,
                    } => {
                        let callee = (Some(proc), dir);
                        self.calls.push(callee);
                        let blocks = &c.module().procs[proc].blocks;
                        let callee_info = &c.procs[proc];
                        let (start, end) = match dir {
                            Dir::Forward => (callee_info.begin, callee_info.end),
                            Dir::Backward => (callee_info.end, callee_info.begin),
                        };
                        let entry = invert::oriented(&blocks[start], dir).0;
                        let exit = invert::oriented(&blocks[end], dir).1;
                        self.transfer(ctx, args, callee, entry.values());
                        self.transfer(callee, exit.values(), ctx, results);
                    }
                }
            }
            let (head, tail) = invert::oriented(block, dir);
            let (links, head_site, tail_site) = match dir {
                Dir::Forward => (&info.heads, Site::Head(b), Site::Tail(b)),
                Dir::Backward => (&info.tails, Site::Tail(b), Site::Head(b)),
            };
            if let Link::Fork(f) = head {
                f.cond
                    .each_value(&mut |v| self.sinks.push(((ctx, v), head_site, "branch")));
            }
            if let Link::Fork(f) = tail {
                f.cond
                    .each_value(&mut |v| self.sinks.push(((ctx, v), tail_site, "branch")));
            }
            for label in tail.labels() {
                let next = *links.get(label).expect("checked label");
                let (next_head, _) = invert::oriented(&p.blocks[next], dir);
                self.transfer(ctx, tail.values(), ctx, next_head.values());
            }
        }
    }
}

/// Follow direct SSA dependencies, joining call sites by callee and direction.
/// Constant-address loads use the supplied memory labels. Dynamic addresses
/// and memory contents also receive the paired execution check. No hash
/// iteration affects the discovery order or the choice of diagnostic.
pub(super) fn check_direct(c: &Checked<'_>, cfg: &LawAuditConfig, verdict: &mut LawVerdict) {
    let mut deps = Dependencies::default();
    let main = (None, Dir::Forward);
    let entry = c.module().main.blocks[c.main.begin].head.values();
    for v in entry.pick(cfg.secret_vars.iter().copied()) {
        deps.secrets.push((main, v));
    }
    let mut visited = HashSet::new();
    deps.calls.push(main);
    while let Some(ctx) = deps.calls.pop() {
        if visited.insert(ctx) {
            deps.procedure(c, cfg, ctx);
        }
    }
    let mut marked = HashSet::new();
    while let Some(v) = deps.secrets.pop() {
        if marked.insert(v)
            && let Some(more) = deps.edges.get(&v)
        {
            deps.secrets.extend(more);
        }
    }
    for (node, site, kind) in deps.sinks {
        if marked.contains(&node) {
            let ((id, _), _) = node;
            let p = cost::proc(c.module(), id);
            verdict.fail(format!(
                "static secret dependency in {kind} in {} at {site:?}",
                p.name
            ));
            return;
        }
    }
}
