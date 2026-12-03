//! The walk of one procedure for the park-flag check (`crate::park`), in
//! one direction, as the interpreter runs it: from its first block in run
//! order, each block's head, its instructions in run order
//! (`invert::Oriented`) and its tail, each block once. A block with a
//! conditional entry (an `if` join or a loop's top) is walked from the
//! first label that reaches it; the other label's flags are compared with
//! those.
//!
//! A procedure of the table starts with unknown flags: the flag variable
//! `k` had at the start ([`F::Start`]). The first rule that needs a flag
//! of one fixes it (`needs`), so the walk gives the procedure's
//! [`Summary`]. `main` starts with every variable live.
//!
//! Only park and wake change a flag: an update, a swap, a memory
//! instruction and a burn give their results their sources' flags, also
//! after a fault, so one mistake is reported once and the walk goes on.

use super::{BlockFlags, Fault, Flag, Gives, Need, Summary, Sums};
use crate::interp::Site;
use crate::invert::{self, Oriented};
use crate::ir::{Dir, Expr, FlagOp, Link, MemOp, Proc, Region, Value};
use crate::wf::{Checked, ProcInfo};
use recant_syntax::diag::Code;
use std::collections::HashMap;

/// A flag during a walk: known, or the start flag of variable `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F {
    /// Known.
    Is(Flag),
    /// The flag variable `k` had at the procedure's start.
    Start(usize),
    /// Lost: the arms of an `if` left different flags (a fault already
    /// says so); no rule needs anything of it, so the mistake is reported
    /// once.
    Lost,
}

/// The words for a flag.
fn says(f: Flag) -> &'static str {
    match f {
        None => "live",
        Some(false) => "parked",
        Some(true) => "parked NullZero",
    }
}

/// Per-block forward flag trace across all blocks of a procedure.
type ProcBlocks = Vec<Option<BlockFlags>>;

/// The state of one walk.
struct Walk<'c> {
    c: &'c Checked<'c>,
    info: &'c ProcInfo,
    proc: Option<usize>,
    dir: Dir,
    sums: &'c Sums,
    /// What the start flag of each variable must be, once a rule fixed it.
    needs: Vec<Option<Flag>>,
    /// The flag and the variable (its store position) of each live value.
    env: HashMap<Value, (F, usize)>,
    /// The flags each block was entered with, once it was; for an `if`
    /// join, the first arm's flags until the second arm arrives.
    entered: Vec<Option<Vec<F>>>,
    /// The flags at the procedure's end, once it was reached.
    end: Option<Vec<F>>,
    /// Optional per-block forward flag trace: `trace[b][0]` on entry and
    /// `trace[b][k + 1]` immediately after `block.body[k]`.
    trace: Option<ProcBlocks>,
    faults: Vec<Fault>,
}

/// Walk procedure `proc` (`None`: `main`) of `c` in direction `dir` with
/// the summaries `sums`: its faults and its summary.
pub(super) fn proc(
    c: &Checked,
    proc: Option<usize>,
    dir: Dir,
    sums: &Sums,
) -> (Vec<Fault>, Summary) {
    let (faults, summary, _) = run(c, proc, dir, sums, false);
    (faults, summary)
}

/// Walk `main` forward with `sums`, recording concrete park flags at entry and
/// after every instruction of each reachable block.
pub(super) fn main_forward(c: &Checked, sums: &Sums) -> (Vec<Fault>, ProcBlocks) {
    let (faults, _, trace) = run(c, None, Dir::Forward, sums, true);
    (faults, trace.expect("trace recorded"))
}

fn run(
    c: &Checked,
    proc: Option<usize>,
    dir: Dir,
    sums: &Sums,
    record: bool,
) -> (Vec<Fault>, Summary, Option<ProcBlocks>) {
    let n = c.module().vars.len();
    let info = match proc {
        Some(p) => &*c.procs[p],
        None => &*c.main,
    };
    let n_blocks = body(c, proc).blocks.len();
    let mut w = Walk {
        c,
        info,
        proc,
        dir,
        sums,
        needs: vec![None; n],
        env: HashMap::new(),
        entered: vec![None; n_blocks],
        end: None,
        trace: record.then(|| vec![None; n_blocks]),
        faults: Vec::new(),
    };
    let start = match proc {
        Some(_) => (0..n).map(F::Start).collect(),
        None => vec![F::Is(None); n],
    };
    let first = match dir {
        Dir::Forward => info.begin,
        Dir::Backward => info.end,
    };
    let mut todo = vec![(first, start)];
    while let Some((b, flags)) = todo.pop() {
        w.block(b, flags, &mut todo);
    }
    let end = w
        .end
        .take()
        .unwrap_or_else(|| (0..n).map(F::Start).collect());
    if proc.is_none() {
        w.end_live(&end);
    }
    let summary = Summary {
        needs: w
            .needs
            .iter()
            .map(|f| f.map_or(Need::Any, Need::Is))
            .collect(),
        gives: end
            .iter()
            .map(|f| match w.known(*f) {
                F::Is(g) => Gives::Is(g),
                F::Start(k) => Gives::Keeps(k),
                F::Lost => Gives::Is(None),
            })
            .collect(),
    };
    (w.faults, summary, w.trace)
}

/// The blocks left to walk: each index, and the flags passed to it.
type Todo = Vec<(usize, Vec<F>)>;

/// Procedure `proc` of `c` (`None`: `main`).
fn body<'m>(c: &Checked<'m>, proc: Option<usize>) -> &'m Proc {
    let m = c.module();
    proc.map_or(&m.main, |p| &m.procs[p])
}

impl Walk<'_> {
    /// `f` with what the walk fixed so far.
    fn known(&self, f: F) -> F {
        match f {
            F::Start(k) => self.needs[k].map_or(f, F::Is),
            _ => f,
        }
    }

    /// Need `f` to be `want`: an unknown start flag becomes `want`; a known
    /// other flag is given back.
    fn need(&mut self, f: F, want: Flag) -> Result<(), Flag> {
        match self.known(f) {
            F::Is(g) if g == want => Ok(()),
            F::Is(g) => Err(g),
            F::Lost => Ok(()),
            F::Start(k) => {
                self.needs[k] = Some(want);
                Ok(())
            }
        }
    }

    /// Are `a` and `b` the same flag (an unknown start flag becomes the
    /// other's known one)?
    fn same(&mut self, a: F, b: F) -> bool {
        match (self.known(a), self.known(b)) {
            (x, y) if x == y || x == F::Lost || y == F::Lost => true,
            (F::Start(_), F::Is(g)) => self.need(a, g).is_ok(),
            (F::Is(g), F::Start(_)) => self.need(b, g).is_ok(),
            _ => false,
        }
    }

    fn fault(&mut self, code: Code, site: Site, message: String) {
        let name = body(self.c, self.proc).name.clone();
        self.faults.push(Fault {
            code,
            proc: self.proc,
            site,
            name,
            message,
        });
    }

    fn var(&self, k: usize) -> &str {
        &self.c.module().vars[k]
    }

    fn take(&mut self, v: Value) -> (F, usize) {
        self.env.remove(&v).unwrap_or((F::Is(None), 0))
    }

    /// Concrete park flags of every store slot currently live in `self.env`.
    fn current_flags(&self, n: usize) -> Vec<Flag> {
        let mut out = vec![None; n];
        for &(f, k) in self.env.values() {
            if let F::Is(g) = self.known(f) {
                out[k] = g;
            }
        }
        out
    }

    /// Need every value `e` reads live, for `what` at `site`.
    fn reads(&mut self, e: &Expr, what: &str, site: Site) {
        let mut vs = Vec::new();
        e.each_value(&mut |v| vs.push(v));
        for v in vs {
            if let Some(&(f, k)) = self.env.get(&v) {
                self.live(f, k, what, site);
            }
        }
    }

    /// Need variable `k`'s flag `f` live, for `what` at `site`.
    fn live(&mut self, f: F, k: usize, what: &str, site: Site) {
        if let Err(g) = self.need(f, None) {
            let x = self.var(k).to_string();
            let msg = format!("`{x}` is {} here, and {what} reads or writes it", says(g));
            self.fault(Code::ParkedAccess, site, msg);
        }
    }

    /// The site of block `b`'s head or tail, as the run meets it.
    fn site(&self, b: usize, head: bool) -> Site {
        match (head, self.dir) {
            (true, Dir::Forward) | (false, Dir::Backward) => Site::Head(b),
            _ => Site::Tail(b),
        }
    }

    /// What a fork's condition is, in the forward program: at a block's
    /// head, an exit assertion or a loop's entry assertion.
    fn cond_name(&self, region: Region, site: Site) -> &'static str {
        match (region, matches!(site, Site::Head(_))) {
            (Region::If, false) => "the `if` condition",
            (Region::If, true) => "the `if` exit assertion",
            (Region::Loop, true) => "the loop's entry assertion",
            (Region::Loop, false) => "the loop's exit condition",
        }
    }

    fn block(&mut self, b: usize, flags: Vec<F>, todo: &mut Todo) {
        let block = &body(self.c, self.proc).blocks[b];
        let (head, tail) = invert::oriented(block, self.dir);
        let site = self.site(b, true);
        let join = matches!(head, Link::Fork(f) if f.region == Region::If);
        let flags = match self.entered[b].clone() {
            // an `if` join is walked once both arms arrived
            None if join => return self.entered[b] = Some(flags),
            None => flags,
            Some(had) if join => self.join(head, site, &had, &flags),
            Some(had) => return drop(self.join(head, site, &had, &flags)),
        };
        self.entered[b] = Some(flags.clone());
        debug_assert!(self.env.is_empty(), "block entry expects empty value env");
        for (k, (v, f)) in head.values().iter().zip(flags).enumerate() {
            self.env.insert(*v, (f, k));
        }
        if let Link::Fork(f) = head {
            let what = self.cond_name(f.region, site);
            self.reads(&f.cond, what, site);
        }
        let n_vars = self.needs.len();
        let mut states = self.trace.is_some().then(|| {
            let mut v = Vec::with_capacity(block.body.len() + 1);
            v.push(self.current_flags(n_vars));
            v
        });
        let n = block.body.len();
        for i in 0..n {
            let k = match self.dir {
                Dir::Forward => i,
                Dir::Backward => n - 1 - i,
            };
            self.instr(Oriented::of(&block.body[k], self.dir), Site::Instr(b, k));
            if let Some(st) = &mut states {
                st.push(self.current_flags(n_vars));
            }
        }
        if let (Some(trace), Some(st)) = (&mut self.trace, states) {
            trace[b] = Some(st);
        }
        let site = self.site(b, false);
        if let Link::Fork(f) = tail {
            let what = self.cond_name(f.region, site);
            self.reads(&f.cond, what, site);
        }
        let out: Vec<F> = tail.values().iter().map(|v| self.take(*v).0).collect();
        if let Link::Ends(_) = tail {
            self.end = Some(out);
            return;
        }
        let lands = match self.dir {
            Dir::Forward => &self.info.heads,
            Dir::Backward => &self.info.tails,
        };
        for l in tail.labels() {
            if let Some(&next) = lands.get(l) {
                todo.push((next, out.clone()));
            }
        }
    }

    /// The second label of a conditional entry: its flags must be the
    /// first's. The flags to walk on: the first's, lost where they differ.
    fn join(&mut self, head: &Link, site: Site, had: &[F], flags: &[F]) -> Vec<F> {
        let mut out = had.to_vec();
        let Link::Fork(f) = head else { return out };
        let mut differ = Vec::new();
        for (k, (a, b)) in had.iter().zip(flags).enumerate() {
            if !self.same(*a, *b) {
                let (a, b) = (self.known(*a), self.known(*b));
                differ.push(format!("`{}` ({} and {})", self.var(k), shown(a), shown(b)));
                out[k] = F::Lost;
            }
        }
        if differ.is_empty() {
            return out;
        }
        let (code, msg) = match f.region {
            Region::If => (
                Code::JoinFlags,
                "the two arms of this `if` leave different park flags: ",
            ),
            Region::Loop => (
                Code::LoopFlags,
                "this loop's top has other park flags on a return than on entry: ",
            ),
        };
        self.fault(code, site, format!("{msg}{}", differ.join(", ")));
        out
    }

    fn instr(&mut self, i: Oriented<'_>, site: Site) {
        match i {
            Oriented::Update { dst, src, e, .. } => {
                let (f, k) = self.take(src);
                self.live(f, k, "the update", site);
                self.reads(e, "the update", site);
                self.env.insert(dst, (f, k));
            }
            Oriented::Swap { dst, src } => {
                let ((a, j), (b, k)) = (self.take(src.0), self.take(src.1));
                self.live(a, j, "the swap", site);
                self.live(b, k, "the swap", site);
                self.env.insert(dst.0, (a, j));
                self.env.insert(dst.1, (b, k));
            }
            Oriented::Mem { op, dst, src, addr } => {
                let what = match op {
                    MemOp::Exch => "the memory exchange `<=> m[e]`",
                    MemOp::Xor => "the memory read `^= m[e]`",
                };
                let (f, k) = self.take(src);
                self.live(f, k, what, site);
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
        let x = self.var(k).to_string();
        match op {
            FlagOp::Park { z } => {
                if let Err(g) = self.need(f, None) {
                    let msg = format!("`{x}` is {} here, and `park` needs it live", says(g));
                    self.fault(Code::ParkParked, site, msg);
                }
                F::Is(Some(z))
            }
            FlagOp::Wake { z } => {
                if let Err(g) = self.need(f, Some(z)) {
                    let code = [Code::WakeMode, Code::WakeLive][usize::from(g.is_none())];
                    let msg = format!(
                        "`{x}` is {} here, and this wake needs it {}",
                        says(g),
                        says(Some(z))
                    );
                    self.fault(code, site, msg);
                }
                F::Is(None)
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
        let (mut differ, mut wrong) = (Vec::new(), vec![false; results.len()]);
        for (k, need) in sum.needs.iter().enumerate() {
            let (Need::Is(want), Some(&(f, _))) = (need, passed.get(k)) else {
                continue;
            };
            if let Err(g) = self.need(f, *want) {
                differ.push(format!(
                    "`{}` is {}, it needs {}",
                    self.var(k),
                    says(g),
                    says(*want)
                ));
                wrong[k] = true;
            }
        }
        if !differ.is_empty() {
            let callee = &self.c.module().procs[proc].name;
            let how = ["call", "uncall"][usize::from(dir == Dir::Backward)];
            let msg = format!("`{how} {callee}`: {}", differ.join("; "));
            self.fault(Code::CallFlags, site, msg);
        }
        // a variable passed with the wrong flag keeps it, so one mistake is
        // reported once
        for (k, (v, gives)) in results.iter().zip(&sum.gives).enumerate() {
            let f = match gives {
                _ if wrong[k] => passed[k].0,
                Gives::Is(g) => F::Is(*g),
                Gives::Keeps(j) => passed.get(*j).map_or(F::Is(None), |p| p.0),
            };
            self.env.insert(*v, (f, k));
        }
    }

    /// `main` ends with every variable live.
    fn end_live(&mut self, end: &[F]) {
        let parked: Vec<String> = end
            .iter()
            .enumerate()
            .filter(|(_, f)| !matches!(self.known(**f), F::Is(None) | F::Lost))
            .map(|(k, f)| format!("`{}` ({})", self.var(k), shown(self.known(*f))))
            .collect();
        if !parked.is_empty() {
            let site = self.site(self.info.end, false);
            let msg = format!(
                "`main` ends with {} parked; a run ends with every variable live",
                parked.join(", ")
            );
            self.fault(Code::EndParked, site, msg);
        }
    }
}

/// The words for a flag of a walk.
fn shown(f: F) -> String {
    match f {
        F::Is(g) => says(g).to_string(),
        F::Start(k) => format!("as at the start for variable {k}"),
        F::Lost => "lost".to_string(),
    }
}
