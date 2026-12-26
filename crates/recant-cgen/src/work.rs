#![doc = "A lower bound of the instructions one call of each procedure runs: the instructions of its body outside `if` and loop regions, and for each call among them the callee's bound. A procedure that a call reaches again while its bound is open counts 0 there."]

use crate::shape::Node;
use recant_mir::ir::Instr;

pub(crate) fn straight(nodes: &[Node<'_>]) -> (u64, Vec<usize>) {
    let mut count = 0;
    let mut calls = Vec::new();
    for n in nodes {
        if let Node::Instr(i) = n {
            count += 1;
            if let Instr::Call { proc, .. } = i {
                calls.push(*proc);
            }
        }
    }
    (count, calls)
}

fn bound(i: usize, own: &[(u64, Vec<usize>)], done: &mut [Option<u64>], open: &mut [bool]) -> u64 {
    if let Some(w) = done[i] {
        return w;
    }
    if open[i] {
        return 0;
    }
    open[i] = true;
    let (count, calls) = &own[i];
    let mut w = *count;
    for &c in calls.iter().filter(|&&c| c < own.len()) {
        w = w.saturating_add(bound(c, own, done, open));
    }
    open[i] = false;
    done[i] = Some(w);
    w
}

#[doc = "The bound of each procedure from its straight-line instruction count and direct calls."]
pub(crate) fn from_straight(own: &[(u64, Vec<usize>)]) -> Vec<u64> {
    let mut done = vec![None; own.len()];
    let mut open = vec![false; own.len()];
    (0..own.len())
        .map(|i| bound(i, own, &mut done, &mut open))
        .collect()
}
