#![doc = "Undo pairs: a step and, later in the same region, its own inverse, where the nodes between them leave the step's reads and writes, in variables and in data memory, as the step left them. The inverse then puts back exactly the words the step changed, so the native code saves those words and memory ranges before the step and restores them at the inverse instead of running it. A step is an update of one variable by more than a literal 0, or a call of a procedure with no burn and no I/O that writes at most `MOST` variables, or `LOOP_MOST` when it loops, or `BULK_MOST` when that is no more than the instructions one call of it runs at least (`work`), and a known memory range of at most `MEM_MOST` words. More than `MOST` saved variables are copied in runs into a static buffer, since a function with pairs is not recursive. The nodes between must not write memory that the step touches. When they may write variables that a looping step reads or writes, at most `MOST` of them, the pair is checked: the native code saves those variables after the step too, and at the inverse restores only when they are as the step left them, else runs the inverse. A complete pair between them counts only the writes of its own between nodes, since it restores the rest; a checked one counts its step's writes too."]

use crate::expr::c;
use crate::footprint::{Facts, Footprint};
use crate::memory::{Touch, Words, touch};
use crate::shape::Node;
use crate::stmt::Body;
use crate::vars::Vars;
use recant_mir::invert;
use recant_mir::ir::{Dir, Expr, Instr, UpdateOp};
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

const MOST: usize = 32;
const LOOP_MOST: usize = 512;
const BULK_MOST: usize = 4096;
const MEM_MOST: u64 = 4096;

const CALL_FWD: u8 = 1;
const CALL_BWD: u8 = 2;
const CALL_BOTH: u8 = CALL_FWD | CALL_BWD;
const UPD_ADD: u8 = 1;
const UPD_SUB: u8 = 2;
const UPD_ADD_SUB: u8 = UPD_ADD | UPD_SUB;
const UPD_ROTL: u8 = 4;
const UPD_ROTR: u8 = 8;
const UPD_ROT: u8 = UPD_ROTL | UPD_ROTR;
const UPD_XOR1: u8 = 16;
const UPD_XOR2: u8 = 32;

enum Key {
    Call(Dir, usize),
    Update(usize, UpdateOp, String),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum KeyRef<'a> {
    Call(Dir, usize),
    Update(usize, UpdateOp, &'a str),
}

impl Key {
    fn as_ref(&self) -> KeyRef<'_> {
        match self {
            Key::Call(dir, p) => KeyRef::Call(*dir, *p),
            Key::Update(var, op, e) => KeyRef::Update(*var, *op, e.as_str()),
        }
    }

    fn inverse_ref(&self) -> KeyRef<'_> {
        match self {
            Key::Call(dir, p) => KeyRef::Call(dir.flip(), *p),
            Key::Update(var, op, e) => KeyRef::Update(*var, invert::op(*op), e.as_str()),
        }
    }
}

enum StepKind<'f> {
    Call(&'f Footprint),
    Update { var: usize, reads: Vec<usize> },
}

struct Step<'f> {
    key: Key,
    kind: StepKind<'f>,
}

impl Step<'_> {
    fn touches(&self, w: usize) -> bool {
        match &self.kind {
            StepKind::Call(f) => f.reads.contains(&w) || f.writes.contains(&w),
            StepKind::Update { var, reads } => w == *var || reads.binary_search(&w).is_ok(),
        }
    }

    fn mem_kept(&self, written: &Words) -> bool {
        match &self.kind {
            StepKind::Call(f) => written.disjoint(&f.mem.reads),
            StepKind::Update { .. } => true,
        }
    }

    fn loops(&self) -> bool {
        match &self.kind {
            StepKind::Call(f) => f.loops,
            StepKind::Update { .. } => false,
        }
    }

    fn add_writes(&self, between: &mut BTreeSet<usize>, words: &mut Words) {
        match &self.kind {
            StepKind::Call(f) => {
                between.extend(&f.writes);
                words.add(&f.mem.writes);
            }
            StepKind::Update { var, .. } => {
                between.insert(*var);
            }
        }
    }

    fn vars(&self) -> Vec<usize> {
        match &self.kind {
            StepKind::Call(f) => f.writes.iter().copied().collect(),
            StepKind::Update { var, .. } => vec![*var],
        }
    }

    fn mem(&self) -> Vec<(u64, u64)> {
        match &self.kind {
            StepKind::Call(f) => f.mem.writes.ranges().unwrap_or_default().to_vec(),
            StepKind::Update { .. } => Vec::new(),
        }
    }
}

#[doc = "A pair: the step at `at`, its inverse at `end`, the variables and memory ranges the step writes, which `end` restores, and the variables `check` that `end` compares with their values after the step."]
pub(crate) struct Undo {
    pub(crate) at: usize,
    pub(crate) end: usize,
    pub(crate) vars: Vec<usize>,
    pub(crate) mem: Vec<(u64, u64)>,
    pub(crate) check: Vec<usize>,
}

struct Candidates {
    calls: HashMap<usize, u8>,
    updates: HashMap<usize, u8>,
}

fn has_update_pair(mask: u8, op: UpdateOp) -> bool {
    match op {
        UpdateOp::Add | UpdateOp::Sub => (mask & UPD_ADD_SUB) == UPD_ADD_SUB,
        UpdateOp::Rotl | UpdateOp::Rotr => (mask & UPD_ROT) == UPD_ROT,
        UpdateOp::Xor => (mask & UPD_XOR2) != 0,
    }
}

impl Candidates {
    fn of(vars: &Vars, ns: &[Node<'_>]) -> Result<Option<Candidates>, String> {
        let mut calls: HashMap<usize, u8> = HashMap::new();
        let mut updates: HashMap<usize, u8> = HashMap::new();
        let mut any = false;
        for n in ns {
            match n {
                Node::Instr(Instr::Call { dir, proc, .. }) => {
                    let bit = match dir {
                        Dir::Forward => CALL_FWD,
                        Dir::Backward => CALL_BWD,
                    };
                    let entry = calls.entry(*proc).or_insert(0);
                    *entry |= bit;
                    if *entry == CALL_BOTH {
                        any = true;
                    }
                }
                Node::Instr(Instr::Update {
                    e: Expr::Lit(0), ..
                }) => {}
                Node::Instr(Instr::Update { op, src, .. }) => {
                    let var = vars.get(*src)?;
                    let entry = updates.entry(var).or_insert(0);
                    match op {
                        UpdateOp::Add => *entry |= UPD_ADD,
                        UpdateOp::Sub => *entry |= UPD_SUB,
                        UpdateOp::Rotl => *entry |= UPD_ROTL,
                        UpdateOp::Rotr => *entry |= UPD_ROTR,
                        UpdateOp::Xor => {
                            if (*entry & UPD_XOR1) != 0 {
                                *entry |= UPD_XOR2;
                            } else {
                                *entry |= UPD_XOR1;
                            }
                        }
                    }
                    if has_update_pair(*entry, *op) {
                        any = true;
                    }
                }
                _ => {}
            }
        }
        Ok(any.then_some(Candidates { calls, updates }))
    }

    fn has_call(&self, proc: usize) -> bool {
        self.calls.get(&proc).copied().unwrap_or(0) == CALL_BOTH
    }

    fn has_update(&self, var: usize, op: UpdateOp) -> bool {
        let mask = self.updates.get(&var).copied().unwrap_or(0);
        has_update_pair(mask, op)
    }
}

fn call(facts: &Facts, dir: Dir, proc: usize) -> Option<Step<'_>> {
    let f = facts.get(proc);
    let words = f.mem.writes.count()?;
    let inside = f
        .mem
        .writes
        .ranges()?
        .iter()
        .all(|&(_, hi)| hi <= facts.msize);
    let most = if f.loops { LOOP_MOST } else { MOST };
    let n = f.writes.len();
    let fits = n <= most || (n <= BULK_MOST && n as u64 <= facts.work[proc]);
    (!f.io && fits && words <= MEM_MOST && inside).then_some(Step {
        key: Key::Call(dir, proc),
        kind: StepKind::Call(f),
    })
}

fn step<'f>(
    facts: &'f Facts,
    vars: &Vars,
    cand: &Candidates,
    n: &Node<'_>,
) -> Result<Option<Step<'f>>, String> {
    Ok(match n {
        Node::Instr(Instr::Call { dir, proc, .. }) if cand.has_call(*proc) => {
            call(facts, *dir, *proc)
        }
        Node::Instr(Instr::Update {
            e: Expr::Lit(0), ..
        }) => None,
        Node::Instr(Instr::Update { op, src, e, .. }) => {
            let var = vars.get(*src)?;
            if !cand.has_update(var, *op) {
                return Ok(None);
            }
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
            Some(Step {
                key: Key::Update(var, *op, c(e, vars)?),
                kind: StepKind::Update { var, reads },
            })
        }
        _ => None,
    })
}

fn dec<'a>(available: &mut HashMap<KeyRef<'a>, usize>, key: KeyRef<'a>) {
    if let Entry::Occupied(mut e) = available.entry(key) {
        if *e.get() <= 1 {
            e.remove();
        } else {
            *e.get_mut() -= 1;
        }
    }
}

#[doc = "The undo pairs of the region `ns`, no node in two of them."]
pub(crate) fn pairs(facts: &Facts, vars: &Vars, ns: &[Node<'_>]) -> Result<Vec<Undo>, String> {
    if ns.len() < 2 {
        return Ok(Vec::new());
    }
    let Some(cand) = Candidates::of(vars, ns)? else {
        return Ok(Vec::new());
    };
    let steps = ns
        .iter()
        .map(|n| step(facts, vars, &cand, n))
        .collect::<Result<Vec<_>, String>>()?;
    let mut spans: Vec<Option<(usize, BTreeSet<usize>, Words)>> = vec![None; ns.len()];
    let mut available: HashMap<KeyRef<'_>, usize> = HashMap::new();
    let mut out = Vec::new();
    for (i, s) in steps.iter().enumerate().rev() {
        let Some(s) = s else {
            continue;
        };
        let want = s.key.inverse_ref();
        if !available.contains_key(&want) {
            *available.entry(s.key.as_ref()).or_insert(0) += 1;
            continue;
        }
        let mut between = BTreeSet::new();
        let mut mem = Touch::nothing();
        let mut j = i + 1;
        let mut matched = false;
        while j < ns.len() {
            if let Some((end, writes, words)) = &spans[j] {
                between.extend(writes);
                mem.writes.add(words);
                j = end + 1;
                continue;
            }
            if steps[j].as_ref().is_some_and(|t| t.key.as_ref() == want) {
                let check: Vec<usize> = between.iter().copied().filter(|&w| s.touches(w)).collect();
                let kept = s.mem_kept(&mem.writes);
                if kept && (check.is_empty() || (s.loops() && check.len() <= MOST)) {
                    let mut words = mem.writes;
                    if !check.is_empty() {
                        s.add_writes(&mut between, &mut words);
                    }
                    out.push(Undo {
                        at: i,
                        end: j,
                        vars: s.vars(),
                        mem: s.mem(),
                        check,
                    });
                    let mut k = i + 1;
                    while k <= j {
                        if let Some((end, _, _)) = &spans[k] {
                            k = end + 1;
                            continue;
                        }
                        if let Some(t) = &steps[k] {
                            dec(&mut available, t.key.as_ref());
                        }
                        k += 1;
                    }
                    spans[i] = Some((j, between, words));
                    matched = true;
                }
                break;
            }
            facts.writes_of(vars, &ns[j], &mut between);
            touch(Some(facts), vars, ns, j, &mut mem);
            j += 1;
        }
        if !matched {
            *available.entry(s.key.as_ref()).or_insert(0) += 1;
        }
    }
    Ok(out)
}

#[doc = "Call `f(slot, first_var, len)` for each run of consecutive variables in ascending `vars`."]
fn for_runs(vars: &[usize], mut f: impl FnMut(usize, usize, usize)) {
    let mut iter = vars.iter().enumerate();
    let Some((mut at, &first)) = iter.next() else {
        return;
    };
    let (mut lo, mut len) = (first, 1);
    for (slot, &var) in iter {
        if lo + len == var {
            len += 1;
        } else {
            f(at, lo, len);
            (at, lo, len) = (slot, var, 1);
        }
    }
    f(at, lo, len);
}

impl Body<'_, '_> {
    fn write_saved(&mut self, snap: usize, suffix: &str, vars: &[usize]) {
        self.indent();
        let _ = write!(
            self.text,
            "const uint32_t rc_s{snap}{suffix}[{}] = {{ ",
            vars.len()
        );
        for (i, v) in vars.iter().enumerate() {
            if i > 0 {
                self.text.push_str(", ");
            }
            let _ = write!(self.text, "v[{v}]");
        }
        self.text.push_str(" };\n");
    }

    #[doc = "Save what the pair `u` restores, run its step `n`, and save the words its inverse checks; the id of the saved words."]
    pub(crate) fn save(&mut self, u: &Undo, n: &Node<'_>) -> Result<usize, String> {
        let snap = self.snapshot(u);
        self.node(n)?;
        if !u.check.is_empty() {
            self.write_saved(snap, "c", &u.check);
        }
        Ok(snap)
    }

    #[doc = "Save what the pair `u` restores, before its step; the id of the saved words."]
    pub(crate) fn snapshot(&mut self, u: &Undo) -> usize {
        let snap = self.fresh;
        self.fresh += 1;
        if u.vars.len() > MOST {
            let len = u.vars.len();
            self.indent();
            let _ = writeln!(self.text, "static uint32_t rc_s{snap}[{len}];");
            for_runs(&u.vars, |at, lo, run_len| {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "memcpy(rc_s{snap} + {at}, v + {lo}, (size_t){run_len} * sizeof *v);"
                );
            });
        } else if !u.vars.is_empty() {
            self.write_saved(snap, "", &u.vars);
        }
        let total: u64 = u.mem.iter().map(|(lo, hi)| hi - lo).sum();
        if total > 0 {
            self.indent();
            let out = &mut self.text;
            let _ = writeln!(out, "static uint32_t rc_s{snap}m[{total}];");
            let mut at = 0;
            for (lo, hi) in &u.mem {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "memcpy(rc_s{snap}m + {at}, rc_m + {lo}, (size_t){} * sizeof *rc_m);",
                    hi - lo
                );
                at += hi - lo;
            }
        }
        snap
    }

    #[doc = "The inverse `n` of the pair `u`: put back the words saved in `snap`, when the checked words are as the step left them, else run `n`."]
    pub(crate) fn restore(&mut self, snap: usize, u: &Undo, n: &Node<'_>) -> Result<(), String> {
        let checked = !u.check.is_empty();
        if checked {
            self.indent();
            self.text.push_str("if (");
            for (k, v) in u.check.iter().enumerate() {
                if k > 0 {
                    self.text.push_str(" && ");
                }
                let _ = write!(self.text, "v[{v}] == rc_s{snap}c[{k}]");
            }
            self.text.push_str(") {\n");
            self.depth += 1;
        }
        if u.vars.len() > MOST {
            for_runs(&u.vars, |at, lo, run_len| {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "memcpy(v + {lo}, rc_s{snap} + {at}, (size_t){run_len} * sizeof *v);"
                );
            });
        } else {
            for (slot, var) in u.vars.iter().enumerate() {
                self.indent();
                let _ = writeln!(self.text, "v[{var}] = rc_s{snap}[{slot}];");
            }
        }
        let mut at = 0;
        for (lo, hi) in &u.mem {
            self.indent();
            let _ = writeln!(
                self.text,
                "memcpy(rc_m + {lo}, rc_s{snap}m + {at}, (size_t){} * sizeof *rc_m);",
                hi - lo
            );
            at += hi - lo;
        }
        if checked {
            self.depth -= 1;
            self.line("} else {");
            self.depth += 1;
            self.node(n)?;
            self.depth -= 1;
            self.line("}");
        }
        Ok(())
    }
}
