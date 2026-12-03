//! Static call-graph analysis for parameterized procedures ([`crate::params`]):
//! direct call edges, transitive global variable/array/struct-field
//! reachability (for L2 strict disjoint aliasing), and transitive
//! parameter-write flow (for `for` loop index protection).

use crate::arrays::ArrayAccessKind;
use crate::ast::{Expr, ExprKind, Name, StmtKind};
use crate::check::MAIN;
use crate::params::{RawProc, RawStmt, VarKind};
use crate::structs::StructLayout;
use std::collections::{HashMap, HashSet};

/// Transitive call-graph facts over a program's procedures.
pub(crate) struct CallGraph<'a> {
    /// Directed call edges `u -> v` (for known callees).
    edges: Vec<Vec<usize>>,
    /// Declared globals, arrays, and lowered struct fields referenced directly
    /// or transitively by each procedure.
    pub(crate) reachable_globals: Vec<HashSet<&'a str>>,
    /// For each proc `i` and parameter `k`, whether `i` writes param `k`.
    pub(crate) writes_param: Vec<Vec<bool>>,
}

impl<'a> CallGraph<'a> {
    /// Build call-graph reachability and parameter-write facts over `procs`.
    pub(crate) fn analyze(
        declared: &HashSet<&'a str>,
        declared_arrays: &HashSet<&'a str>,
        structs: &'a StructLayout,
        by_name: &HashMap<&'a str, usize>,
        procs: &'a [RawProc],
    ) -> Self {
        let n = procs.len();
        let mut edges = vec![Vec::new(); n];
        let mut globals = vec![HashSet::new(); n];
        let mut writes: Vec<Vec<bool>> =
            procs.iter().map(|p| vec![false; p.params.len()]).collect();
        let mut param_edges: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); n];
        for (i, p) in procs.iter().enumerate() {
            let param_idx: HashMap<&str, usize> = p
                .params
                .iter()
                .enumerate()
                .map(|(k, x)| (x.name.text.as_str(), k))
                .collect();
            let mut acc = Direct {
                declared,
                declared_arrays,
                structs,
                param_idx: &param_idx,
                by_name,
                procs,
                edges: &mut edges[i],
                globals: &mut globals[i],
                writes: &mut writes[i],
                param_edges: &mut param_edges[i],
            };
            acc.body(&p.body);
        }
        propagate_globals(&edges, &mut globals);
        propagate_writes(&param_edges, &mut writes);
        CallGraph {
            edges,
            reachable_globals: globals,
            writes_param: writes,
        }
    }

    /// Whether `target` is reachable from `start` along call edges.
    pub(crate) fn can_reach(&self, start: usize, target: usize) -> bool {
        let mut stack = vec![start];
        let mut seen = vec![false; self.edges.len()];
        while let Some(u) = stack.pop() {
            if u == target {
                return true;
            }
            if seen[u] {
                continue;
            }
            seen[u] = true;
            stack.extend(&self.edges[u]);
        }
        false
    }
}

struct Direct<'a, 'b> {
    declared: &'b HashSet<&'a str>,
    declared_arrays: &'b HashSet<&'a str>,
    structs: &'a StructLayout,
    param_idx: &'b HashMap<&'a str, usize>,
    by_name: &'b HashMap<&'a str, usize>,
    procs: &'a [RawProc],
    edges: &'b mut Vec<usize>,
    globals: &'b mut HashSet<&'a str>,
    writes: &'b mut [bool],
    param_edges: &'b mut Vec<(usize, usize, usize)>,
}

impl<'a> Direct<'a, '_> {
    fn write(&mut self, x: &'a Name) {
        if let Some(&k) = self.param_idx.get(x.text.as_str()) {
            self.writes[k] = true;
        } else if self.declared.contains(x.text.as_str()) {
            self.globals.insert(x.text.as_str());
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Lit(_) => {}
            ExprKind::Var(x) => {
                let root = x.text.split('.').next().unwrap_or(x.text.as_str());
                if !self.param_idx.contains_key(root) && self.declared.contains(x.text.as_str()) {
                    self.globals.insert(x.text.as_str());
                }
            }
            ExprKind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a),
        }
    }

    fn body(&mut self, body: &'a [RawStmt]) {
        for s in body {
            match s {
                RawStmt::PendingWith(_) => unreachable!("with already resolved"),
                RawStmt::Core(st) => match &st.kind {
                    StmtKind::Skip => {}
                    StmtKind::Update { x, e, .. } | StmtKind::Mem { x, e, .. } => {
                        self.write(x);
                        self.expr(e);
                    }
                    StmtKind::Swap(x, y) => {
                        self.write(x);
                        self.write(y);
                    }
                    StmtKind::Park { x, .. }
                    | StmtKind::Wake { x, .. }
                    | StmtKind::Burn(x)
                    | StmtKind::InExch(x) => {
                        self.write(x);
                    }
                    StmtKind::OutCommit(x) => {
                        let root = x.text.split('.').next().unwrap_or(x.text.as_str());
                        if !self.param_idx.contains_key(root)
                            && self.declared.contains(x.text.as_str())
                        {
                            self.globals.insert(x.text.as_str());
                        }
                    }
                    StmtKind::If { .. }
                    | StmtKind::Loop { .. }
                    | StmtKind::Call(_)
                    | StmtKind::Uncall(_) => {}
                },
                RawStmt::If { c, t, f, d, .. } => {
                    self.expr(c);
                    if let Some(d) = d {
                        self.expr(d);
                    }
                    self.body(t);
                    self.body(f);
                }
                RawStmt::Loop { a, b, r, c, .. } => {
                    self.expr(a);
                    self.expr(c);
                    self.body(b);
                    self.body(r);
                }
                RawStmt::Call { proc, args, .. } => {
                    if proc.text != MAIN
                        && let Some(&dst) = self.by_name.get(proc.text.as_str())
                    {
                        self.edges.push(dst);
                        if args.len() == self.procs[dst].params.len() {
                            for (k, arg) in args.iter().enumerate() {
                                if let Some(&pk) = self.param_idx.get(arg.name.text.as_str()) {
                                    self.param_edges.push((dst, k, pk));
                                }
                            }
                        }
                    }
                    for arg in args {
                        match &arg.kind {
                            VarKind::Global(_)
                            | VarKind::GlobalArray(_, _)
                            | VarKind::GlobalField(_) => {
                                self.globals.insert(arg.name.text.as_str());
                            }
                            VarKind::GlobalStruct(_) => {
                                if let Some(inst) =
                                    self.structs.instances.get(arg.name.text.as_str())
                                {
                                    for slot in &inst.ordered_slots {
                                        self.globals.insert(slot.as_str());
                                    }
                                    for arr_key in &inst.ordered_arrays {
                                        self.globals.insert(arr_key.as_str());
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                RawStmt::ArrayAccess {
                    kind, array, index, ..
                } => {
                    let root = array.text.split('.').next().unwrap_or(array.text.as_str());
                    if !self.param_idx.contains_key(root)
                        && self.declared_arrays.contains(array.text.as_str())
                    {
                        self.globals.insert(array.text.as_str());
                    }
                    self.expr(index);
                    match kind {
                        ArrayAccessKind::Mem { x, .. } => self.write(x),
                        ArrayAccessKind::Update { rhs, .. } => self.expr(rhs),
                    }
                }
            }
        }
    }
}

fn propagate_globals<'a>(edges: &[Vec<usize>], globals: &mut [HashSet<&'a str>]) {
    loop {
        let mut changed = false;
        for u in 0..edges.len() {
            let add: Vec<&'a str> = edges[u]
                .iter()
                .flat_map(|&v| globals[v].iter().copied())
                .filter(|g| !globals[u].contains(g))
                .collect();
            for g in add {
                changed |= globals[u].insert(g);
            }
        }
        if !changed {
            break;
        }
    }
}

fn propagate_writes(param_edges: &[Vec<(usize, usize, usize)>], writes: &mut [Vec<bool>]) {
    loop {
        let mut changed = false;
        for (i, edges) in param_edges.iter().enumerate() {
            for &(dst, k, pk) in edges {
                if writes[dst][k] && !writes[i][pk] {
                    writes[i][pk] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}
