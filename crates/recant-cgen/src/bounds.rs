#![doc = "Active pure assertions and upper-bound facts for deduplicating repeated bounds checks and eliding statically safe `rc_addr` calls."]

use crate::expr::c_with;
use crate::scratch::Locals;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr};

#[derive(Clone)]
struct Fact {
    text: String,
    reads: Vec<usize>,
    upper: Option<(String, u64)>,
}

#[derive(Clone, Default)]
pub(crate) struct Bounds {
    facts: Vec<Fact>,
    ranges: Vec<(usize, u32, u32)>,
}

fn reads_of(e: &Expr, vars: &Vars) -> Result<Vec<usize>, String> {
    let mut reads = Vec::new();
    let mut bad = None;
    e.each_value(&mut |v| match vars.get(v) {
        Ok(k) => reads.push(k),
        Err(why) => bad = Some(why),
    });
    if let Some(why) = bad {
        return Err(why);
    }
    reads.sort_unstable();
    reads.dedup();
    Ok(reads)
}

fn upper_bound(e: &Expr, vars: &Vars, locals: &Locals) -> Result<Option<(String, u64)>, String> {
    let Expr::Bin(BinOp::Lt, lhs, rhs) = e else {
        return Ok(None);
    };
    let Expr::Lit(len) = **rhs else {
        return Ok(None);
    };
    if len == 0 {
        return Ok(None);
    }
    Ok(Some((c_with(lhs, vars, locals)?, u64::from(len))))
}

impl Bounds {
    pub(crate) fn new() -> Bounds {
        Bounds::default()
    }

    pub(crate) fn record(
        &mut self,
        e: &Expr,
        text: String,
        vars: &Vars,
        locals: &Locals,
    ) -> Result<(), String> {
        if e.can_assert() || self.facts.iter().any(|f| f.text == text) {
            return Ok(());
        }
        let reads = reads_of(e, vars)?;
        let upper = upper_bound(e, vars, locals)?;
        self.facts.push(Fact { text, reads, upper });
        Ok(())
    }

    pub(crate) fn push_range(&mut self, var: usize, lo: u32, hi: u32) {
        self.ranges.push((var, lo, hi));
    }

    pub(crate) fn pop_range(&mut self) {
        self.ranges.pop();
    }

    pub(crate) fn invalidate_var(&mut self, var: usize) {
        self.facts.retain(|f| f.reads.binary_search(&var).is_err());
    }

    pub(crate) fn invalidate_set(&mut self, vars: &std::collections::BTreeSet<usize>) {
        if vars.is_empty() {
            return;
        }
        self.facts
            .retain(|f| !f.reads.iter().any(|r| vars.contains(r)));
    }

    pub(crate) fn clear_facts(&mut self) {
        self.facts.clear();
    }

    /// A proof independent of any prior assertions. The counted
    /// induction word stays in range for the entire body, including
    /// when the body runs backwards. Refuse any possible underflow.
    pub(crate) fn in_range(&self, addr: &Expr, vars: &Vars, msize: u64) -> bool {
        let (idx, offset) = match addr {
            Expr::Lit(a) => return u64::from(*a) < msize,
            Expr::Val(v) => (*v, 0),
            Expr::Bin(op, a, b) => match (op, &**a, &**b) {
                (BinOp::Sub, Expr::Val(v), Expr::Lit(k)) => (*v, -i64::from(*k)),
                (BinOp::Add, Expr::Val(v), Expr::Lit(k))
                | (BinOp::Add, Expr::Lit(k), Expr::Val(v)) => (*v, i64::from(*k)),
                _ => return false,
            },
            _ => return false,
        };
        vars.get(idx).is_ok_and(|w| {
            self.ranges
                .iter()
                .rev()
                .find(|&&(r, _, _)| r == w)
                .is_some_and(|&(_, lo, hi)| {
                    i64::from(lo) + offset >= 0 && (i64::from(hi) + offset) < msize as i64
                })
        })
    }

    pub(crate) fn in_bounds(
        &self,
        addr: &Expr,
        vars: &Vars,
        locals: &Locals,
        msize: u64,
    ) -> Result<bool, String> {
        if addr.can_assert() {
            return Ok(false);
        }
        if self.in_range(addr, vars, msize) {
            return Ok(true);
        }
        let mut forms = [(0u64, addr); 2];
        let mut count = 1;
        if let Expr::Bin(BinOp::Add, a, b) = addr {
            match (&**a, &**b) {
                (Expr::Lit(base), i) | (i, Expr::Lit(base)) => {
                    forms[1] = (u64::from(*base), i);
                    count = 2;
                }
                _ => {}
            }
        }
        for &(base, idx) in &forms[..count] {
            let text = c_with(idx, vars, locals)?;
            if self
                .facts
                .iter()
                .filter_map(|f| f.upper.as_ref())
                .any(|(u, len)| u == &text && base + *len <= msize)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
