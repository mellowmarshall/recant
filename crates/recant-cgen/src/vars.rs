use recant_mir::ir::{Instr, Link, Proc, Value, Values};
use std::collections::BTreeMap;

/// The store variable each value holds (#2074, #2121), as runs of
/// consecutive values that hold consecutive variables: each run's first
/// value, with its length and first variable. A head defines one value
/// per store word, so a table by value number grew with blocks times store
/// words; the runs grow with the links and instructions.
pub(crate) struct Vars(BTreeMap<u32, (u32, u32)>);

impl Vars {
    pub(crate) fn of(p: &Proc, n: usize) -> Result<Vars, String> {
        let mut vars = Vars(BTreeMap::new());
        for b in &p.blocks {
            vars.define_list(vars_of(&b.head, n)?)?;
            for i in &b.body {
                vars.instr(i, n)?;
            }
            vars.expect_list(vars_of(&b.tail, n)?)?;
        }
        Ok(vars)
    }

    pub(crate) fn get(&self, v: Value) -> Result<usize, String> {
        match self.run_at(v.0) {
            Some((first, (_, var))) => Ok((var + (v.0 - first)) as usize),
            None => Err(format!("%{} is not defined", v.0)),
        }
    }

    fn run_at(&self, v: u32) -> Option<(u32, (u32, u32))> {
        let (&first, &run) = self.0.range(..=v).next_back()?;
        (u64::from(v) < u64::from(first) + u64::from(run.0)).then_some((first, run))
    }

    fn define_list(&mut self, vs: &Values) -> Result<(), String> {
        let mut var = 0;
        for (first, len) in vs.spans() {
            self.define(first, var, len)?;
            var += len;
        }
        Ok(())
    }

    fn expect_list(&self, vs: &Values) -> Result<(), String> {
        let mut var = 0;
        for (first, len) in vs.spans() {
            self.expect(first, var, len)?;
            var += len;
        }
        Ok(())
    }

    /// Values `first` on, `len` of them, hold variables `var` on.
    fn define(&mut self, first: Value, var: usize, len: usize) -> Result<(), String> {
        let end = u64::from(first.0) + len as u64;
        let taken = match self.run_at(first.0) {
            Some(_) => Some(first.0),
            None => self
                .0
                .range(first.0..)
                .next()
                .map(|(&v, _)| v)
                .filter(|&v| u64::from(v) < end),
        };
        let free = taken.map_or(len, |v| (v - first.0) as usize);
        if var + free > u32::MAX as usize {
            return Err(format!(
                "variable {} is out of range",
                var.max(u32::MAX as usize)
            ));
        }
        if let Some(v) = taken {
            return Err(format!("%{v} is defined twice"));
        }
        let (var, len) = (var as u32, len as u32);
        let before = first.0.checked_sub(1).and_then(|v| self.run_at(v));
        match before {
            Some((at, (n, k))) if k + n == var => {
                self.0.insert(at, (n + len, k));
            }
            _ => {
                self.0.insert(first.0, (len, var));
            }
        }
        Ok(())
    }

    /// Values `first` on, `len` of them, hold variables `var` on.
    fn expect(&self, first: Value, var: usize, len: usize) -> Result<(), String> {
        let (mut v, mut want, mut left) = (first.0, var, len);
        while left > 0 {
            let Some((at, (n, k))) = self.run_at(v) else {
                return Err(format!("%{v} is not defined"));
            };
            let got = (k + (v - at)) as usize;
            if got != want {
                return Err(format!("%{v} holds variable {got}, not {want}"));
            }
            let take = left.min((u64::from(at) + u64::from(n) - u64::from(v)) as usize);
            (v, want, left) = (v.wrapping_add(take as u32), want + take, left - take);
        }
        Ok(())
    }

    fn instr(&mut self, i: &Instr, n: usize) -> Result<(), String> {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                let var = self.get(*src)?;
                self.define(*dst, var, 1)
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (self.get(src.0)?, self.get(src.1)?);
                self.define(dst.0, a, 1)?;
                self.define(dst.1, b, 1)
            }
            Instr::Call { args, results, .. } => {
                if args.len() != n || results.len() != n {
                    return Err(format!(
                        "a call passes {} values for {n} variables",
                        args.len()
                    ));
                }
                self.expect_list(args)?;
                self.define_list(results)
            }
        }
    }
}

fn vars_of(l: &Link, n: usize) -> Result<&Values, String> {
    let vs = l.values();
    if vs.len() == n {
        Ok(vs)
    } else {
        Err(format!(
            "a link passes {} values for {n} variables",
            vs.len()
        ))
    }
}
