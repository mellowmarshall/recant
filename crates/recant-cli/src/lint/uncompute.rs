use super::rules::{Surface, children};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Location {
    Memory,
    Place(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    Memory,
    Global(Vec<String>),
    Param(usize, Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Borrow {
    Bare,
    Shared,
    Exclusive,
}

#[derive(Clone)]
pub(super) enum Binding {
    Shadowed,
    Alias(Location),
}

#[derive(Clone, Default)]
pub(super) struct Scope {
    pub(super) bindings: BTreeMap<String, Binding>,
}

#[derive(Clone, Default)]
pub(super) struct Context {
    pub(super) impl_type: Option<String>,
    pub(super) const_params: BTreeSet<String>,
    pub(super) runtime_bindings: BTreeSet<String>,
    pub(super) shared_params: BTreeSet<String>,
    pub(super) var_types: BTreeMap<String, String>,
    pub(super) scope: Scope,
}

#[derive(Clone, Default)]
pub(super) struct Summary {
    pub(super) reads: BTreeSet<Key>,
    pub(super) writes: BTreeSet<Key>,
    pub(super) irreversible: bool,
}

#[derive(Default)]
pub(super) struct Effects {
    pub(super) reads: BTreeSet<Location>,
    pub(super) writes: BTreeSet<Location>,
    pub(super) irreversible: bool,
}

pub(super) struct ParamInfo {
    pub(super) name: String,
    pub(super) borrow: Borrow,
    pub(super) ty: Option<String>,
}

pub(super) struct ProcInfo<'a> {
    pub(super) impl_type: Option<String>,
    pub(super) const_params: BTreeSet<String>,
    pub(super) params: Vec<ParamInfo>,
    pub(super) body: Option<&'a Cst>,
}

pub(super) struct Analyzer<'a> {
    pub(super) source: &'a Surface<'a>,
    pub(super) tree: &'a Cst,
    pub(super) consts: &'a BTreeMap<String, String>,
    pub(super) type_aliases: BTreeMap<String, String>,
    pub(super) global_types: BTreeMap<String, String>,
    pub(super) struct_fields: BTreeMap<(String, String), String>,
    pub(super) procs: Vec<ProcInfo<'a>>,
    pub(super) by_name: BTreeMap<String, usize>,
    pub(super) sums: Vec<Summary>,
}

impl<'a> Analyzer<'a> {
    pub(super) fn new(
        source: &'a Surface<'a>,
        tree: &'a Cst,
        consts: &'a BTreeMap<String, String>,
    ) -> Self {
        let mut analyzer = Self {
            source,
            tree,
            consts,
            type_aliases: BTreeMap::new(),
            global_types: BTreeMap::new(),
            struct_fields: BTreeMap::new(),
            procs: Vec::new(),
            by_name: BTreeMap::new(),
            sums: Vec::new(),
        };
        analyzer.collect_headers();
        analyzer.collect_procs();
        analyzer.compute_summaries();
        analyzer
    }

    pub(super) fn manual_safe(&self, node: &Cst, init: &Cst, body: &Cst) -> bool {
        let Some(name) = self.local_name(node) else {
            return false;
        };
        let ctx = self.context_at(node);
        if self.has_runtime_array_read(init, &ctx) {
            return false;
        }
        let mut setup = Effects::default();
        self.walk_expr(init, &ctx, &mut setup);
        let temp = Location::Place(vec![name.clone()]);
        if setup.reads.iter().any(|r| overlaps(r, &temp)) {
            return false;
        }
        setup.writes.insert(temp);
        let mut body_effects = Effects::default();
        let mut body_ctx = ctx;
        self.update_local_type(node, &name, &mut body_ctx);
        self.walk_statements(body, &mut body_ctx, &mut body_effects);
        !setup.irreversible && disjoint(&setup, &body_effects)
    }

    pub(super) fn with_setup_safe(
        &self,
        node: &Cst,
        name_node: &Cst,
        operand: &Cst,
        setup_stmts: &[&Cst],
        body_stmts: &[&Cst],
    ) -> bool {
        let Some(name) = self.local_name(node) else {
            return false;
        };
        if name != self.ident_text(name_node) {
            return false;
        }
        let ctx = self.context_at(node);
        if self.has_runtime_array_read(operand, &ctx) {
            return false;
        }
        let mut setup = Effects::default();
        self.walk_expr(operand, &ctx, &mut setup);
        let temp = Location::Place(vec![name.clone()]);
        if setup.reads.iter().any(|r| overlaps(r, &temp)) {
            return false;
        }
        setup.writes.insert(temp);
        let mut setup_ctx = ctx.clone();
        self.update_local_type(node, &name, &mut setup_ctx);
        for stmt in setup_stmts {
            self.walk_statement(stmt, &mut setup_ctx, &mut setup);
        }
        if setup.irreversible {
            return false;
        }
        let mut body_effects = Effects::default();
        let mut body_ctx = ctx;
        self.update_local_type(node, &name, &mut body_ctx);
        for stmt in body_stmts {
            self.walk_statement(stmt, &mut body_ctx, &mut body_effects);
        }
        disjoint(&setup, &body_effects)
    }

    fn local_name(&self, node: &Cst) -> Option<String> {
        let ids: Vec<_> = children(node, Syntax::Identifier).collect();
        let [open, close] = ids.as_slice() else {
            return None;
        };
        let open_name = self.ident_text(open);
        (open_name == self.ident_text(close)).then_some(open_name)
    }

    fn compute_summaries(&mut self) {
        loop {
            let mut changed = false;
            for i in 0..self.procs.len() {
                let Some(body) = self.procs[i].body else {
                    continue;
                };
                let mut ctx = self.proc_context(i);
                let mut effects = Effects::default();
                self.walk_statements(body, &mut ctx, &mut effects);
                let param_index: BTreeMap<&str, usize> = self.procs[i]
                    .params
                    .iter()
                    .enumerate()
                    .map(|(k, p)| (p.name.as_str(), k))
                    .collect();
                let to_key = |loc: &Location| -> Key {
                    match loc {
                        Location::Memory => Key::Memory,
                        Location::Place(path) => {
                            if let Some(&k) = param_index.get(path[0].as_str()) {
                                let sub = if path.len() > 8 {
                                    Vec::new()
                                } else {
                                    path[1..].to_vec()
                                };
                                Key::Param(k, sub)
                            } else {
                                Key::Global(path.clone())
                            }
                        }
                    }
                };
                let reads: Vec<Key> = effects.reads.iter().map(to_key).collect();
                let writes: Vec<Key> = effects.writes.iter().map(to_key).collect();
                let sum = &mut self.sums[i];
                for k in reads {
                    changed |= sum.reads.insert(k);
                }
                for k in writes {
                    changed |= sum.writes.insert(k);
                }
                if effects.irreversible && !sum.irreversible {
                    sum.irreversible = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
}

impl Scope {
    pub(super) fn resolve(&self, loc: Location) -> Option<Location> {
        match loc {
            Location::Memory => Some(Location::Memory),
            Location::Place(path) => {
                let first = path.first()?;
                match self.bindings.get(first) {
                    None => Some(Location::Place(path)),
                    Some(Binding::Shadowed) => None,
                    Some(Binding::Alias(Location::Memory)) => Some(Location::Memory),
                    Some(Binding::Alias(Location::Place(base))) => {
                        let mut out = base.clone();
                        out.extend(path[1..].iter().cloned());
                        Some(Location::Place(out))
                    }
                }
            }
        }
    }
}

pub(super) fn read_borrow(node: &Cst) -> Borrow {
    if node.kids.iter().any(|k| k.rule == Syntax::MutableQualifier) {
        Borrow::Exclusive
    } else if node.kids.iter().any(|k| k.rule == Syntax::And) {
        Borrow::Shared
    } else {
        Borrow::Bare
    }
}

fn overlaps(a: &Location, b: &Location) -> bool {
    match (a, b) {
        (Location::Memory, Location::Memory) => true,
        (Location::Place(pa), Location::Place(pb)) => pa.starts_with(pb) || pb.starts_with(pa),
        _ => false,
    }
}

fn disjoint(setup: &Effects, body: &Effects) -> bool {
    !body.writes.iter().any(|w| {
        setup.reads.iter().any(|r| overlaps(w, r)) || setup.writes.iter().any(|sw| overlaps(w, sw))
    })
}
