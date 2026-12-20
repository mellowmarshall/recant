//! Incremental park-flag summary cache for `crate::rewrite_cert_park`
//! and `crate::rewrite_cert_session`.

use crate::rewrite_cert_park::{check_one, fault_error, has_flag};
use crate::rmir::EncodeError;
use recant_mir::ir::{Instr, Module};
use recant_mir::park;
use recant_mir::wf::Checked;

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
