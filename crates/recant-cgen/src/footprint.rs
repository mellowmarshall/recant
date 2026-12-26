use crate::memory::{Touch, touch};
use crate::shape::{Node, tree};
use crate::vars::Vars;
use recant_mir::ir::{FlagOp, Instr, Link, Module, Proc, Region};
use std::collections::BTreeSet;

#[doc = "What a procedure and its callees may do: the variables they read and write, the data memory they touch, whether they burn or do I/O (`io`), and whether they loop."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Footprint {
    pub(crate) reads: BTreeSet<usize>,
    pub(crate) writes: BTreeSet<usize>,
    pub(crate) mem: Touch,
    pub(crate) io: bool,
    pub(crate) loops: bool,
}

impl Default for Footprint {
    fn default() -> Footprint {
        Footprint {
            reads: BTreeSet::new(),
            writes: BTreeSet::new(),
            mem: Touch::default(),
            io: true,
            loops: true,
        }
    }
}

pub(crate) type CachedProc<'a> = Option<(Vars, Vec<Node<'a>>)>;

pub(crate) struct Facts {
    procs: Vec<Footprint>,
    pub(crate) work: Vec<u64>,
    pub(crate) msize: u64,
}

fn own(p: &Proc, vars: &Vars, nodes: &[Node<'_>]) -> Result<(Footprint, Vec<usize>), String> {
    let mut f = Footprint {
        mem: Touch::nothing(),
        io: false,
        loops: false,
        ..Footprint::default()
    };
    for k in 0..nodes.len() {
        touch(None, vars, nodes, k, &mut f.mem);
    }
    let mut callees = Vec::new();
    let read = |f: &mut Footprint, e: &recant_mir::ir::Expr| -> Result<(), String> {
        let mut err = Ok(());
        e.each_value(&mut |v| match vars.get(v) {
            Ok(k) => {
                f.reads.insert(k);
            }
            Err(e) => err = Err(e),
        });
        err
    };
    for b in &p.blocks {
        for l in [&b.head, &b.tail] {
            if let Link::Fork(fk) = l {
                read(&mut f, &fk.cond)?;
                f.loops |= fk.region == Region::Loop;
            }
        }
        for i in &b.body {
            match i {
                Instr::Update { src, e, .. } => {
                    f.writes.insert(vars.get(*src)?);
                    read(&mut f, e)?;
                }
                Instr::Swap { src, .. } => {
                    f.writes.insert(vars.get(src.0)?);
                    f.writes.insert(vars.get(src.1)?);
                }
                Instr::Mem { src, addr, .. } => {
                    f.writes.insert(vars.get(*src)?);
                    read(&mut f, addr)?;
                }
                Instr::Flag { op, src, .. } => {
                    f.writes.insert(vars.get(*src)?);
                    f.io |= matches!(op, FlagOp::Burn | FlagOp::Unburn) || op.is_io();
                }
                Instr::Call { proc, .. } => callees.push(*proc),
            }
        }
    }
    callees.sort_unstable();
    callees.dedup();
    Ok((f, callees))
}

impl Facts {
    pub(crate) fn of(m: &Module, msize: u32) -> Result<(Facts, Vec<CachedProc<'_>>), String> {
        let n = m.vars.len();
        let count = m.procs.len();
        let mut facts = Vec::with_capacity(count);
        let mut callees = Vec::with_capacity(count);
        let mut straight = Vec::with_capacity(count);
        let mut cache = Vec::with_capacity(count);
        for p in &m.procs {
            let nodes = tree(p);
            straight.push(
                nodes
                    .as_deref()
                    .map(crate::work::straight)
                    .unwrap_or_default(),
            );
            if let Ok(ns) = nodes
                && let Ok(vars) = Vars::of(p, n)
                && let Ok((f, cs)) = own(p, &vars, &ns)
            {
                facts.push(f);
                callees.push(cs);
                cache.push(Some((vars, ns)));
            } else {
                let all: BTreeSet<usize> = (0..n).collect();
                facts.push(Footprint {
                    reads: all.clone(),
                    writes: all,
                    ..Footprint::default()
                });
                callees.push(Vec::new());
                cache.push(None);
            }
        }
        for (i, cs) in callees.iter_mut().enumerate() {
            if cs.iter().any(|&c| c >= count) {
                return Err("a call names a missing procedure".into());
            }
            cs.retain(|&c| c != i);
        }
        let mut callers = vec![Vec::new(); count];
        let mut work = Vec::with_capacity(count);
        let mut in_work = vec![false; count];
        for (i, cs) in callees.iter().enumerate() {
            if !cs.is_empty() {
                for &c in cs {
                    callers[c].push(i);
                }
                work.push(i);
                in_work[i] = true;
            }
        }
        while let Some(i) = work.pop() {
            in_work[i] = false;
            let mut changed = false;
            for &c in &callees[i] {
                let (dst, src) = if c < i {
                    let (lo, hi) = facts.split_at_mut(i);
                    (&mut hi[0], &lo[c])
                } else {
                    let (lo, hi) = facts.split_at_mut(c);
                    (&mut lo[i], &hi[0])
                };
                for &r in &src.reads {
                    changed |= dst.reads.insert(r);
                }
                for &w in &src.writes {
                    changed |= dst.writes.insert(w);
                }
                changed |= dst.mem.add(&src.mem);
                if src.io && !dst.io {
                    dst.io = true;
                    changed = true;
                }
                if src.loops && !dst.loops {
                    dst.loops = true;
                    changed = true;
                }
            }
            if changed {
                for &caller in &callers[i] {
                    if !in_work[caller] {
                        in_work[caller] = true;
                        work.push(caller);
                    }
                }
            }
        }
        Ok((
            Facts {
                procs: facts,
                work: crate::work::from_straight(&straight),
                msize: u64::from(msize),
            },
            cache,
        ))
    }

    pub(crate) fn get(&self, p: usize) -> &Footprint {
        &self.procs[p]
    }

    pub(crate) fn writes_var(&self, vars: &Vars, n: &Node<'_>, target: usize) -> bool {
        match n {
            Node::Instr(i) => match i {
                Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => {
                    vars.get(*src).ok() == Some(target)
                }
                Instr::Swap { src, .. } => {
                    vars.get(src.0).ok() == Some(target) || vars.get(src.1).ok() == Some(target)
                }
                Instr::Call { proc, .. } => self.get(*proc).writes.contains(&target),
            },
            Node::If { then, els, .. } => then
                .iter()
                .chain(els)
                .any(|m| self.writes_var(vars, m, target)),
            Node::Loop { body, ret, .. } => body
                .iter()
                .chain(ret)
                .any(|m| self.writes_var(vars, m, target)),
        }
    }

    pub(crate) fn writes_of(&self, vars: &Vars, n: &Node<'_>, out: &mut BTreeSet<usize>) {
        match n {
            Node::Instr(i) => match i {
                Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => {
                    out.extend(vars.get(*src).ok());
                }
                Instr::Swap { src, .. } => {
                    out.extend(vars.get(src.0).ok());
                    out.extend(vars.get(src.1).ok());
                }
                Instr::Call { proc, .. } => out.extend(&self.get(*proc).writes),
            },
            Node::If { then, els, .. } => {
                for m in then.iter().chain(els) {
                    self.writes_of(vars, m, out);
                }
            }
            Node::Loop { body, ret, .. } => {
                for m in body.iter().chain(ret) {
                    self.writes_of(vars, m, out);
                }
            }
        }
    }
}
