use recant_mir::ir::{Instr, Link, Proc, Value, Values};
use std::cell::Cell;

/// The store variable each value holds (#2074, #2121), as runs of
/// consecutive values that hold consecutive variables: each run's first
/// value, with its length and first variable. A head defines one value
/// per store word, so a table by value number grew with blocks times store
/// words; the runs grow with the links and instructions.
pub(crate) struct Vars {
    runs: Vec<(u32, u32, u32)>,
    last: Cell<usize>,
}

fn in_run(v: u32, (first, len, _): (u32, u32, u32)) -> bool {
    v >= first && u64::from(v) < u64::from(first) + u64::from(len)
}

impl Vars {
    pub(crate) fn of(p: &Proc, n: usize) -> Result<Vars, String> {
        let mut vars = Vars {
            runs: Vec::with_capacity(p.blocks.len()),
            last: Cell::new(0),
        };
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
            Some((first, _, var)) => Ok((var + (v.0 - first)) as usize),
            None => Err(format!("%{} is not defined", v.0)),
        }
    }

    fn run_at(&self, v: u32) -> Option<(u32, u32, u32)> {
        if let Some(&run) = self.runs.get(self.last.get())
            && in_run(v, run)
        {
            return Some(run);
        }
        let idx = self.runs.partition_point(|r| r.0 <= v);
        let pos = idx.checked_sub(1)?;
        let run = self.runs[pos];
        if in_run(v, run) {
            self.last.set(pos);
            Some(run)
        } else {
            None
        }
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
        let idx = if self.runs.last().is_some_and(|r| r.0 <= first.0) {
            self.runs.len()
        } else {
            self.runs.partition_point(|r| r.0 <= first.0)
        };
        let in_prev = idx > 0 && in_run(first.0, self.runs[idx - 1]);
        let taken = if in_prev {
            Some(first.0)
        } else {
            self.runs
                .get(idx)
                .map(|r| r.0)
                .filter(|&v| u64::from(v) < end)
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
        if len == 0 {
            return Ok(());
        }
        let (var, len) = (var as u32, len as u32);
        if idx > 0 {
            let prev = &mut self.runs[idx - 1];
            if u64::from(prev.0) + u64::from(prev.1) == u64::from(first.0)
                && u64::from(prev.2) + u64::from(prev.1) == u64::from(var)
            {
                prev.1 += len;
                self.last.set(idx - 1);
                return Ok(());
            }
        }
        if idx == self.runs.len() {
            self.runs.push((first.0, len, var));
        } else {
            self.runs.insert(idx, (first.0, len, var));
        }
        self.last.set(idx);
        Ok(())
    }

    /// Values `first` on, `len` of them, hold variables `var` on.
    fn expect(&self, first: Value, var: usize, len: usize) -> Result<(), String> {
        let (mut v, mut want, mut left) = (first.0, var, len);
        while left > 0 {
            let Some((at, n, k)) = self.run_at(v) else {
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

#[cfg(test)]
mod tests {
    use super::Vars;
    use recant_mir::ir::{Block, Expr, Instr, Label, Link, Proc, UpdateOp, Value, Values};
    use std::sync::Arc;

    fn vals(vs: &[u32]) -> Values {
        vs.iter().copied().map(Value).collect()
    }

    #[test]
    fn runs_lookup_merge_non_monotonic_and_errors() {
        let p = Proc {
            borrowed: Vec::new(),
            name: "multi".into(),
            blocks: vec![
                Arc::new(Block {
                    head: Link::Ends(vals(&[10, 11, 12])),
                    body: vec![Instr::Update {
                        op: UpdateOp::Add,
                        dst: Value(13),
                        src: Value(10),
                        e: Expr::Lit(1),
                    }],
                    tail: Link::Jump(Label(0), vals(&[13, 11, 12])),
                }),
                Arc::new(Block {
                    head: Link::Jump(Label(0), vals(&[0, 1, 2])),
                    body: vec![
                        Instr::Update {
                            op: UpdateOp::Xor,
                            dst: Value(3),
                            src: Value(1),
                            e: Expr::Lit(5),
                        },
                        Instr::Swap {
                            dst: (Value(4), Value(5)),
                            src: (Value(0), Value(2)),
                        },
                    ],
                    tail: Link::Ends(vals(&[4, 3, 5])),
                }),
            ],
        };
        let vars = Vars::of(&p, 3).expect("valid vars");
        for (id, want) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (3, 1),
            (4, 0),
            (5, 2),
            (10, 0),
            (11, 1),
            (12, 2),
            (13, 0),
            (12, 2),
            (1, 1),
            (0, 0),
        ] {
            assert_eq!(vars.get(Value(id)), Ok(want));
        }
        assert_eq!(vars.get(Value(9)), Err("%9 is not defined".into()));

        let merged = Proc {
            borrowed: Vec::new(),
            name: "merged".into(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vals(&[0, 1])),
                body: vec![Instr::Swap {
                    dst: (Value(2), Value(3)),
                    src: (Value(0), Value(1)),
                }],
                tail: Link::Ends(vals(&[2, 3])),
            })],
        };
        let mvars = Vars::of(&merged, 2).expect("merged vars");
        assert_eq!(mvars.get(Value(2)), Ok(0));
        assert_eq!(mvars.get(Value(3)), Ok(1));

        let dup = Proc {
            borrowed: Vec::new(),
            name: "dup".into(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vals(&[0, 1])),
                body: vec![Instr::Update {
                    op: UpdateOp::Add,
                    dst: Value(1),
                    src: Value(0),
                    e: Expr::Lit(1),
                }],
                tail: Link::Ends(vals(&[1, 1])),
            })],
        };
        let err = Vars::of(&dup, 2).err();
        assert_eq!(err, Some("%1 is defined twice".into()));
    }
}
