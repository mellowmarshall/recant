use super::{
    Access, ChargeState, Code, Dir, Expr, F, Gives, Link, Need, Oriented, Site, Value, Walk,
};
use crate::ir::{FlagOp, MemOp, Values};

pub(super) fn link_small(link: &Link) -> bool {
    match link {
        Link::Fork(f) => {
            let mut count = 0usize;
            f.cond.each_value(&mut |_| count += 1);
            count <= 8
        }
        Link::Ends(_) | Link::Jump(_, _) => true,
    }
}

fn head_slot(head_vals: &Values, v: Value) -> Option<usize> {
    let base = head_vals.first()?.0;
    let off = v.0.wrapping_sub(base) as usize;
    if head_vals.get(off) == Some(v) {
        Some(off)
    } else {
        head_vals.position(v)
    }
}

impl Walk<'_> {
    pub(super) fn reads(&mut self, e: &Expr, what: &str, site: Site) {
        match e {
            Expr::Lit(_) => {}
            Expr::Val(v) => {
                if let Some((f, k)) = self.env.get(*v) {
                    self.read(f, k, what, site);
                }
            }
            Expr::Bin(_, a, b) => {
                self.reads(a, what, site);
                self.reads(b, what, site);
            }
            Expr::Not(a) | Expr::Shift(_, a, _) => self.reads(a, what, site),
            Expr::Wide(_, args) => args.iter().for_each(|a| self.reads(a, what, site)),
        }
    }

    pub(super) fn reads_head(
        &mut self,
        e: &Expr,
        head_vals: &Values,
        flags: &[F],
        what: &str,
        site: Site,
    ) {
        match e {
            Expr::Lit(_) => {}
            Expr::Val(v) => {
                if let Some(k) = head_slot(head_vals, *v) {
                    self.read(flags[k], k, what, site);
                }
            }
            Expr::Bin(_, a, b) => {
                self.reads_head(a, head_vals, flags, what, site);
                self.reads_head(b, head_vals, flags, what, site);
            }
            Expr::Not(a) | Expr::Shift(_, a, _) => {
                self.reads_head(a, head_vals, flags, what, site);
            }
            Expr::Wide(_, args) => {
                for a in args.iter() {
                    self.reads_head(a, head_vals, flags, what, site);
                }
            }
        }
    }

    #[inline]
    pub(super) fn record(&mut self, k: usize, access: Access) {
        self.access[k] = self.access[k].max(access);
    }

    pub(super) fn read(&mut self, f: F, k: usize, what: &str, site: Site) {
        self.record(k, Access::Read);
        if self.known(f) != F::Is(ChargeState::Borrowed) {
            self.live(f, k, what, site);
        }
    }

    pub(super) fn live(&mut self, f: F, k: usize, what: &str, site: Site) {
        if let Err(g) = self.need(f, ChargeState::Live) {
            let x = self.var(k);
            let msg = format!(
                "{x} is {} here, and {what} reads or writes it",
                g.description()
            );
            self.fault(Code::ParkedAccess, site, msg);
        }
    }

    #[inline]
    pub(super) fn keep_borrow(&mut self, f: F, from: usize, to: usize, site: Site) {
        if from != to {
            self.record(from, Access::Write);
            self.record(to, Access::Write);
            if self.known(f) == F::Is(ChargeState::Borrowed) {
                self.borrow_move_fault(from, to, site);
            }
        }
        if let F::Start(origin) = f
            && origin as usize != to
        {
            self.record(origin as usize, Access::Write);
            self.record(to, Access::Write);
        }
    }

    #[cold]
    #[inline(never)]
    fn borrow_move_fault(&mut self, from: usize, to: usize, site: Site) {
        let x = self.var(from);
        let y = self.var(to);
        self.fault(
            Code::BorrowMutation,
            site,
            format!("shared borrow {x} moves into {y}"),
        );
    }

    pub(super) fn mutation(&mut self, f: F, k: usize, what: &str, site: Site) -> bool {
        self.record(k, Access::Write);
        if self.known(f) != F::Is(ChargeState::Borrowed) {
            return true;
        }
        let x = self.var(k);
        self.fault(
            Code::BorrowMutation,
            site,
            format!("{what} writes shared borrow {x}"),
        );
        false
    }

    pub(super) fn instr(&mut self, i: Oriented<'_>, site: Site) {
        match i {
            Oriented::Update { dst, src, e, .. } => {
                let (f, k) = self.take(src);
                if self.mutation(f, k, "the update", site) {
                    self.live(f, k, "the update", site);
                }
                self.reads(e, "the update", site);
                self.env.insert(dst, (f, k));
            }
            Oriented::Swap { dst, src } => {
                let ((a, j), (b, k)) = (self.take(src.0), self.take(src.1));
                if self.mutation(a, j, "the swap", site) {
                    self.live(a, j, "the swap", site);
                }
                if self.mutation(b, k, "the swap", site) {
                    self.live(b, k, "the swap", site);
                }
                self.env.insert(dst.0, (a, j));
                self.env.insert(dst.1, (b, k));
            }
            Oriented::Mem { op, dst, src, addr } => {
                let what = match op {
                    MemOp::Exch => "the memory exchange `<=> m[e]`",
                    MemOp::Xor => "the memory read `^= m[e]`",
                };
                let (f, k) = self.take(src);
                if self.mutation(f, k, what, site) {
                    self.live(f, k, what, site);
                }
                self.reads(addr, what, site);
                self.env.insert(dst, (f, k));
            }
            Oriented::Flag { op, dst, src } => {
                let (f, k) = self.take(src);
                let out = self.flag(op, f, k, site);
                self.env.insert(dst, (out, k));
            }
            Oriented::Call {
                dir,
                proc,
                args,
                results,
            } => self.call(dir, proc, args, results, site),
        }
    }

    /// A park-flag instruction on variable `k` with flag `f`: the flag it
    /// gives.
    fn flag(&mut self, op: FlagOp, f: F, k: usize, site: Site) -> F {
        let what = crate::print::flag_op(op);
        if matches!(op, FlagOp::OutCommit | FlagOp::UnOutCommit) {
            self.read(f, k, what, site);
            return f;
        }
        if !self.mutation(f, k, what, site) {
            return f;
        }
        let x = self.var(k).to_string();
        match op {
            FlagOp::Park { z } => {
                if let Err(g) = self.need(f, ChargeState::Live) {
                    let msg = format!(
                        "`{x}` is {} here, and `park` needs it live",
                        g.description()
                    );
                    self.fault(Code::ParkParked, site, msg);
                }
                F::Is(ChargeState::parked(z))
            }
            FlagOp::Wake { z } => {
                if let Err(g) = self.need(f, ChargeState::parked(z)) {
                    let code =
                        [Code::WakeMode, Code::WakeLive][usize::from(g == ChargeState::Live)];
                    let msg = format!(
                        "`{x}` is {} here, and this wake needs it {}",
                        g.description(),
                        ChargeState::parked(z).description()
                    );
                    self.fault(code, site, msg);
                }
                F::Is(ChargeState::Live)
            }
            FlagOp::Burn
            | FlagOp::Unburn
            | FlagOp::InExch
            | FlagOp::InEnd
            | FlagOp::OutCommit
            | FlagOp::UnInExch
            | FlagOp::UnInEnd
            | FlagOp::UnOutCommit => {
                let name = format!("`{}`", crate::print::flag_op(op));
                self.live(f, k, &name, site);
                f
            }
        }
    }

    /// A call in direction `dir`: the flags it passes against the callee's
    /// summary for that direction; its results get the summary's ends.
    fn call(&mut self, dir: Dir, proc: usize, args: &Values, results: &Values, site: Site) {
        let sum = self.sums.of(dir, proc);
        let passed: Vec<(F, usize)> = args.iter().map(|v| self.take(v)).collect();
        let mut differ = Vec::new();
        let mut wrong = vec![false; results.len()];
        let callee = &self.module.procs[proc].name;
        let how = ["call", "uncall"][usize::from(dir == Dir::Backward)];
        for (k, (&need, &access)) in sum.needs.iter().zip(&sum.access).enumerate() {
            let Some(&(f, from)) = passed.get(k) else {
                continue;
            };
            self.keep_borrow(f, from, k, site);
            if access == Access::Write && !self.mutation(f, k, how, site) {
                wrong[k] = true;
                continue;
            }
            self.record(k, access);
            let Need::Is(want) = need else { continue };
            let want = ChargeState::from(want);
            if want == ChargeState::Live && self.known(f) == F::Is(ChargeState::Borrowed) {
                continue;
            }
            if let Err(g) = self.need(f, want) {
                let x = self.var(k);
                if access == Access::Borrow {
                    let msg = format!(
                        "cannot borrow {x} in {how} {callee}: it is {}",
                        g.description()
                    );
                    self.fault(Code::ParkedAccess, site, msg);
                } else {
                    differ.push(format!(
                        "{x} is {}, it needs {}",
                        g.description(),
                        want.description()
                    ));
                }
                wrong[k] = true;
            }
        }
        if !differ.is_empty() {
            self.fault(
                Code::CallFlags,
                site,
                format!("{how} {callee}: {}", differ.join("; ")),
            );
        }
        self.env.reanchor_if_empty(results);
        for (k, (v, gives)) in results.iter().zip(&sum.gives).enumerate() {
            let f = match gives {
                _ if wrong[k] || self.known(passed[k].0) == F::Is(ChargeState::Borrowed) => {
                    passed[k].0
                }
                Gives::Is(g) => F::Is(ChargeState::from(*g)),
                Gives::Keeps(j) => passed.get(*j).map_or(F::Is(ChargeState::Live), |p| p.0),
            };
            self.env.insert(v, (f, k));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BlockEnv, Entered, Record, Summary, Sums};
    use super::*;
    use crate::ir::{Block, Module, Proc};
    use crate::wf::{self, CheckedFlow};
    use std::sync::Arc;

    #[test]
    fn empty_passthrough_block_records_keep_borrow_origin_writes() {
        let m = Module {
            vars: vec!["x".into(), "y".into()],
            procs: vec![Proc {
                borrowed: vec![],
                name: "empty".into(),
                blocks: vec![Arc::new(Block {
                    head: Link::Ends(vec![Value(u32::MAX - 3), Value(u32::MAX - 2)].into()),
                    body: vec![],
                    tail: Link::Ends(vec![Value(u32::MAX - 3), Value(u32::MAX - 2)].into()),
                })],
            }],
            main: Proc {
                borrowed: vec![],
                name: "main".into(),
                blocks: vec![Arc::new(Block {
                    head: Link::Ends(vec![Value(0), Value(1)].into()),
                    body: vec![],
                    tail: Link::Ends(vec![Value(0), Value(1)].into()),
                })],
            },
        };
        let c = wf::check(&m).expect("wf");
        let sums = Sums {
            call: vec![Summary::identity(2)],
            uncall: vec![Summary::identity(2)],
        };
        let mut w = Walk {
            module: c.module(),
            flow: c.proc_flow(Some(0)),
            proc: Some(0),
            dir: Dir::Forward,
            sums: &sums,
            needs: vec![None; 2],
            access: vec![Access::Idle; 2],
            env: BlockEnv::new(2),
            entered: vec![Entered::Unseen; 1],
            end: None,
            record: Record::None,
            trace: None,
            faults: Vec::new(),
        };
        let mut todo = Vec::new();
        w.block(0, vec![F::Start(1), F::Start(0)], &mut todo);
        assert_eq!(w.access, vec![Access::Write, Access::Write]);
        assert!(w.env.is_empty());
    }
}
