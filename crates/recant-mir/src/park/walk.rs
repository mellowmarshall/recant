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

use super::charge::{Access, ChargeState};
use super::{BlockFlags, Fault, Flag, Gives, Need, Summary, Sums};
use crate::ids::IdMap;
use crate::interp::Site;
use crate::invert::{self, Oriented};
use crate::ir::{Dir, Expr, Instr, Link, Proc, Region, Value};
use crate::wf::{Checked, ProcInfo};
use recant_ast::diag::Code;

mod steps;

/// A flag during a walk: known, or the start flag of variable `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F {
    /// Known.
    Is(ChargeState),
    /// The flag variable `k` had at the procedure's start.
    Start(usize),
    /// Lost: the arms of an `if` left different flags (a fault already
    /// says so); no rule needs anything of it, so the mistake is reported
    /// once.
    Lost,
}

/// Per-block forward flag trace across all blocks of a procedure.
type ProcBlocks = Vec<Option<BlockFlags>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Record {
    None,
    Full,
    Barriers,
}

/// The state of one walk.
struct Walk<'c> {
    c: &'c Checked<'c>,
    info: &'c ProcInfo,
    proc: Option<usize>,
    dir: Dir,
    sums: &'c Sums,
    /// What the start flag of each variable must be, once a rule fixed it.
    needs: Vec<Option<ChargeState>>,
    access: Vec<Access>,
    /// The flag and the variable (its store position) of each live value.
    env: IdMap<Value, (F, usize)>,
    /// The flags each block was entered with, once it was; for an `if`
    /// join, the first arm's flags until the second arm arrives.
    entered: Vec<Option<Vec<F>>>,
    /// The flags at the procedure's end, once it was reached.
    end: Option<Vec<F>>,
    /// How forward flag states are recorded for each block.
    record: Record,
    /// Optional per-block forward flag trace (`Full` or `Barriers`).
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
    let (faults, summary, _) = run(c, proc, dir, sums, Record::None);
    (faults, summary)
}

/// Walk `main` forward with `sums`, recording concrete park flags at entry and
/// after every instruction of each reachable block.
pub(super) fn main_forward(c: &Checked, sums: &Sums) -> (Vec<Fault>, ProcBlocks) {
    let (faults, _, trace) = run(c, None, Dir::Forward, sums, Record::Full);
    (faults, trace.expect("trace recorded"))
}

/// Walk `main` forward with `sums`, recording concrete park flags only at
/// barriers: block entry, after each flag/call instruction, and block end.
pub(super) fn main_barriers(c: &Checked, sums: &Sums) -> (Vec<Fault>, ProcBlocks) {
    let (faults, _, trace) = run(c, None, Dir::Forward, sums, Record::Barriers);
    (faults, trace.expect("barriers recorded"))
}

fn run(
    c: &Checked,
    proc: Option<usize>,
    dir: Dir,
    sums: &Sums,
    record: Record,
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
        access: vec![Access::Idle; n],
        env: IdMap::default(),
        entered: vec![None; n_blocks],
        end: None,
        record,
        trace: (record != Record::None).then(|| vec![None; n_blocks]),
        faults: Vec::new(),
    };
    let mut start = match proc {
        Some(_) => (0..n).map(F::Start).collect(),
        None => vec![F::Is(ChargeState::Live); n],
    };
    for &slot in &body(c, proc).borrowed {
        start[slot] = F::Is(ChargeState::Borrowed);
        w.needs[slot] = Some(ChargeState::Live);
        w.access[slot] = Access::Borrow;
    }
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
            .map(|f| f.map_or(Need::Any, |state| Need::Is(state.flag())))
            .collect(),
        gives: end
            .iter()
            .enumerate()
            .map(|(k, f)| match w.known(*f) {
                F::Is(ChargeState::Borrowed) => Gives::Keeps(k),
                F::Is(g) => Gives::Is(g.flag()),
                F::Start(k) => Gives::Keeps(k),
                F::Lost => Gives::Is(None),
            })
            .collect(),
        access: w.access,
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
    fn need(&mut self, f: F, want: ChargeState) -> Result<(), ChargeState> {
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
        self.env.remove(&v).unwrap_or((F::Is(ChargeState::Live), 0))
    }

    /// Concrete park flags of every store slot currently live in `self.env`.
    fn current_flags(&self, n: usize) -> Vec<Flag> {
        let mut out = vec![None; n];
        for &(f, k) in self.env.values() {
            if let F::Is(g) = self.known(f) {
                out[k] = g.flag();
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
                self.read(f, k, what, site);
            }
        }
    }

    fn record(&mut self, k: usize, access: Access) {
        self.access[k] = self.access[k].max(access);
    }

    fn read(&mut self, f: F, k: usize, what: &str, site: Site) {
        self.record(k, Access::Read);
        if self.known(f) != F::Is(ChargeState::Borrowed) {
            self.live(f, k, what, site);
        }
    }

    fn live(&mut self, f: F, k: usize, what: &str, site: Site) {
        if let Err(g) = self.need(f, ChargeState::Live) {
            let x = self.var(k);
            let msg = format!(
                "{x} is {} here, and {what} reads or writes it",
                g.description()
            );
            self.fault(Code::ParkedAccess, site, msg);
        }
    }

    fn keep_borrow(&mut self, f: F, from: usize, to: usize, site: Site) {
        if from != to {
            self.record(from, Access::Write);
            self.record(to, Access::Write);
            if self.known(f) == F::Is(ChargeState::Borrowed) {
                let x = self.var(from);
                let y = self.var(to);
                self.fault(
                    Code::BorrowMutation,
                    site,
                    format!("shared borrow {x} moves into {y}"),
                );
            }
        }
        if let F::Start(origin) = f
            && origin != to
        {
            self.record(origin, Access::Write);
            self.record(to, Access::Write);
        }
    }

    fn mutation(&mut self, f: F, k: usize, what: &str, site: Site) -> bool {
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
        debug_assert!(self.record == Record::None || self.proc.is_none());
        let n_vars = self.needs.len();
        let mut cur_flags = (self.record != Record::None).then(|| self.current_flags(n_vars));
        let mut states = match self.record {
            Record::None => None,
            Record::Full => {
                let mut v = Vec::with_capacity(block.body.len() + 1);
                v.push(cur_flags.as_ref().unwrap().clone());
                Some(v)
            }
            Record::Barriers => Some(vec![cur_flags.as_ref().unwrap().clone()]),
        };
        let n = block.body.len();
        for i in 0..n {
            let k = match self.dir {
                Dir::Forward => i,
                Dir::Backward => n - 1 - i,
            };
            let ins = &block.body[k];
            self.instr(Oriented::of(ins, self.dir), Site::Instr(b, k));
            if let Some(cf) = &mut cur_flags {
                match ins {
                    Instr::Flag { dst, .. } => {
                        if let Some(&(f, slot)) = self.env.get(dst) {
                            cf[slot] = match self.known(f) {
                                F::Is(g) => g.flag(),
                                _ => None,
                            };
                        }
                    }
                    Instr::Call { results, .. } => {
                        for (slot, v) in results.iter().enumerate() {
                            cf[slot] = self.env.get(v).and_then(|&(f, _)| match self.known(f) {
                                F::Is(g) => g.flag(),
                                _ => None,
                            });
                        }
                    }
                    Instr::Update { .. } | Instr::Swap { .. } | Instr::Mem { .. } => {}
                }
                if let Some(st) = &mut states
                    && (self.record == Record::Full
                        || matches!(ins, Instr::Flag { .. } | Instr::Call { .. }))
                {
                    st.push(cf.clone());
                }
            }
        }
        if let (Some(trace), Some(mut st)) = (&mut self.trace, states) {
            if self.record == Record::Barriers
                && let Some(cf) = cur_flags
            {
                st.push(cf);
            }
            trace[b] = Some(st);
        }
        let site = self.site(b, false);
        if let Link::Fork(f) = tail {
            let what = self.cond_name(f.region, site);
            self.reads(&f.cond, what, site);
        }
        let out: Vec<F> = tail
            .values()
            .iter()
            .enumerate()
            .map(|(to, v)| {
                let (f, from) = self.take(*v);
                self.keep_borrow(f, from, to, site);
                f
            })
            .collect();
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

    /// `main` ends with every variable live.
    fn end_live(&mut self, end: &[F]) {
        let parked: Vec<String> = end
            .iter()
            .enumerate()
            .filter(|(_, f)| !matches!(self.known(**f), F::Is(ChargeState::Live) | F::Lost))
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
        F::Is(g) => g.description().to_string(),
        F::Start(k) => format!("as at the start for variable {k}"),
        F::Lost => "lost".to_string(),
    }
}
