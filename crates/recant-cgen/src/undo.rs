#![doc = "Undo pairs: a step and, later in the same region, its own inverse, where the nodes between them leave the step's reads and writes, in variables and in data memory, as the step left them. The inverse then puts back exactly the words the step changed, so the native code saves those words and memory ranges before the step and restores them at the inverse instead of running it. A step is an update of one variable by more than a literal 0, or a call of a procedure with no burn and no I/O that writes at most `MOST` variables, or `LOOP_MOST` when it loops, or `BULK_MOST` when that is no more than the instructions one call of it runs at least (`work`), and a known memory range of at most `MEM_MOST` words. More than `MOST` saved variables are copied in runs into a static buffer, since a function with pairs is not recursive. The nodes between must not write memory that the step touches. When they may write variables that a looping step reads or writes, at most `MOST` of them, the pair is checked: the native code saves those variables after the step too, and at the inverse restores only when they are as the step left them, else runs the inverse. A complete pair between them counts only the writes of its own between nodes, since it restores the rest; a checked one counts its step's writes too."]

use crate::expr::c;
use crate::footprint::Facts;
use crate::memory::{Touch, Words, touch};
use crate::shape::Node;
use crate::stmt::Body;
use crate::vars::Vars;
use recant_mir::invert;
use recant_mir::ir::{Dir, Expr, Instr, UpdateOp};
use std::collections::BTreeSet;

const MOST: usize = 32;
const LOOP_MOST: usize = 512;
const BULK_MOST: usize = 4096;
const MEM_MOST: u64 = 4096;

#[derive(PartialEq, Eq)]
enum Key {
    Call(Dir, usize),
    Update(usize, UpdateOp, String),
}

impl Key {
    fn inverse(&self) -> Key {
        match self {
            Key::Call(dir, p) => Key::Call(dir.flip(), *p),
            Key::Update(var, op, e) => Key::Update(*var, invert::op(*op), e.clone()),
        }
    }
}

struct Step {
    key: Key,
    reads: BTreeSet<usize>,
    writes: BTreeSet<usize>,
    mem: Touch,
    loops: bool,
}

#[doc = "A pair: the step at `at`, its inverse at `end`, the variables and memory ranges the step writes, which `end` restores, and the variables `check` that `end` compares with their values after the step."]
pub(crate) struct Undo {
    pub(crate) at: usize,
    pub(crate) end: usize,
    pub(crate) vars: Vec<usize>,
    pub(crate) mem: Vec<(u64, u64)>,
    pub(crate) check: Vec<usize>,
}

fn call(facts: &Facts, dir: Dir, proc: usize) -> Option<Step> {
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
    (!f.io && fits && words <= MEM_MOST && inside).then(|| Step {
        key: Key::Call(dir, proc),
        reads: f.reads.clone(),
        writes: f.writes.clone(),
        mem: f.mem.clone(),
        loops: f.loops,
    })
}

fn step(facts: &Facts, vars: &Vars, n: &Node<'_>) -> Result<Option<Step>, String> {
    Ok(match n {
        Node::Instr(Instr::Call { dir, proc, .. }) => call(facts, *dir, *proc),
        Node::Instr(Instr::Update {
            e: Expr::Lit(0), ..
        }) => None,
        Node::Instr(Instr::Update { op, src, e, .. }) => {
            let var = vars.get(*src)?;
            let mut reads = BTreeSet::new();
            let mut bad = None;
            e.each_value(&mut |v| match vars.get(v) {
                Ok(k) => {
                    reads.insert(k);
                }
                Err(why) => bad = Some(why),
            });
            if let Some(why) = bad {
                return Err(why);
            }
            Some(Step {
                key: Key::Update(var, *op, c(e, vars)?),
                reads,
                writes: BTreeSet::from([var]),
                mem: Touch::nothing(),
                loops: false,
            })
        }
        _ => None,
    })
}

#[doc = "The undo pairs of the region `ns`, no node in two of them."]
pub(crate) fn pairs(facts: &Facts, vars: &Vars, ns: &[Node<'_>]) -> Result<Vec<Undo>, String> {
    let steps = ns
        .iter()
        .map(|n| step(facts, vars, n))
        .collect::<Result<Vec<_>, String>>()?;
    let mut spans: Vec<Option<(usize, BTreeSet<usize>, Words)>> = vec![None; ns.len()];
    let mut out = Vec::new();
    for (i, s) in steps.iter().enumerate().rev() {
        let Some(s) = s else {
            continue;
        };
        let want = s.key.inverse();
        let mut between = BTreeSet::new();
        let mut mem = Touch::nothing();
        let mut j = i + 1;
        while j < ns.len() {
            if let Some((end, writes, words)) = &spans[j] {
                between.extend(writes);
                mem.writes.add(words);
                j = end + 1;
                continue;
            }
            if steps[j].as_ref().is_some_and(|t| t.key == want) {
                let check: Vec<usize> = between
                    .iter()
                    .copied()
                    .filter(|w| s.reads.contains(w) || s.writes.contains(w))
                    .collect();
                let kept = mem.writes.disjoint(&s.mem.reads);
                if kept && (check.is_empty() || (s.loops && check.len() <= MOST)) {
                    let mut words = mem.writes;
                    if !check.is_empty() {
                        between.extend(&s.writes);
                        words.add(&s.mem.writes);
                    }
                    out.push(Undo {
                        at: i,
                        end: j,
                        vars: s.writes.iter().copied().collect(),
                        mem: s.mem.writes.ranges().unwrap_or_default().to_vec(),
                        check,
                    });
                    spans[i] = Some((j, between, words));
                }
                break;
            }
            facts.writes_of(vars, &ns[j], &mut between);
            touch(Some(facts), vars, ns, j, &mut mem);
            j += 1;
        }
    }
    Ok(out)
}

#[doc = "The runs of consecutive variables in the ascending `vars`: the slot of each run's first word, its first variable and its length."]
fn runs(vars: &[usize]) -> Vec<(usize, usize, usize)> {
    let mut out: Vec<(usize, usize, usize)> = Vec::new();
    for (slot, &var) in vars.iter().enumerate() {
        match out.last_mut() {
            Some((_, lo, len)) if *lo + *len == var => *len += 1,
            _ => out.push((slot, var, 1)),
        }
    }
    out
}

impl Body<'_> {
    #[doc = "Save what the pair `u` restores, run its step `n`, and save the words its inverse checks; the name of the saved words."]
    pub(crate) fn save(&mut self, u: &Undo, n: &Node<'_>) -> Result<String, String> {
        let snap = self.snapshot(u);
        self.node(n)?;
        if !u.check.is_empty() {
            let words: Vec<String> = u.check.iter().map(|v| format!("v[{v}]")).collect();
            self.line(&format!(
                "const uint32_t {snap}c[{}] = {{ {} }};",
                u.check.len(),
                words.join(", ")
            ));
        }
        Ok(snap)
    }

    #[doc = "Save what the pair `u` restores, before its step; the name of the saved words."]
    pub(crate) fn snapshot(&mut self, u: &Undo) -> String {
        let snap = format!("rc_s{}", self.fresh);
        self.fresh += 1;
        if u.vars.len() > MOST {
            self.line(&format!("static uint32_t {snap}[{}];", u.vars.len()));
            for (at, lo, len) in runs(&u.vars) {
                self.line(&format!(
                    "memcpy({snap} + {at}, v + {lo}, (size_t){len} * sizeof *v);"
                ));
            }
        } else if !u.vars.is_empty() {
            let words: Vec<String> = u.vars.iter().map(|v| format!("v[{v}]")).collect();
            self.line(&format!(
                "const uint32_t {snap}[{}] = {{ {} }};",
                u.vars.len(),
                words.join(", ")
            ));
        }
        let total: u64 = u.mem.iter().map(|(lo, hi)| hi - lo).sum();
        if total > 0 {
            self.line(&format!("static uint32_t {snap}m[{total}];"));
            let mut at = 0;
            for (lo, hi) in &u.mem {
                self.line(&format!(
                    "memcpy({snap}m + {at}, rc_m + {lo}, (size_t){} * sizeof *rc_m);",
                    hi - lo
                ));
                at += hi - lo;
            }
        }
        snap
    }

    #[doc = "The inverse `n` of the pair `u`: put back the words saved in `snap`, when the checked words are as the step left them, else run `n`."]
    pub(crate) fn restore(&mut self, snap: &str, u: &Undo, n: &Node<'_>) -> Result<(), String> {
        let checked = !u.check.is_empty();
        if checked {
            let same: Vec<String> = u
                .check
                .iter()
                .enumerate()
                .map(|(k, v)| format!("v[{v}] == {snap}c[{k}]"))
                .collect();
            self.line(&format!("if ({}) {{", same.join(" && ")));
            self.depth += 1;
        }
        if u.vars.len() > MOST {
            for (at, lo, len) in runs(&u.vars) {
                self.line(&format!(
                    "memcpy(v + {lo}, {snap} + {at}, (size_t){len} * sizeof *v);"
                ));
            }
        } else {
            for (slot, var) in u.vars.iter().enumerate() {
                self.line(&format!("v[{var}] = {snap}[{slot}];"));
            }
        }
        let mut at = 0;
        for (lo, hi) in &u.mem {
            self.line(&format!(
                "memcpy(rc_m + {lo}, {snap}m + {at}, (size_t){} * sizeof *rc_m);",
                hi - lo
            ));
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
