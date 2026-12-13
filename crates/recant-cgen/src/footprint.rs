use crate::shape::Node;
use crate::vars::Vars;
use recant_mir::ir::{FlagOp, Instr, Link, Module, Proc};
use std::collections::BTreeSet;

const MOST: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Footprint {
    pub(crate) reads: BTreeSet<usize>,
    pub(crate) writes: BTreeSet<usize>,
    pub(crate) pure: bool,
}

pub(crate) struct Facts(Vec<Footprint>);

fn own(p: &Proc, n: usize) -> Result<(Footprint, Vec<usize>), String> {
    let vars = Vars::of(p, n)?;
    let mut f = Footprint {
        pure: true,
        ..Footprint::default()
    };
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
                Instr::Mem { .. } => f.pure = false,
                Instr::Flag { op, src, .. } => {
                    f.writes.insert(vars.get(*src)?);
                    if matches!(op, FlagOp::Burn | FlagOp::Unburn) || op.is_io() {
                        f.pure = false;
                    }
                }
                Instr::Call { proc, .. } => callees.push(*proc),
            }
        }
    }
    Ok((f, callees))
}

impl Facts {
    pub(crate) fn of(m: &Module) -> Result<Facts, String> {
        let n = m.vars.len();
        let base: Vec<(Footprint, Vec<usize>)> = m
            .procs
            .iter()
            .map(|p| own(p, n).unwrap_or_default())
            .collect();
        let mut facts: Vec<Footprint> = base.iter().map(|(f, _)| f.clone()).collect();
        loop {
            let mut changed = false;
            for (i, (_, callees)) in base.iter().enumerate() {
                let mut f = facts[i].clone();
                for &c in callees {
                    let g = facts.get(c).ok_or("a call names a missing procedure")?;
                    f.reads.extend(&g.reads);
                    f.writes.extend(&g.writes);
                    f.pure &= g.pure;
                }
                if f != facts[i] {
                    facts[i] = f;
                    changed = true;
                }
            }
            if !changed {
                return Ok(Facts(facts));
            }
        }
    }

    pub(crate) fn get(&self, p: usize) -> &Footprint {
        &self.0[p]
    }

    fn writes_of(&self, vars: &Vars, n: &Node<'_>, out: &mut BTreeSet<usize>) {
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

    pub(crate) fn pairs(&self, vars: &Vars, ns: &[Node<'_>]) -> Vec<(usize, usize)> {
        let call = |n: &Node<'_>| match n {
            Node::Instr(Instr::Call { dir, proc, .. }) => Some((*dir, *proc)),
            _ => None,
        };
        let mut used = vec![false; ns.len()];
        let mut out = Vec::new();
        for i in 0..ns.len() {
            let Some((dir, p)) = call(&ns[i]).filter(|_| !used[i]) else {
                continue;
            };
            let f = self.get(p);
            if !f.pure || f.writes.len() > MOST {
                continue;
            }
            let mut between = BTreeSet::new();
            for j in i + 1..ns.len() {
                if !used[j] && call(&ns[j]) == Some((dir.flip(), p)) {
                    if between.is_disjoint(&f.reads) && between.is_disjoint(&f.writes) {
                        used[i] = true;
                        used[j] = true;
                        out.push((i, j));
                    }
                    break;
                }
                self.writes_of(vars, &ns[j], &mut between);
            }
        }
        out
    }
}
