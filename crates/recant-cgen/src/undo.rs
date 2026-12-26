#![doc = "Undo pairs: a step and, later in the same region, its own inverse, where the nodes between them leave the step's reads and writes, in variables and in data memory, as the step left them. Supports calls, single-word updates, same-order fused 64-bit XOR pairs, and memory XOR reads."]

use crate::footprint::Facts;
use crate::memory::{Touch, Words, touch};
use crate::shape::Node;
use crate::undo_scan::{Candidates, KeyRef, step};
use crate::vars::Vars;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};

pub(crate) const MOST: usize = 32;

#[doc = "A pair: the step at `at` (length `at_len`), its inverse at `end` (length `end_len`), the variables and memory ranges the step writes, which `end` restores, and the variables `check` that `end` compares with their values after the step."]
pub(crate) struct Undo {
    pub(crate) at: usize,
    pub(crate) at_len: usize,
    pub(crate) end: usize,
    pub(crate) end_len: usize,
    pub(crate) vars: Vec<usize>,
    pub(crate) mem: Vec<(u64, u64)>,
    pub(crate) check: Vec<usize>,
    pub(crate) opt_id: bool,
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
    let Some(mut cand) = Candidates::of(vars, ns)? else {
        return Ok(Vec::new());
    };
    let steps = (0..ns.len())
        .map(|k| step(facts, vars, &mut cand, ns, k))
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
        let mut j = i + s.len;
        let mut matched = false;
        while j < ns.len() {
            if let Some((end, writes, words)) = &spans[j] {
                between.extend(writes);
                mem.writes.add(words);
                j = end + 1;
                continue;
            }
            if let Some(t) = &steps[j]
                && t.key.as_ref() == want
            {
                let check: Vec<usize> = between.iter().copied().filter(|&w| s.touches(w)).collect();
                let kept = s.mem_kept(&mem.writes);
                if kept && (check.is_empty() || (s.loops() && check.len() <= MOST)) {
                    let mut words = mem.writes;
                    if !check.is_empty() {
                        s.add_writes(&mut between, &mut words);
                    }
                    let span_end = j + t.len - 1;
                    out.push(Undo {
                        at: i,
                        at_len: s.len,
                        end: j,
                        end_len: t.len,
                        vars: s.vars(),
                        mem: s.mem(),
                        check,
                        opt_id: s.opt_id(),
                    });
                    let mut k = i + s.len;
                    while k <= span_end {
                        if let Some((end, _, _)) = &spans[k] {
                            k = end + 1;
                            continue;
                        }
                        if let Some(st) = &steps[k] {
                            dec(&mut available, st.key.as_ref());
                        }
                        k += 1;
                    }
                    spans[i] = Some((span_end, between, words));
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
