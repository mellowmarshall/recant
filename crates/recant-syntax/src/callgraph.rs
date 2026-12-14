//! Static call-graph analysis for parameterized procedures ([`crate::params`]):
//! direct call edges, transitive global variable/array/struct-field
//! reachability (for L2 strict disjoint aliasing), and transitive
//! parameter-write flow (for `for` loop index protection).

use crate::arrays::ArrayAccessKind;
use crate::borrow::{self, Borrow};
use crate::params::{RawProc, RawStmt, VarKind};
use crate::structs::StructLayout;
use recant_ast::ast::{Expr, ExprKind, Name, StmtKind};
use recant_ast::check::MAIN;
use std::collections::{HashMap, HashSet};

/// Transitive call-graph facts over a program's procedures.
pub(crate) struct CallGraph {
    /// Directed call edges `u -> v` (for known callees).
    edges: Vec<Vec<usize>>,
    /// Declared globals, arrays, and lowered struct fields referenced directly
    /// or transitively by each procedure.
    globals: Vec<HashSet<String>>,
    global_writes: Vec<HashSet<String>>,
    /// For each proc `i` and parameter `k`, whether `i` writes param `k`.
    pub(crate) writes_param: Vec<Vec<bool>>,
}

impl CallGraph {
    /// Build call-graph reachability and parameter-write facts over `procs`.
    pub(crate) fn analyze<'a>(
        declared: &HashSet<&'a str>,
        declared_arrays: &HashSet<&'a str>,
        structs: &'a StructLayout,
        by_name: &HashMap<&'a str, usize>,
        procs: &'a [RawProc],
    ) -> Self {
        let n = procs.len();
        let mut edges = vec![Vec::new(); n];
        let mut globals = vec![HashSet::new(); n];
        let mut global_writes = vec![HashSet::new(); n];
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
                global_writes: &mut global_writes[i],
                writes: &mut writes[i],
                param_edges: &mut param_edges[i],
            };
            acc.body(&p.body);
        }
        propagate_globals(&edges, &mut globals);
        propagate_globals(&edges, &mut global_writes);
        propagate_writes(&param_edges, &mut writes);
        CallGraph {
            edges,
            globals,
            global_writes,
            writes_param: writes,
        }
    }

    pub(crate) fn globals(&self, proc: usize, borrow: Borrow) -> &HashSet<String> {
        if borrow.shared() {
            &self.global_writes[proc]
        } else {
            &self.globals[proc]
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
    globals: &'b mut HashSet<String>,
    global_writes: &'b mut HashSet<String>,
    writes: &'b mut [bool],
    param_edges: &'b mut Vec<(usize, usize, usize)>,
}

impl<'a> Direct<'a, '_> {
    fn param(&self, name: &str) -> Option<usize> {
        self.param_idx.get(name).copied().or_else(|| {
            name.split_once('.')
                .and_then(|(root, _)| self.param_idx.get(root).copied())
        })
    }

    fn is_global(&self, name: &str) -> bool {
        self.declared.contains(name) || self.declared_arrays.contains(name)
    }

    fn global(&mut self, name: String, write: bool) {
        if write {
            self.global_writes.insert(name.clone());
        }
        self.globals.insert(name);
    }

    fn write(&mut self, x: &Name) {
        if let Some(k) = self.param(&x.text) {
            self.writes[k] = true;
        } else if self.is_global(&x.text) {
            self.global(x.text.clone(), true);
        }
    }

    fn read(&mut self, x: &Name) {
        if self.param(&x.text).is_none() && self.is_global(&x.text) {
            self.global(x.text.clone(), false);
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Lit(_) => {}
            ExprKind::Var(x) => self.read(x),
            ExprKind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a),
            ExprKind::Wide(_, args) => args.iter().for_each(|a| self.expr(a)),
        }
    }

    fn body(&mut self, body: &'a [RawStmt]) {
        for s in body {
            for x in borrow::writes(s).into_iter().flatten() {
                self.write(x);
            }
            match s {
                RawStmt::PendingWith(_) => unreachable!("with already resolved"),
                RawStmt::Core(st) => match &st.kind {
                    StmtKind::Update { e, .. } | StmtKind::Mem { e, .. } => self.expr(e),
                    StmtKind::OutCommit(x) => self.read(x),
                    _ => {}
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
                    if proc.text == MAIN {
                        continue;
                    }
                    let Some(&dst) = self.by_name.get(proc.text.as_str()) else {
                        continue;
                    };
                    self.edges.push(dst);
                    for (k, (arg, param)) in args.iter().zip(&self.procs[dst].params).enumerate() {
                        if let Some(pk) = self.param(&arg.name.text) {
                            self.param_edges.push((dst, k, pk));
                        }
                        arg.range
                            .iter()
                            .flat_map(|r| r.iter())
                            .for_each(|e| self.expr(e));
                        if matches!(
                            arg.kind,
                            VarKind::Global(_)
                                | VarKind::GlobalArray(..)
                                | VarKind::GlobalField(_)
                                | VarKind::GlobalStruct(_)
                        ) {
                            for key in self.structs.arg_footprint(arg) {
                                self.global(key, !param.borrow.shared());
                            }
                        }
                    }
                }
                RawStmt::ArrayAccess {
                    kind, array, index, ..
                } => {
                    self.read(array);
                    self.expr(index);
                    if let ArrayAccessKind::Update { rhs, .. } = kind {
                        self.expr(rhs);
                    }
                }
            }
        }
    }
}

fn propagate_globals(edges: &[Vec<usize>], globals: &mut [HashSet<String>]) {
    loop {
        let mut changed = false;
        for u in 0..edges.len() {
            let add: Vec<String> = edges[u]
                .iter()
                .flat_map(|&v| globals[v].iter())
                .filter(|g| !globals[u].contains(*g))
                .cloned()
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
