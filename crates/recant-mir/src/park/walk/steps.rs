use super::{Access, ChargeState, Code, Dir, F, Gives, Need, Oriented, Site, Value, Walk};
use crate::ir::{FlagOp, MemOp};

impl Walk<'_> {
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
            | FlagOp::OutCommit
            | FlagOp::UnInExch
            | FlagOp::UnOutCommit => {
                let name = format!("`{}`", crate::print::flag_op(op));
                self.live(f, k, &name, site);
                f
            }
        }
    }

    /// A call in direction `dir`: the flags it passes against the callee's
    /// summary for that direction; its results get the summary's ends.
    fn call(&mut self, dir: Dir, proc: usize, args: &[Value], results: &[Value], site: Site) {
        let sum = self.sums.of(dir, proc).clone();
        let passed: Vec<(F, usize)> = args.iter().map(|v| self.take(*v)).collect();
        let mut differ = Vec::new();
        let mut wrong = vec![false; results.len()];
        let callee = &self.c.module().procs[proc].name;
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
        // a variable passed with the wrong flag keeps it, so one mistake is
        // reported once
        for (k, (v, gives)) in results.iter().zip(&sum.gives).enumerate() {
            let f = match gives {
                _ if wrong[k] || self.known(passed[k].0) == F::Is(ChargeState::Borrowed) => {
                    passed[k].0
                }
                Gives::Is(g) => F::Is(ChargeState::from(*g)),
                Gives::Keeps(j) => passed.get(*j).map_or(F::Is(ChargeState::Live), |p| p.0),
            };
            self.env.insert(*v, (f, k));
        }
    }
}
