//! Decomposition and R-MIR stepping for [`crate::lift_store_steps`] (#482):
//! checks that each written-array load stays in its store slice and that
//! `main` chains `2 * K` exchange brackets in each half, and runs non-bracket
//! ranges while skipping proved brackets.

use crate::cert_lift::Io;
use crate::lift_split::{self, Halves};
use crate::llvm_bv::V;
use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Term};
use crate::llvm_mem::{self, DATA};
use crate::llvm_store::Mem as LlvmMem;
use crate::llvm_walk::{self, Walked};
use crate::machine::{self, Event, Mem};
use crate::rmir_state::Side;
use crate::rmir_word::Known;
use crate::sim_lift_mem::{Data, shadow_words};
use crate::smtlib::{Script, extract, lit, zext};
use recant_lift::Contract;
use recant_mir::ir::{Instr, Link, MemOp, Value};
use recant_mir::wf::Checked;
use std::collections::{BTreeSet, HashMap, HashSet};

/// One R-MIR read-modify-write exchange bracket `body[lo..=hi]`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bracket {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) src: Value,
    pub(crate) dst: Value,
}

/// Validated per-store decomposition of `(f, c, io)`.
pub(crate) struct Plan {
    pub(crate) stores: Vec<usize>,
    pub(crate) tainted: HashMap<String, usize>,
    pub(crate) halves: Halves,
    pub(crate) fwd: Vec<Bracket>,
    pub(crate) bwd: Vec<Bracket>,
    pub(crate) copies_start: usize,
    pub(crate) copies_end: usize,
}

impl Plan {
    pub(crate) fn of(f: &Func, c: &Checked, io: &Io) -> Option<Self> {
        if io.contract != Contract::Copy
            || f.blocks.len() != 1
            || !f.blocks[0].phis.is_empty()
            || !c.module().procs.is_empty()
            || c.module().main.blocks.len() != 1
        {
            return None;
        }
        let Term::Ret(ret_args) = &f.blocks[0].term else {
            return None;
        };
        let mem = f.memory.as_ref().filter(|m| m.indexed)?;
        if !mem
            .arrays
            .iter()
            .any(|a| a.shadow.is_some() && a.width < 32)
        {
            return None;
        }
        let blk = &f.blocks[0];
        let stores: Vec<usize> = blk
            .insts
            .iter()
            .enumerate()
            .filter_map(|(i, ins)| matches!(ins.kind, Kind::Store { .. }).then_some(i))
            .collect();
        if stores.len() < 2 {
            return None;
        }
        let tainted = taint_slices(blk, mem, &stores, ret_args)?;
        let main = &c.module().main;
        let b = &main.blocks[0];
        if !matches!(b.head, Link::Ends(_)) || !matches!(b.tail, Link::Ends(_)) {
            return None;
        }
        let halves = lift_split::split(main, io.outputs).ok()?;
        let copies_start = halves.undone.blocks[0].body.len();
        let copies_end = halves.compute.blocks[0].body.len();
        let fill_len = shadow_words(mem).len();
        let fwd = brackets(&b.body, 0, copies_start, (stores.len(), fill_len), false)?;
        let bwd = brackets(
            &b.body,
            copies_end,
            b.body.len(),
            (stores.len(), fill_len),
            true,
        )?;
        Some(Plan {
            stores,
            tainted,
            halves,
            fwd,
            bwd,
            copies_start,
            copies_end,
        })
    }
}

fn taint_slices(
    blk: &Blk,
    mem: &llvm_mem::Memory,
    stores: &[usize],
    ret_args: &[Arg],
) -> Option<HashMap<String, usize>> {
    let (mut tainted, k_len) = (HashMap::new(), stores.len());
    for (idx, ins) in blk.insts.iter().enumerate() {
        let slice = stores.partition_point(|&s| s < idx);
        let mut any = false;
        for a in ins_args(&ins.kind) {
            if let Arg::Local(n) = a
                && let Some(&src) = tainted.get(n)
            {
                if slice >= k_len || src != slice {
                    return None;
                }
                any = true;
            }
        }
        let wload = matches!(
            &ins.kind,
            Kind::Load { array, .. } if mem.arrays[*array].shadow.is_some()
        );
        if slice >= k_len && wload {
            return None;
        }
        let makes_pre = matches!(ins.kind, Kind::Assume(_) | Kind::NoPanic { .. })
            || matches!(&ins.kind, Kind::Bin { op, .. } if op == "udiv" || op == "urem");
        if any && makes_pre {
            return None;
        }
        if matches!(ins.kind, Kind::Store { .. }) || slice >= k_len {
            continue;
        }
        if wload || any {
            tainted.insert(ins.name.as_ref()?.clone(), slice);
        }
    }
    (!ret_args
        .iter()
        .any(|a| matches!(a, Arg::Local(n) if tainted.contains_key(n))))
    .then_some(tainted)
}

fn ins_args(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Intrinsic(_, args) => args.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, args) => args.iter().map(|(_, a)| a).collect(),
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
    }
}

fn brackets(
    body: &[Instr],
    from: usize,
    to: usize,
    (k_len, fill_len): (usize, usize),
    uncompute: bool,
) -> Option<Vec<Bracket>> {
    let all: Vec<usize> = (from..to)
        .filter(|&i| {
            matches!(
                &body[i],
                Instr::Mem {
                    op: MemOp::Exch,
                    ..
                }
            )
        })
        .collect();
    if all.len() != fill_len + 2 * k_len {
        return None;
    }
    let exchs = match uncompute {
        false => &all[fill_len..],
        true => &all[..2 * k_len],
    };
    let mut out = Vec::with_capacity(k_len);
    for k in 0..k_len {
        let (lo, hi) = (exchs[2 * k], exchs[2 * k + 1]);
        let Instr::Mem {
            op: MemOp::Exch,
            dst: d0,
            src,
            ..
        } = &body[lo]
        else {
            return None;
        };
        let Instr::Mem {
            op: MemOp::Exch,
            dst,
            src: s_last,
            ..
        } = &body[hi]
        else {
            return None;
        };
        let (mut cur, mut chain) = (*d0, HashSet::from([*src, *d0]));
        for ins in &body[lo + 1..hi] {
            let Instr::Update {
                dst: d, src: s, e, ..
            } = ins
            else {
                return None;
            };
            let mut hit = false;
            e.each_value(&mut |v| hit |= chain.contains(&v));
            if *s != cur || hit {
                return None;
            }
            cur = *d;
            chain.insert(cur);
        }
        if cur != *s_last {
            return None;
        }
        out.push(Bracket {
            lo,
            hi,
            src: *src,
            dst: *dst,
        });
    }
    let (span_lo, span_hi) = match uncompute {
        true => (from, out[k_len - 1].hi + 1),
        false => (out[0].lo, to),
    };
    for (idx, ins) in body.iter().enumerate().take(span_hi).skip(span_lo) {
        if !out.iter().any(|b| (b.lo..=b.hi).contains(&idx))
            && !matches!(ins, Instr::Update { .. } | Instr::Swap { .. })
        {
            return None;
        }
    }
    Some(out)
}

pub(crate) fn make_data(s: &mut Script, f: &Func) -> Option<Data> {
    let mem = f.memory.as_ref()?;
    Some(Data {
        mem: Mem {
            array: DATA.to_string(),
            size: lit(32, u64::from(mem.msize)),
        },
        pre: llvm_mem::declare(s, f)?,
        shadow: shadow_words(mem),
    })
}

pub(crate) fn start_words(f: &Func, params: &[String], vars: usize) -> Vec<String> {
    let mut out: Vec<String> = params
        .iter()
        .zip(&f.params)
        .map(|(p, param)| match param.width > 32 {
            true => extract(31, 0, p),
            false => zext(32 - param.width, p),
        })
        .collect();
    out.resize(vars, lit(32, 0));
    out
}

pub(crate) fn walk_end(
    s: &mut Script,
    f: &Func,
    plan: &Plan,
    env: HashMap<String, V>,
    m: Option<LlvmMem>,
) -> Option<Walked> {
    let (last, blk) = (*plan.stores.last()?, &f.blocks[0]);
    let insts: Vec<Ins> = blk
        .insts
        .iter()
        .enumerate()
        .filter(|(i, ins)| {
            *i > last
                || (!matches!(ins.kind, Kind::Store { .. })
                    && ins
                        .name
                        .as_ref()
                        .is_none_or(|n| !plan.tainted.contains_key(n)))
        })
        .map(|(_, ins)| ins.clone())
        .collect();
    let fe = Func {
        blocks: vec![Blk {
            label: blk.label.clone(),
            phis: Vec::new(),
            insts,
            term: blk.term.clone(),
        }],
        ..f.clone()
    };
    llvm_walk::walk(s, &fe, "", (0, env, m), &BTreeSet::new()).ok()
}

pub(crate) fn walk_step(
    s: &mut Script,
    f: &Func,
    plan: &Plan,
    k: usize,
    env: HashMap<String, V>,
    m: LlvmMem,
) -> Option<Walked> {
    let (store_at, blk) = (plan.stores[k], &f.blocks[0]);
    let insts: Vec<Ins> = blk
        .insts
        .iter()
        .enumerate()
        .take(store_at + 1)
        .filter(|(i, ins)| {
            *i == store_at
                || (!matches!(ins.kind, Kind::Store { .. })
                    && ins
                        .name
                        .as_ref()
                        .and_then(|n| plan.tainted.get(n))
                        .is_none_or(|&x| x == k))
        })
        .map(|(_, ins)| ins.clone())
        .collect();
    let cut = format!("{}_step_cut", blk.label);
    let fs = Func {
        blocks: vec![
            Blk {
                label: blk.label.clone(),
                phis: Vec::new(),
                insts,
                term: Term::Br(cut.clone()),
            },
            Blk {
                label: cut,
                phis: Vec::new(),
                insts: Vec::new(),
                term: Term::Beyond,
            },
        ],
        ..f.clone()
    };
    llvm_walk::walk(s, &fs, "", (0, env, Some(m)), &BTreeSet::from([1])).ok()
}

pub(crate) struct Runner<'a> {
    proc: &'a str,
    pub(crate) body: &'a [Instr],
    pub(crate) env: HashMap<Value, String>,
    pub(crate) side: Side,
    known: Known,
}

impl<'a> Runner<'a> {
    pub(crate) fn new(c: &'a Checked, start: &[String], mem: Mem) -> Option<Self> {
        let (main, head) = (&c.module().main, c.module().main.blocks[0].head.values());
        (head.len() == start.len()).then(|| Runner {
            proc: &main.name,
            body: &main.blocks[0].body,
            env: head.iter().copied().zip(start.iter().cloned()).collect(),
            side: Side::machine(head, &vec![machine::live(); head.len()], Some(mem)),
            known: Known::default(),
        })
    }

    pub(crate) fn range(&mut self, s: &mut Script, lo: usize, hi: usize) -> Option<Vec<Event>> {
        let mut events = Vec::new();
        for i in &self.body[lo..hi] {
            events.extend(
                self.side
                    .instr(s, &mut self.known, self.proc, &mut self.env, i)
                    .ok()?,
            );
        }
        Some(events)
    }

    pub(crate) fn check_zero(&self, v: Value) -> Option<()> {
        (self.env.get(&v).map(String::as_str) == Some("(_ bv0 32)")
            && self.side.park(v) == machine::live())
        .then_some(())
    }

    pub(crate) fn zero_out(&mut self, src: Value, dst: Value) {
        self.env.remove(&src);
        self.side.take(&[src]);
        self.env.insert(dst, lit(32, 0));
        self.side.put(&[dst], &[machine::live()]);
    }

    pub(crate) fn skip_brackets(
        &mut self,
        s: &mut Script,
        from: usize,
        to: usize,
        brs: &[Bracket],
    ) -> Option<Vec<Event>> {
        let (mut events, mut at) = (Vec::new(), from);
        for br in brs {
            events.extend(self.range(s, at, br.lo)?);
            self.check_zero(br.src)?;
            self.zero_out(br.src, br.dst);
            at = br.hi + 1;
        }
        events.extend(self.range(s, at, to)?);
        Some(events)
    }

    pub(crate) fn skip_copies(&mut self, lo: usize, hi: usize) -> Option<()> {
        for i in &self.body[lo..hi] {
            let (Instr::Update { dst, src, .. } | Instr::Mem { dst, src, .. }) = i else {
                return None;
            };
            self.zero_out(*src, *dst);
        }
        Some(())
    }
}
