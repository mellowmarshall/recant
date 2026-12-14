#![doc = "Undo pairs: a step and, later in the same region, its own inverse, where the nodes between them leave the step's reads and writes as the step left them. The inverse then puts back exactly the words the step changed, so the native code saves those words before the step and restores them at the inverse instead of running it. A step is a call of a pure procedure that writes at most `MOST` variables, or an update of one variable. A complete pair between them counts only the writes of its own between nodes, since it restores the rest."]

use crate::expr::c;
use crate::footprint::Facts;
use crate::shape::Node;
use crate::vars::Vars;
use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, UpdateOp};
use std::collections::BTreeSet;

const MOST: usize = 32;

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
}

#[doc = "A pair: the step at `at`, its inverse at `end`, and the variables the step writes, which `end` restores."]
pub(crate) struct Undo {
    pub(crate) at: usize,
    pub(crate) end: usize,
    pub(crate) vars: Vec<usize>,
}

fn step(facts: &Facts, vars: &Vars, n: &Node<'_>) -> Result<Option<Step>, String> {
    Ok(match n {
        Node::Instr(Instr::Call { dir, proc, .. }) => {
            let f = facts.get(*proc);
            (f.pure && f.writes.len() <= MOST).then(|| Step {
                key: Key::Call(*dir, *proc),
                reads: f.reads.clone(),
                writes: f.writes.clone(),
            })
        }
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
    let mut spans: Vec<Option<(usize, BTreeSet<usize>)>> = vec![None; ns.len()];
    let mut out = Vec::new();
    for (i, s) in steps.iter().enumerate().rev() {
        let Some(s) = s else {
            continue;
        };
        let want = s.key.inverse();
        let mut between = BTreeSet::new();
        let mut j = i + 1;
        while j < ns.len() {
            if let Some((end, writes)) = &spans[j] {
                between.extend(writes);
                j = end + 1;
                continue;
            }
            if steps[j].as_ref().is_some_and(|t| t.key == want) {
                if between.is_disjoint(&s.reads) && between.is_disjoint(&s.writes) {
                    out.push(Undo {
                        at: i,
                        end: j,
                        vars: s.writes.iter().copied().collect(),
                    });
                    spans[i] = Some((j, between));
                }
                break;
            }
            facts.writes_of(vars, &ns[j], &mut between);
            j += 1;
        }
    }
    Ok(out)
}
