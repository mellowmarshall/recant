use recant_mir::ir::{Block, Instr, Link, Module, Proc, Value};
use std::sync::Arc;

fn calls(p: &Proc, pending: &mut Vec<usize>) {
    pending.extend(p.blocks.iter().flat_map(|b| &b.body).filter_map(|i| {
        if let Instr::Call { proc, .. } = i {
            Some(*proc)
        } else {
            None
        }
    }));
}

pub(super) fn prune_pair(a: &mut Module, b: &mut Module) {
    let mut reached = vec![false; a.procs.len()];
    let mut pending = Vec::new();
    calls(&a.main, &mut pending);
    calls(&b.main, &mut pending);
    while let Some(i) = pending.pop() {
        if let Some(seen) = reached.get_mut(i) {
            if *seen {
                continue;
            }
            *seen = true;
            calls(&a.procs[i], &mut pending);
        }
    }
    let values: Vec<Value> = (0..a.vars.len()).map(|i| Value(i as u32)).collect();
    let identity = Arc::new(Block {
        head: Link::Ends(values.as_slice().into()),
        body: Vec::new(),
        tail: Link::Ends(values.into()),
    });
    for (i, used) in reached.into_iter().enumerate() {
        if !used {
            a.procs[i].blocks = vec![Arc::clone(&identity)];
            b.procs[i].blocks = vec![Arc::clone(&identity)];
        }
    }
}
