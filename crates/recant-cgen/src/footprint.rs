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

pub(crate) struct Facts {
    procs: Vec<Footprint>,
    pub(crate) work: Vec<u64>,
    pub(crate) msize: u64,
}

fn own(p: &Proc, n: usize) -> Result<(Footprint, Vec<usize>), String> {
    let vars = Vars::of(p, n)?;
    let mut f = Footprint {
        mem: Touch::nothing(),
        io: false,
        loops: false,
        ..Footprint::default()
    };
    let nodes = tree(p)?;
    for k in 0..nodes.len() {
        touch(None, &vars, &nodes, k, &mut f.mem);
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
    Ok((f, callees))
}

impl Facts {
    pub(crate) fn of(m: &Module, msize: u32) -> Result<Facts, String> {
        let n = m.vars.len();
        let base: Vec<(Footprint, Vec<usize>)> = m
            .procs
            .iter()
            .map(|p| {
                own(p, n).unwrap_or_else(|_| {
                    let all: BTreeSet<usize> = (0..n).collect();
                    let f = Footprint {
                        reads: all.clone(),
                        writes: all,
                        ..Footprint::default()
                    };
                    (f, Vec::new())
                })
            })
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
                    f.mem.add(&g.mem);
                    f.io |= g.io;
                    f.loops |= g.loops;
                }
                if f != facts[i] {
                    facts[i] = f;
                    changed = true;
                }
            }
            if !changed {
                return Ok(Facts {
                    procs: facts,
                    work: crate::work::of(m),
                    msize: u64::from(msize),
                });
            }
        }
    }

    pub(crate) fn get(&self, p: usize) -> &Footprint {
        &self.procs[p]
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
