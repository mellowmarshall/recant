//! The `rewrite` certificate of a module that parks, wakes or burns
//! (issue #1049, #462's first item): `crate::rewrite_cert` with the park
//! flags and the data memory (`crate::rmir_state`), forward and backward.
//!
//! **Why not words alone.** A block of a module that parks may be entered
//! with a parked value, and may hold `park`, `wake` and `burn` itself; a
//! run of words alone does not encode a flag instruction, and would take
//! `a += b ^ b` for nothing although it stops with `SParked` when `b` is
//! parked. So every block that differs in such a module is read with its
//! flags: from free words, a free park flag per head value, a free data
//! memory (array and `msize`) and, for a conditional entry, a free label.
//!
//! **What the park-flag check gives.** Both modules must pass the
//! park-flag check (`recant_mir::park::check`, calls, joins, loops and
//! inverses included), or no certificate is made. A module that passes it
//! never stops with `SParked`, forward or backward, from a store with
//! every variable live; the runs of the two modules agree up to the
//! block's entry, so the entries a real run makes are entries from which
//! neither block stops with `SParked`. The certificate assumes exactly
//! that (`park_checked`), and claims the rest:
//!
//! - each call `k` is reached by both blocks or by neither, and when
//!   reached gets the same words, park flags and memory (its outcome is
//!   shared, as in `crate::rewrite_cert`, with a free stop code, free
//!   result flags and a free memory);
//! - both blocks stop or neither does, and when they stop, with the same
//!   code (`SNull` of `parkz`/`wakez`, `SMem`, `SHorizon` of `unburn`, a
//!   callee's stop);
//! - when neither stops, they leave by the same label, and pass the same
//!   words, the same park flags and the same memory.
//!
//! **Backward.** The same claim of the two inverted blocks
//! (`recant_mir::invert::block`, the code the interpreter runs backward,
//! `burn` as `unburn`): a backward stop is not a function of the forward
//! claim (a forward run's image does not fix which stop a backward run
//! from outside it makes), so it is proved on its own.

use crate::cert::{Certificate, Claim, two_checks};
use crate::machine::{self, CODE, Code, Mem, PARK};
use crate::rmir::EncodeError;
use crate::rmir_block::{Blocks, Called, Calls, Exit, Outcome, Ran, Via};
use crate::rmir_state::Side;
use crate::smtlib::{Script, Sort, and, eq, not, or};
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc};
use recant_mir::wf::Checked;
use recant_mir::{invert, park};

pub(crate) fn has_flag(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Flag { .. }))
}

/// Does any procedure of `m` (the table or `main`) park, wake or burn?
pub(crate) fn parks(m: &Module) -> bool {
    m.procs
        .iter()
        .chain([&m.main])
        .any(|p| p.blocks.iter().any(|b| has_flag(b)))
}

pub(crate) fn has_mem(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Mem { .. }))
}

#[doc = "Whether an update of `b` can stop with `SAssert` (a 64-bit division lane in its operand): its block is read with the stop events, as a module that parks is."]
pub(crate) fn can_assert(b: &Block) -> bool {
    b.body
        .iter()
        .any(|i| matches!(i, Instr::Update { e, .. } if e.can_assert()))
}

fn fault_error(m: &Module, which: &str, faults: &[park::Fault]) -> EncodeError {
    let first = faults.first().map(ToString::to_string).unwrap_or_default();
    EncodeError::Malformed {
        proc: m.main.name.clone(),
        msg: format!("the park-flag check finds a fault in the {which} module: {first}"),
    }
}

pub(crate) fn check_one(c: &Checked, which: &str) -> Result<(), EncodeError> {
    if let Err(faults) = park::check(c) {
        return Err(fault_error(c.module(), which, &faults));
    }
    Ok(())
}

/// `Ok` when the park-flag check finds no fault in either module.
pub(crate) fn checked(before: &Checked, after: &Checked) -> Result<(), EncodeError> {
    check_one(before, "first")?;
    check_one(after, "rewritten")
}

fn recursive_touched(m: &Module) -> Vec<bool> {
    let np = m.procs.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); np];
    let mut rev: Vec<Vec<usize>> = vec![Vec::new(); np];
    for (p, proc) in m.procs.iter().enumerate() {
        for b in &proc.blocks {
            for ins in &b.body {
                if let Instr::Call { proc: callee, .. } = ins
                    && *callee < np
                    && !adj[p].contains(callee)
                {
                    adj[p].push(*callee);
                    rev[*callee].push(p);
                }
            }
        }
    }
    let mut recursive = vec![false; np];
    for (start, rec) in recursive.iter_mut().enumerate() {
        let mut seen = vec![false; np];
        let mut stack: Vec<usize> = adj[start].clone();
        while let Some(u) = stack.pop() {
            if u == start {
                *rec = true;
                break;
            }
            if !seen[u] {
                seen[u] = true;
                stack.extend(adj[u].iter().copied());
            }
        }
    }
    let mut forward = recursive.clone();
    let mut stack: Vec<usize> = (0..np).filter(|&p| recursive[p]).collect();
    while let Some(u) = stack.pop() {
        for &v in &adj[u] {
            if !forward[v] {
                forward[v] = true;
                stack.push(v);
            }
        }
    }
    let mut backward = recursive.clone();
    let mut stack: Vec<usize> = (0..np).filter(|&p| recursive[p]).collect();
    while let Some(u) = stack.pop() {
        for &v in &rev[u] {
            if !backward[v] {
                backward[v] = true;
                stack.push(v);
            }
        }
    }
    (0..np).map(|p| forward[p] || backward[p]).collect()
}

#[derive(Clone)]
pub(crate) struct Base {
    sums: park::Sums,
    recursive_touched: Vec<bool>,
}

impl Base {
    pub(crate) fn compute(c: &Checked, which: &str) -> Result<Self, EncodeError> {
        let (sums, _) =
            park::barriers_main(c).map_err(|faults| fault_error(c.module(), which, &faults))?;
        Ok(Self {
            sums,
            recursive_touched: recursive_touched(c.module()),
        })
    }

    fn check_proc_unchanged(
        &self,
        c: &Checked,
        proc: Option<usize>,
    ) -> Option<Result<(), Vec<park::Fault>>> {
        match proc {
            None => Some(park::main_barriers_with_sums(c, &self.sums).map(|_| ())),
            Some(p) if !self.recursive_touched[p] => {
                match park::check_proc_with_sums(c, p, &self.sums) {
                    Ok((call, uncall))
                        if call == self.sums.call[p] && uncall == self.sums.uncall[p] =>
                    {
                        Some(Ok(()))
                    }
                    Ok(_) => None,
                    Err(faults) => Some(Err(faults)),
                }
            }
            Some(_) => None,
        }
    }

    pub(crate) fn check_after(
        &self,
        after: &Checked,
        proc: Option<usize>,
        calls_same: bool,
    ) -> Result<(Self, bool), EncodeError> {
        if calls_same && let Some(res) = self.check_proc_unchanged(after, proc) {
            return match res {
                Ok(()) => Ok((self.clone(), false)),
                Err(faults) => {
                    check_one(after, "rewritten")?;
                    Err(fault_error(after.module(), "rewritten", &faults))
                }
            };
        }
        Self::compute(after, "rewritten").map(|next| (next, true))
    }
}

#[doc = "How park-flag verification ran for an incremental rewrite step."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParkPath {
    #[doc = "No park-flag check was needed for this step."]
    Skipped,
    #[doc = "Verified incrementally using cached summaries."]
    Incremental,
    #[doc = "Verified using a full-module park-flag check."]
    Full,
}

#[derive(Clone)]
pub(crate) struct FlagIndex {
    blocks: Vec<Vec<bool>>,
    total: usize,
}

impl FlagIndex {
    pub(crate) fn of(m: &Module) -> Self {
        let mut total = 0usize;
        let blocks = m
            .procs
            .iter()
            .chain([&m.main])
            .map(|p| {
                p.blocks
                    .iter()
                    .map(|b| {
                        let f = has_flag(b);
                        total += usize::from(f);
                        f
                    })
                    .collect()
            })
            .collect();
        Self { blocks, total }
    }

    pub(crate) fn any(&self) -> bool {
        self.total > 0
    }

    pub(crate) fn updated(&self, proc_idx: usize, changed: &[usize], flags: &[bool]) -> Self {
        let mut blocks = self.blocks.clone();
        let mut total = self.total;
        for (&k, &new_flag) in changed.iter().zip(flags) {
            let old_flag = blocks[proc_idx][k];
            total = total - usize::from(old_flag) + usize::from(new_flag);
            blocks[proc_idx][k] = new_flag;
        }
        Self { blocks, total }
    }
}

#[derive(Clone, Default)]
pub(crate) enum Cache {
    #[default]
    Unchecked,
    Clean(Base),
    Dirty {
        base: Base,
        procs: Vec<Option<usize>>,
    },
}

impl Cache {
    fn ensure_clean(&mut self, before: &Checked) -> Result<(Base, bool), EncodeError> {
        match self {
            Self::Clean(base) => Ok((base.clone(), false)),
            Self::Dirty { base, procs } => {
                for &dp in procs.iter() {
                    match base.check_proc_unchanged(before, dp) {
                        Some(Ok(())) => {}
                        Some(Err(faults)) => {
                            check_one(before, "first")?;
                            return Err(fault_error(before.module(), "first", &faults));
                        }
                        None => {
                            let clean = Base::compute(before, "first")?;
                            *self = Self::Clean(clean.clone());
                            return Ok((clean, true));
                        }
                    }
                }
                let clean = base.clone();
                *self = Self::Clean(clean.clone());
                Ok((clean, false))
            }
            Self::Unchecked => {
                let clean = Base::compute(before, "first")?;
                *self = Self::Clean(clean.clone());
                Ok((clean, true))
            }
        }
    }

    pub(crate) fn verify_same(&mut self, checked: &Checked) -> Result<ParkPath, EncodeError> {
        let (_, used_full) = self.ensure_clean(checked)?;
        Ok(if used_full {
            ParkPath::Full
        } else {
            ParkPath::Incremental
        })
    }

    pub(crate) fn verify_pair(
        &mut self,
        before: &Checked,
        after: &Checked,
        proc: Option<usize>,
        calls_same: bool,
    ) -> Result<(Base, ParkPath), EncodeError> {
        let (before_park, before_full) = self.ensure_clean(before)?;
        let (after_park, after_full) = before_park.check_after(after, proc, calls_same)?;
        let path = if before_full || after_full {
            ParkPath::Full
        } else {
            ParkPath::Incremental
        };
        Ok((after_park, path))
    }

    pub(crate) fn mark_dirty(&self, proc: Option<usize>, calls_same: bool) -> Self {
        if !calls_same {
            return Self::Unchecked;
        }
        match self {
            Self::Unchecked => Self::Unchecked,
            Self::Clean(base) => Self::Dirty {
                base: base.clone(),
                procs: vec![proc],
            },
            Self::Dirty { base, procs } => {
                let mut next = procs.clone();
                if !next.contains(&proc) {
                    next.push(proc);
                }
                Self::Dirty {
                    base: base.clone(),
                    procs: next,
                }
            }
        }
    }
}

/// The forward and backward certificates that block `y` equals block `x`
/// of procedure `p`, named `name` and `<name> backward`.
pub(crate) fn both(
    p: &Proc,
    x: &Block,
    y: &Block,
    name: &str,
) -> Result<[Certificate; 2], EncodeError> {
    let back = format!("{name} backward");
    let (bx, by) = (invert::block(x), invert::block(y));
    Ok([block(p, x, y, name)?, block(p, &bx, &by, &back)?])
}

/// Call `k` of both blocks gets the same free outcome; what each block
/// gives each call (words, flags, memory) is kept.
#[derive(Default)]
struct Shared {
    outcomes: Vec<Called>,
    ins: Vec<Vec<String>>,
}

impl Calls for Shared {
    fn call(
        &mut self,
        s: &mut Script,
        _dir: Dir,
        _proc: usize,
        (args, parks, side): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let k = self.ins.len();
        let mut ins = [args, parks].concat();
        ins.extend(side.mem.as_ref().map(|m| m.array.clone()));
        self.ins.push(ins);
        if let Some(c) = self.outcomes.get(k) {
            return Ok(c.clone());
        }
        let each = |s: &mut Script, what: &str, sort: Sort| -> Vec<String> {
            (0..args.len())
                .map(|i| s.declare(&format!("call{k}_{what}{i}"), sort))
                .collect()
        };
        let c = Called {
            ok: s.declare(&format!("call{k}_ends"), Sort::Bool),
            assert: s.declare(&format!("call{k}_asserts"), Sort::Bool),
            results: each(s, "r", Sort::Bv(32)),
            machine: Some(Outcome {
                stop: s.declare(&format!("call{k}_stop"), CODE),
                parks: each(s, "p", PARK),
                mem: side
                    .mem
                    .as_ref()
                    .map(|_| s.declare(&format!("call{k}_mem"), Sort::Mem)),
            }),
        };
        self.outcomes.push(c.clone());
        Ok(c)
    }
}

/// `a` implies `b`.
fn implies(a: &str, b: &str) -> String {
    or(&[not(a), b.to_string()])
}

/// The `Bool` that run `r` reaches its call `k` (no entry or body stop event before it).
fn reaches(entry_stops: &[String], r: &Ran, k: usize) -> String {
    let before: Vec<String> = entry_stops
        .iter()
        .cloned()
        .chain(r.events[..r.call_events[k]].iter().map(|(c, _)| c.clone()))
        .collect();
    not(&machine::any(&before))
}

/// The pairwise equalities of `a` and `b`.
fn same(a: &[String], b: &[String]) -> Vec<String> {
    a.iter().zip(b).map(|(u, v)| eq(u, v)).collect()
}

/// The certificate that block `y` equals block `x` of procedure `p` (the
/// module documentation's claim), in one direction.
fn block(p: &Proc, x: &Block, y: &Block, name: &str) -> Result<Certificate, EncodeError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt rewrite certificate (park flags and memory): {name}\nclaim: from every entry from which neither block stops with SParked (both modules pass the park-flag check), the blocks pass or stop at entry alike, reach the same calls with the same words, flags and memory, stop alike with the same code, and otherwise leave by the same label with the same words, flags and memory\nthe first check-sat (the block can be entered) must be sat, the second unsat"
    ));
    let n = x.head.values().len();
    let words: Vec<String> = (0..n)
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let flags: Vec<String> = (0..n).map(|i| s.declare(&format!("f{i}"), PARK)).collect();
    let mem = Mem {
        array: s.declare("mem", Sort::Mem),
        size: s.declare("msize", Sort::Bv(32)),
    };
    let mut inputs = [words.clone(), flags.clone(), vec![mem.size.clone()]].concat();
    let via = match &x.head {
        Link::Ends(_) => Via::Begin,
        Link::Jump(l, _) => Via::Label(*l),
        Link::Fork(_) => {
            inputs.push(s.declare("first", Sort::Bool));
            Via::First("first".to_string())
        }
    };
    let mut blocks = Blocks::default();
    let e1 = blocks.entry(&mut s, &p.name, (&x.head, &via), &words, &flags)?;
    let e2 = if x.head == y.head {
        e1.clone()
    } else {
        blocks.entry(&mut s, &p.name, (&y.head, &via), &words, &flags)?
    };
    let e1_stops: Vec<String> = e1.iter().map(|(c, _)| c.clone()).collect();
    let e2_stops: Vec<String> = e2.iter().map(|(c, _)| c.clone()).collect();
    let side = |b: &Block| Side::machine(b.head.values(), &flags, Some(mem.clone()));
    let mut shared = Shared::default();
    let one = blocks.run_in(&mut s, &mut shared, &p.name, x, &words, side(x))?;
    let first_ins = std::mem::take(&mut shared.ins);
    let two = blocks.run_in(&mut s, &mut shared, &p.name, y, &words, side(y))?;
    let all1: Vec<(String, String)> = e1.into_iter().chain(one.events.iter().cloned()).collect();
    let all2: Vec<(String, String)> = e2.into_iter().chain(two.events.iter().cloned()).collect();
    let ((stop1, code1), (stop2, code2)) = (machine::first(&all1), machine::first(&all2));
    let parked = Code::Parked.lit();
    let sparked = |stop: &str, code: &str| and(&[stop.to_string(), eq(code, &parked)]);
    s.assert_named(
        "park_checked",
        &and(&[not(&sparked(&stop1, &code1)), not(&sparked(&stop2, &code2))]),
    );
    let mut claims = Vec::new();
    for (k, (u, v)) in first_ins.iter().zip(&shared.ins).enumerate() {
        let (r1, r2) = (reaches(&e1_stops, &one, k), reaches(&e2_stops, &two, k));
        claims.push(eq(&r1, &r2));
        claims.push(implies(&r1, &and(&same(u, v))));
    }
    let mut ends = [same(&one.words, &two.words), same(&one.parks, &two.parks)].concat();
    if let (Some(a), Some(b)) = (&one.mem, &two.mem) {
        ends.push(eq(a, b));
    }
    match (&one.exit, &two.exit) {
        (Exit::Fork { first: f, .. }, Exit::Fork { first: g, .. }) => ends.push(eq(f, g)),
        (Exit::End, Exit::End) => {}
        (Exit::Jump(l), Exit::Jump(m)) if l == m => {}
        _ => {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: format!("{name}: the two blocks leave differently"),
            });
        }
    }
    claims.push(eq(&stop1, &stop2));
    claims.push(implies(&stop1, &eq(&code1, &code2)));
    claims.push(or(&[stop1, and(&ends)]));
    let mut premises = s.clone();
    premises.assert_named("entered", &not(&machine::any(&e1_stops)));
    s.assert_named("rewrite_differs", &not(&and(&claims)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}
