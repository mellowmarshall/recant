use super::writes::{
    ArgTransfer, CallEdge, DirectTarget, ProcSummary, ProcWrites, SymId, SymInterner, WriteTable,
    classify_direct,
};
use crate::params::RawProc;
use crate::structs::StructLayout;
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
struct EdgeScratch {
    globals: Vec<SymId>,
    params: Vec<(usize, Option<SymId>)>,
    buf: String,
}

impl EdgeScratch {
    fn flush_into(&mut self, dst: &mut ProcWrites) -> bool {
        let mut changed = false;
        for g in self.globals.drain(..) {
            changed |= dst.globals.insert(g);
        }
        for pf in self.params.drain(..) {
            changed |= dst.param_fields.insert(pf);
        }
        changed
    }
}

fn apply_edge(
    edge: &CallEdge,
    callee: &ProcWrites,
    caller_pmap: &HashMap<String, usize>,
    structs: &StructLayout,
    interner: &mut SymInterner,
    scratch: &mut EdgeScratch,
) {
    scratch.globals.extend(callee.globals.iter().copied());
    if edge.transfers.is_empty() || callee.param_fields.is_empty() {
        return;
    }
    for &(k, field_opt) in &callee.param_fields {
        let start = edge.transfers.partition_point(|t| t.callee_param() < k);
        for &transfer in &edge.transfers[start..] {
            if transfer.callee_param() != k {
                break;
            }
            match (transfer, field_opt) {
                (ArgTransfer::Scalar { target, .. }, None) => match target {
                    DirectTarget::Global(sym) => scratch.globals.push(sym),
                    DirectTarget::Param(pk, pf) => scratch.params.push((pk, pf)),
                },
                (ArgTransfer::Instance { key, .. }, Some(field_id)) => {
                    let slot = structs
                        .instances
                        .get(interner.resolve(key))
                        .and_then(|inst| inst.scalars.get(interner.resolve(field_id)));
                    if let Some(slot) = slot {
                        match classify_direct(slot, caller_pmap, interner) {
                            DirectTarget::Global(sym) => scratch.globals.push(sym),
                            DirectTarget::Param(pk, pf) => scratch.params.push((pk, pf)),
                        }
                    }
                }
                (ArgTransfer::ParamDirect { caller, .. }, Some(field_id)) => {
                    scratch.params.push((caller, Some(field_id)));
                }
                (ArgTransfer::ParamPrefixed { caller, pre, .. }, Some(field_id)) => {
                    scratch.buf.clear();
                    scratch.buf.push_str(interner.resolve(pre));
                    scratch.buf.push('.');
                    scratch.buf.push_str(interner.resolve(field_id));
                    let sym = interner.intern(&scratch.buf);
                    scratch.params.push((caller, Some(sym)));
                }
                (ArgTransfer::LocalStruct { base, .. }, Some(field_id)) => {
                    scratch.buf.clear();
                    scratch.buf.push_str(interner.resolve(base));
                    scratch.buf.push('.');
                    scratch.buf.push_str(interner.resolve(field_id));
                    let sym = interner.intern(&scratch.buf);
                    scratch.globals.push(sym);
                }
                _ => {}
            }
        }
    }
}

fn tarjan_sccs(n: usize, edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut index = 0u32;
    let mut indices = vec![u32::MAX; n];
    let mut lowlink = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack = Vec::new();
    let mut call_stack: Vec<(usize, usize)> = Vec::new();
    let mut sccs = Vec::new();

    for start in 0..n {
        if indices[start] != u32::MAX {
            continue;
        }
        indices[start] = index;
        lowlink[start] = index;
        index += 1;
        tarjan_stack.push(start);
        on_stack[start] = true;
        call_stack.push((start, 0));

        while let Some(&(v, next_edge)) = call_stack.last() {
            if next_edge < edges[v].len() {
                let w = edges[v][next_edge];
                if let Some(top) = call_stack.last_mut() {
                    top.1 = next_edge + 1;
                }
                if indices[w] == u32::MAX {
                    indices[w] = index;
                    lowlink[w] = index;
                    index += 1;
                    tarjan_stack.push(w);
                    on_stack[w] = true;
                    call_stack.push((w, 0));
                } else if on_stack[w] {
                    lowlink[v] = lowlink[v].min(indices[w]);
                }
            } else {
                call_stack.pop();
                if let Some(&(parent, _)) = call_stack.last() {
                    lowlink[parent] = lowlink[parent].min(lowlink[v]);
                }
                if lowlink[v] == indices[v] {
                    let mut comp = Vec::new();
                    while let Some(w) = tarjan_stack.pop() {
                        on_stack[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    sccs.push(comp);
                }
            }
        }
    }
    sccs
}

impl WriteTable {
    pub(super) fn build(procs: &[RawProc], structs: &StructLayout) -> Self {
        let (mut table, summaries) = Self::extract(procs, structs);
        propagate(
            &summaries,
            &table.param_maps,
            structs,
            &mut table.interner,
            &mut table.writes,
        );
        table
    }
}

fn propagate(
    summaries: &[ProcSummary],
    param_maps: &[HashMap<String, usize>],
    structs: &StructLayout,
    interner: &mut SymInterner,
    writes: &mut [ProcWrites],
) {
    let n = summaries.len();
    let graph: Vec<Vec<usize>> = summaries
        .iter()
        .map(|s| s.edges.iter().map(|e| e.dst).collect())
        .collect();
    let sccs = tarjan_sccs(n, &graph);
    let mut in_comp = vec![false; n];
    let mut in_queue = vec![false; n];
    let mut intra_callers: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut queue = VecDeque::new();
    let mut scratch = EdgeScratch::default();

    for comp in sccs {
        for &u in &comp {
            in_comp[u] = true;
        }
        for &u in &comp {
            for edge in &summaries[u].edges {
                if !in_comp[edge.dst] {
                    apply_edge(
                        edge,
                        &writes[edge.dst],
                        &param_maps[u],
                        structs,
                        interner,
                        &mut scratch,
                    );
                }
            }
            scratch.flush_into(&mut writes[u]);
        }
        let cyclic = comp.len() > 1 || summaries[comp[0]].edges.iter().any(|e| e.dst == comp[0]);
        if cyclic {
            for &u in &comp {
                let mut has_intra = false;
                for edge in &summaries[u].edges {
                    if in_comp[edge.dst] {
                        intra_callers[edge.dst].push(u);
                        has_intra = true;
                    }
                }
                if has_intra {
                    in_queue[u] = true;
                    queue.push_back(u);
                }
            }
            while let Some(u) = queue.pop_front() {
                in_queue[u] = false;
                for edge in &summaries[u].edges {
                    if in_comp[edge.dst] {
                        apply_edge(
                            edge,
                            &writes[edge.dst],
                            &param_maps[u],
                            structs,
                            interner,
                            &mut scratch,
                        );
                    }
                }
                if scratch.flush_into(&mut writes[u]) {
                    for &caller in &intra_callers[u] {
                        if !in_queue[caller] {
                            in_queue[caller] = true;
                            queue.push_back(caller);
                        }
                    }
                }
            }
            for &u in &comp {
                intra_callers[u].clear();
            }
        }
        for &u in &comp {
            in_comp[u] = false;
        }
    }
}
