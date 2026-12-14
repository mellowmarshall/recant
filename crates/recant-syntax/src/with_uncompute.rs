//! Law L6, safe automatic uncomputation: the static check of every
//! `with s do b end` (`R-WF-028` `with-uncompute`; the lowering is
//! [`crate::with_invert`]).
//!
//! The reader writes `s; b; inv(s)`, which leaves the setup's words as they
//! were before the `with` only when `inv(s)` runs on the state `s` made:
//!
//! - **Rule A (reversible setup).** The setup holds no `burn` (no surface
//!   inverse) and no `park`, `parkz`, `wake` or `wakez` (no charge-park
//!   transition across the body), directly or in any procedure it calls or
//!   uncalls, transitively.
//! - **Rule B (Bennett disjointness).** The body writes nothing the setup
//!   reads or writes: no variable, `let` temporary, struct field, array or
//!   data memory `m`, directly or through a `call`/`uncall`. The body may
//!   read them. Locals scoped strictly inside the setup or the body (a
//!   `local`, a `for` index, a nested `with`'s `let`, an array statement's
//!   temporary) are zero outside their scope and do not count; nor do the
//!   locals of a called procedure.
//!
//! Effects are computed on the statements as read (before parameterized
//! procedures are specialized), with a transitive summary of each
//! procedure's reads and writes in terms of the globals it names and its
//! parameters (struct parameters per leaf field), mapped onto each call's
//! arguments.

use crate::arrays::ArrayAccessKind;
use crate::params::{Arg, RawProc, RawStmt, VarKind};
use crate::structs::StructLayout;
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The key of data memory `m` (a keyword, so no name collides with it).
const MEMORY: &str = "m";

#[path = "match_guard.rs"]
mod match_guard;

/// One `with` as read, for the check.
#[derive(Clone, Debug)]
pub(crate) struct WithBlock {
    pub(crate) initializers: Vec<Span>,
    pub(crate) pattern: Option<crate::match_indexed::Guard>,
    /// The setup as read (its `let`s as `x ^= e`).
    pub(crate) setup: Vec<RawStmt>,
    /// The body as read.
    pub(crate) body: Vec<RawStmt>,
    /// The slots of the setup's `let`s.
    pub(crate) lets: Vec<String>,
    /// The slots declared strictly inside the setup or the body.
    pub(crate) inner: HashSet<String>,
    /// The slot of each local in scope at the body, and its source name.
    pub(crate) sources: HashMap<String, String>,
    /// The whole statement.
    pub(crate) span: Span,
}

/// A location a procedure's summary names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// A global: declared variable, lowered struct field, array, or `m`.
    Global(String),
    /// Parameter `k`, or leaf field `rel` of struct parameter `k`.
    Param(usize, Option<String>),
}

/// What a procedure reads and writes, transitively.
#[derive(Clone, Default)]
struct Summary {
    accesses: BTreeSet<Key>,
    reads: BTreeSet<Key>,
    writes: BTreeSet<Key>,
    /// The first `burn`, `park`, `parkz`, `wake` or `wakez` it runs.
    irreversible: Option<&'static str>,
}

/// Names in first-seen order.
#[derive(Default)]
struct Ordered {
    order: Vec<String>,
    last: HashMap<String, usize>,
    clock: usize,
}

impl Ordered {
    fn insert(&mut self, name: &str) {
        self.clock += 1;
        if let Some(at) = self.last.get_mut(name) {
            *at = self.clock;
        } else {
            self.last.insert(name.to_string(), self.clock);
            self.order.push(name.to_string());
        }
    }

    fn contains(&self, name: &str) -> bool {
        self.last.contains_key(name)
    }

    fn since(&self, name: &str, clock: usize) -> bool {
        self.last.get(name).is_some_and(|at| *at > clock)
    }
}

/// The effects of some statements, in the names of their procedure.
#[derive(Default)]
struct Effects {
    accesses: Ordered,
    reads: Ordered,
    writes: Ordered,
    exchanges: Vec<match_guard::Exchange>,
    /// The first irreversible statement: its span, its keyword, and the
    /// procedure called that runs it (`None` when it is the statement).
    irreversible: Option<(Span, &'static str, Option<String>)>,
}

impl Effects {
    fn read_write(&mut self, x: &str) {
        self.reads.insert(x);
        self.writes.insert(x);
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Lit(_) => {}
            ExprKind::Var(x) => self.reads.insert(&x.text),
            ExprKind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a),
            ExprKind::Wide(_, args) => args.iter().for_each(|a| self.expr(a)),
        }
    }

    fn irreversible(&mut self, span: Span, what: &'static str, via: Option<&Name>) {
        if self.irreversible.is_none() {
            self.irreversible = Some((span, what, via.map(|p| p.text.clone())));
        }
    }
}

/// The procedures, their summaries, and the layout their arguments map
/// through.
struct Table<'a> {
    procs: &'a [RawProc],
    structs: &'a StructLayout,
    by_name: HashMap<&'a str, usize>,
    sums: Vec<Summary>,
}

/// Check every `with` of `procs[check_from..]` (`procs` is the whole table,
/// for the summaries of the procedures they call); `slots` are every local
/// slot of the program.
pub(crate) fn check_from(
    procs: &[RawProc],
    check_from: usize,
    structs: &StructLayout,
    slots: &HashSet<&str>,
    errors: &mut Vec<Diagnostic>,
) {
    if procs.iter().all(|p| p.withs.is_empty()) {
        return;
    }
    let table = Table::new(procs, structs, slots);
    for p in procs.iter().skip(check_from) {
        for w in &p.withs {
            table.check(w, &p.params, errors);
        }
    }
}

/// Check the `with`s of imported procedures before their spans are
/// re-anchored: `(procedure index, diagnostic)` pairs.
pub(crate) fn check_imported(
    procs: &[RawProc],
    structs: &StructLayout,
    slots: &HashSet<&str>,
) -> Vec<(usize, Diagnostic)> {
    let mut out = Vec::new();
    if procs.iter().all(|p| p.withs.is_empty()) {
        return out;
    }
    let table = Table::new(procs, structs, slots);
    for (i, p) in procs.iter().enumerate() {
        for w in &p.withs {
            let mut errors = Vec::new();
            table.check(w, &p.params, &mut errors);
            out.extend(errors.into_iter().map(|d| (i, d)));
        }
    }
    out
}

fn span_of(s: &RawStmt) -> Span {
    match s {
        RawStmt::PendingWith(_) => unreachable!("with already resolved"),
        RawStmt::Core(st) => st.span,
        RawStmt::If { span, .. }
        | RawStmt::Loop { span, .. }
        | RawStmt::Call { span, .. }
        | RawStmt::ArrayAccess { span, .. } => *span,
    }
}

impl<'a> Table<'a> {
    /// The summaries of `procs`, to a fixed point (every set only grows).
    fn new(procs: &'a [RawProc], structs: &'a StructLayout, slots: &HashSet<&str>) -> Self {
        let mut by_name = HashMap::new();
        for (i, p) in procs.iter().enumerate() {
            by_name.entry(p.name.text.as_str()).or_insert(i);
        }
        let mut t = Table {
            procs,
            structs,
            by_name,
            sums: vec![Summary::default(); procs.len()],
        };
        loop {
            let mut changed = false;
            for (i, p) in procs.iter().enumerate() {
                let mut e = Effects::default();
                t.walk(&p.body, &mut e);
                let params: HashMap<&str, usize> = (p.params.iter().enumerate())
                    .map(|(k, q)| (q.name.text.as_str(), k))
                    .collect();
                let key = |name: &String| -> Option<Key> {
                    if let Some(&k) = params.get(name.as_str()) {
                        return Some(Key::Param(k, None));
                    }
                    if let Some((base, rel)) = name.split_once('.')
                        && let Some(&k) = params.get(base)
                    {
                        return Some(Key::Param(k, Some(rel.to_string())));
                    }
                    (!slots.contains(name.as_str()) && !name.starts_with("$local_"))
                        .then(|| Key::Global(name.clone()))
                };
                let sum = &mut t.sums[i];
                for k in e.accesses.order.iter().filter_map(key) {
                    changed |= sum.accesses.insert(k);
                }
                for k in e.reads.order.iter().filter_map(key) {
                    changed |= sum.reads.insert(k);
                }
                for k in e.writes.order.iter().filter_map(key) {
                    changed |= sum.writes.insert(k);
                }
                if sum.irreversible.is_none()
                    && let Some((_, what, _)) = e.irreversible
                {
                    sum.irreversible = Some(what);
                    changed = true;
                }
            }
            if !changed {
                return t;
            }
        }
    }

    fn walk(&self, body: &[RawStmt], e: &mut Effects) {
        for s in body {
            match s {
                RawStmt::PendingWith(_) => unreachable!("with already resolved"),
                RawStmt::Core(st) => self.core(st, e),
                RawStmt::If { c, t, f, d, .. } => {
                    e.expr(c);
                    if let Some(d) = d {
                        e.expr(d);
                    }
                    self.walk(t, e);
                    self.walk(f, e);
                }
                RawStmt::Loop { a, b, r, c, .. } => {
                    e.expr(a);
                    e.expr(c);
                    self.walk(b, e);
                    self.walk(r, e);
                }
                RawStmt::Call {
                    proc, args, span, ..
                } => self.call(proc, args, *span, e),
                RawStmt::ArrayAccess {
                    kind, array, index, ..
                } => {
                    e.expr(index);
                    match kind {
                        ArrayAccessKind::Mem { op, x, .. } => {
                            if e.exchange(*op, x, array, index) {
                                continue;
                            }
                            e.read_write(&x.text);
                            match op {
                                MemOp::Exch => e.read_write(&array.text),
                                MemOp::Xor => e.reads.insert(&array.text),
                            }
                        }
                        ArrayAccessKind::Counted { x, .. } => {
                            e.read_write(&x.text);
                            e.reads.insert(&array.text);
                        }
                        // the temporary slot is zero outside the statement
                        ArrayAccessKind::Update { rhs, .. } => {
                            e.expr(rhs);
                            e.read_write(&array.text);
                        }
                    }
                }
            }
        }
    }

    fn core(&self, st: &Stmt, e: &mut Effects) {
        match &st.kind {
            StmtKind::Skip => {}
            StmtKind::Update { x, e: ex, .. } => {
                e.read_write(&x.text);
                e.expr(ex);
            }
            StmtKind::Swap(x, y) => {
                e.read_write(&x.text);
                e.read_write(&y.text);
            }
            StmtKind::Mem { op, x, e: ex } => {
                e.read_write(&x.text);
                e.expr(ex);
                match op {
                    MemOp::Exch => e.read_write(MEMORY),
                    MemOp::Xor => e.reads.insert(MEMORY),
                }
            }
            StmtKind::Park { z, x } => {
                e.read_write(&x.text);
                e.irreversible(st.span, if *z { "parkz" } else { "park" }, None);
            }
            StmtKind::Wake { z, x } => {
                e.read_write(&x.text);
                e.irreversible(st.span, if *z { "wakez" } else { "wake" }, None);
            }
            StmtKind::InExch(x) => {
                e.read_write(&x.text);
                e.irreversible(st.span, "in_exch", None);
            }
            StmtKind::InEnd(x) => {
                e.read_write(&x.text);
                e.irreversible(st.span, "in_end", None);
            }
            StmtKind::OutCommit(x) => {
                e.reads.insert(&x.text);
                e.irreversible(st.span, "out_commit", None);
            }
            StmtKind::Burn(x) => {
                e.writes.insert(&x.text);
                e.irreversible(st.span, "burn", None);
            }
            StmtKind::If { c, t, f, d } => {
                e.expr(c);
                e.expr(d);
                t.iter().chain(f).for_each(|s| self.core(s, e));
            }
            StmtKind::Loop { a, b, r, c } => {
                e.expr(a);
                e.expr(c);
                b.iter().chain(r).for_each(|s| self.core(s, e));
            }
            StmtKind::Call(p) | StmtKind::Uncall(p) => self.call(p, &[], st.span, e),
        }
    }

    /// A `call` or `uncall` (the same words either way): the callee's
    /// summary in the caller's names.
    fn call(&self, proc: &Name, args: &[Arg], span: Span, e: &mut Effects) {
        if proc.text == MAIN {
            return;
        }
        let Some(&dst) = self.by_name.get(proc.text.as_str()) else {
            return;
        };
        for arg in args {
            let source = arg.indexed.as_ref().map_or(arg, |i| &i.array);
            for name in self.structs.arg_footprint(source) {
                e.accesses.insert(&name);
            }
        }
        let sum = &self.sums[dst];
        let arity = args.len() == self.procs[dst].params.len();
        for k in &sum.accesses {
            for name in self.names(k, args, arity) {
                e.accesses.insert(&name);
            }
        }
        for k in &sum.reads {
            for name in self.names(k, args, arity) {
                e.reads.insert(&name);
            }
        }
        for k in &sum.writes {
            for name in self.names(k, args, arity) {
                e.writes.insert(&name);
            }
        }
        if let Some(what) = sum.irreversible {
            e.irreversible(span, what, Some(proc));
        }
    }

    /// The caller's names of callee location `k` for a call with `args`.
    fn names(&self, k: &Key, args: &[Arg], arity: bool) -> Vec<String> {
        let (k, rel) = match k {
            Key::Global(g) => return vec![g.clone()],
            Key::Param(_, _) if !arity => return Vec::new(),
            Key::Param(k, rel) => (*k, rel.as_deref()),
        };
        let arg = &args[k];
        let whole = || self.structs.arg_footprint(arg);
        let instance = matches!(arg.kind, VarKind::GlobalStruct(_))
            .then(|| self.structs.instances.get(&arg.name.text))
            .flatten()
            .or_else(|| {
                (matches!(arg.kind, VarKind::StructParam(_)) && arg.name.text != arg.source)
                    .then(|| self.structs.instances.get(&arg.name.text))
                    .flatten()
            });
        match (rel, &arg.kind) {
            (Some(rel), VarKind::GlobalStruct(_) | VarKind::StructParam(_))
                if instance.is_some() =>
            {
                let inst = instance.expect("checked instance");
                if let Some(slot) = inst.scalars.get(rel) {
                    vec![slot.clone()]
                } else if let Some((key, _, _)) = inst.arrays.get(rel) {
                    vec![key.clone()]
                } else {
                    whole()
                }
            }
            (Some(rel), VarKind::StructParam(_)) => vec![format!("{}.{rel}", arg.name.text)],
            _ => whole(),
        }
    }

    /// The innermost statement of `body` that writes `name`.
    fn writer(&self, body: &[RawStmt], name: &str) -> Option<Span> {
        let mut e = Effects::default();
        for s in body {
            self.walk(std::slice::from_ref(s), &mut e);
            if !e.writes.contains(name) {
                continue;
            }
            let inner = match s {
                RawStmt::If { t, f, .. } => self.writer(t, name).or_else(|| self.writer(f, name)),
                RawStmt::Loop { b, r, .. } => self.writer(b, name).or_else(|| self.writer(r, name)),
                _ => None,
            };
            return Some(inner.unwrap_or_else(|| span_of(s)));
        }
        None
    }

    /// How a message names location `name` of `w`.
    fn display(&self, w: &WithBlock, name: &str) -> String {
        if name == MEMORY {
            return "data memory `m`".to_string();
        }
        if let Some(src) = w.sources.get(name) {
            return match w.lets.iter().any(|l| l == name) {
                true => format!("`let` temporary `{src}`"),
                false => format!("local `{src}`"),
            };
        }
        if let Some((src, rest)) = w.sources.iter().find_map(|(slot, src)| {
            let rest = name.strip_prefix(slot.as_str())?;
            rest.starts_with('.').then_some((src, rest))
        }) {
            let rest = crate::wide_places::PARAM_LANES
                .iter()
                .find_map(|lane| rest.strip_suffix(lane))
                .unwrap_or(rest);
            return format!("local `{src}{rest}`");
        }
        let shown = self.structs.field_display.get(name);
        let text = shown.map_or(name, String::as_str);
        let text = crate::wide_places::CORE_LANES
            .iter()
            .chain(&crate::wide_places::PARAM_LANES)
            .find_map(|lane| text.strip_suffix(lane))
            .unwrap_or(text);
        format!("`{text}`")
    }

    fn check(&self, w: &WithBlock, params: &[crate::arrays::Param], errors: &mut Vec<Diagnostic>) {
        if let Some(guard) = &w.pattern {
            self.check_match(w, guard, params, errors);
            return;
        }
        self.check_initializers(w, errors);
        let mut setup = Effects::default();
        self.walk(&w.setup, &mut setup);
        if let Some((span, what, via)) = &setup.irreversible {
            let message = match via {
                None => format!(
                    "`{what}` in the setup of a `with` cannot be uncomputed: the setup must be reversible computation, as the reader runs its exact inverse after the body (L6)"
                ),
                Some(p) => format!(
                    "the setup of this `with` calls `{p}`, which runs `{what}`: the setup must be reversible computation, as the reader runs its exact inverse after the body (L6)"
                ),
            };
            errors.push(Diagnostic::new(Code::WithUncompute, *span, message));
        }
        let mut body = Effects::default();
        self.walk(&w.body, &mut body);
        let mut reported = std::collections::HashSet::new();
        for name in &body.writes.order {
            if w.inner.contains(name) {
                continue;
            }
            let how = match (setup.reads.contains(name), setup.writes.contains(name)) {
                (_, true) => "writes",
                (true, false) => "reads",
                (false, false) => continue,
            };
            let span = self.writer(&w.body, name).unwrap_or(w.span);
            let shown = self.display(w, name);
            if !reported.insert((span, shown.clone(), how)) {
                continue;
            }
            errors.push(Diagnostic::new(
                Code::WithUncompute,
                span,
                format!(
                    "the body of this `with` writes {shown}, which its setup {how}: the synthesized uncomputation would not restore it (L6 Bennett disjointness; the body may read the setup's words, and write only others)",
                ),
            ));
        }
    }
}

#[path = "composite_dependencies.rs"]
mod composite_dependencies;
