use super::writes::{SymId, WriteTable};
use crate::arrays::ArrayAccessKind;
use crate::params::{Arg, RawStmt, VarKind};
use crate::structs::StructLayout;
use recant_ast::ast::{Expr, ExprKind, Name, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

#[derive(Default)]
struct BranchWrites {
    direct: HashSet<SymId>,
    callee: HashSet<SymId>,
    buf: String,
}

impl BranchWrites {
    fn merge(&mut self, other: BranchWrites) {
        merge_set(&mut self.direct, other.direct);
        merge_set(&mut self.callee, other.callee);
    }
}

fn merge_set(dst: &mut HashSet<SymId>, mut src: HashSet<SymId>) {
    if dst.len() < src.len() {
        std::mem::swap(dst, &mut src);
    }
    dst.extend(src);
}

impl WriteTable {
    pub(super) fn check_proc_body(
        &mut self,
        body: &[RawStmt],
        proc_idx: usize,
        structs: &StructLayout,
        errors: &mut Vec<Diagnostic>,
    ) {
        self.check_body_rec(body, proc_idx, structs, None, errors);
    }

    pub(super) fn condition_mutated(
        &mut self,
        c: &Expr,
        t: &[RawStmt],
        f: &[RawStmt],
        proc_idx: usize,
        structs: &StructLayout,
    ) -> bool {
        let mut reads = Vec::new();
        let mut seen = HashSet::new();
        collect_expr_reads(c, &mut reads, &mut seen);
        if reads.is_empty() {
            return false;
        }
        let mut writes = BranchWrites::default();
        self.collect_body_writes(t, structs, &mut writes);
        self.collect_body_writes(f, structs, &mut writes);
        let pmap = &self.param_maps[proc_idx];
        for var in reads {
            let Some(sym) = self.interner.get(var) else {
                continue;
            };
            let is_param = pmap.contains_key(var)
                || var
                    .split_once('.')
                    .is_some_and(|(base, _)| pmap.contains_key(base));
            if writes.direct.contains(&sym) || (!is_param && writes.callee.contains(&sym)) {
                return true;
            }
        }
        false
    }

    fn check_body_rec(
        &mut self,
        body: &[RawStmt],
        proc_idx: usize,
        structs: &StructLayout,
        mut out: Option<&mut BranchWrites>,
        errors: &mut Vec<Diagnostic>,
    ) {
        for s in body {
            match s {
                RawStmt::If {
                    for_bounds,
                    c,
                    t,
                    f,
                    d,
                    fi_span,
                    ..
                } => {
                    if d.is_none() || *for_bounds {
                        let insert_at = errors.len();
                        let mut wt = BranchWrites::default();
                        let mut wf = BranchWrites::default();
                        self.check_body_rec(t, proc_idx, structs, Some(&mut wt), errors);
                        self.check_body_rec(f, proc_idx, structs, Some(&mut wf), errors);
                        if let Some(mut diag) =
                            self.diagnose_omitted_fi(c, (&wt, &wf), *fi_span, proc_idx, structs)
                        {
                            if *for_bounds {
                                diag.code = Code::ForBounds;
                                diag.message =
                                    "the loop body must not write a variable read by its bounds"
                                        .into();
                            }
                            errors.insert(insert_at, diag);
                        }
                        if let Some(parent) = out.as_deref_mut() {
                            parent.merge(wt);
                            parent.merge(wf);
                        }
                    } else {
                        self.check_body_rec(t, proc_idx, structs, out.as_deref_mut(), errors);
                        self.check_body_rec(f, proc_idx, structs, out.as_deref_mut(), errors);
                    }
                }
                RawStmt::Loop { b, r, .. } => {
                    self.check_body_rec(b, proc_idx, structs, out.as_deref_mut(), errors);
                    self.check_body_rec(r, proc_idx, structs, out.as_deref_mut(), errors);
                }
                RawStmt::Core(st) => {
                    if let Some(dst) = out.as_deref_mut() {
                        self.collect_core_writes(st, dst);
                    }
                }
                RawStmt::ArrayAccess { kind, .. } => {
                    if let Some(dst) = out.as_deref_mut() {
                        self.collect_array_write(kind, dst);
                    }
                }
                RawStmt::Call { proc, args, .. } => {
                    if let Some(dst) = out.as_deref_mut() {
                        self.collect_call_writes(proc, args, structs, dst);
                    }
                }
                RawStmt::PendingWith(_) => unreachable!("with already resolved"),
            }
        }
    }

    fn diagnose_omitted_fi(
        &self,
        c: &Expr,
        branches: (&BranchWrites, &BranchWrites),
        fi_span: Span,
        proc_idx: usize,
        structs: &StructLayout,
    ) -> Option<Diagnostic> {
        let mut reads = Vec::new();
        let mut seen = HashSet::new();
        collect_expr_reads(c, &mut reads, &mut seen);
        if reads.is_empty() {
            return None;
        }
        let (wt, wf) = branches;
        let pmap = &self.param_maps[proc_idx];
        let mut modified_t = false;
        let mut modified_f = false;
        let mut hits = Vec::new();
        for var in reads {
            let Some(sym) = self.interner.get(var) else {
                continue;
            };
            let is_param = pmap.contains_key(var)
                || var
                    .split_once('.')
                    .is_some_and(|(base, _)| pmap.contains_key(base));
            let in_t = wt.direct.contains(&sym) || (!is_param && wt.callee.contains(&sym));
            let in_f = wf.direct.contains(&sym) || (!is_param && wf.callee.contains(&sym));
            if in_t || in_f {
                modified_t |= in_t;
                modified_f |= in_f;
                let disp = structs
                    .field_display
                    .get(var)
                    .or_else(|| structs.slot_display.get(var))
                    .map_or(var, String::as_str);
                let disp = crate::wide_places::PARAM_LANES
                    .into_iter()
                    .chain(crate::wide_places::CORE_LANES)
                    .find_map(|lane| disp.strip_suffix(lane))
                    .unwrap_or(disp);
                let hit = format!("`{disp}`");
                if !hits.contains(&hit) {
                    hits.push(hit);
                }
            }
        }
        if hits.is_empty() {
            return None;
        }
        let branch = match (modified_t, modified_f) {
            (true, true) if hits.len() == 1 => "both branches",
            (true, true) => "the `then` and `else` branches",
            (true, false) => "the `then` branch",
            (false, true) => "the `else` branch",
            (false, false) => unreachable!(),
        };
        let verb = if hits.len() == 1 { "is" } else { "are" };
        Some(Diagnostic::new(
            Code::IfConditionWrite,
            fi_span,
            format!(
                "omitted `fi` exit assertion cannot reuse condition: {} {verb} modified in {branch}; write an explicit `fi <expr>`",
                hits.join(", ")
            ),
        ))
    }

    fn collect_body_writes(
        &mut self,
        body: &[RawStmt],
        structs: &StructLayout,
        out: &mut BranchWrites,
    ) {
        for s in body {
            match s {
                RawStmt::PendingWith(w) => {
                    self.collect_body_writes(&w.block.setup, structs, out);
                    self.collect_body_writes(&w.block.body, structs, out);
                }
                RawStmt::Core(st) => self.collect_core_writes(st, out),
                RawStmt::If { t, f, .. } => {
                    self.collect_body_writes(t, structs, out);
                    self.collect_body_writes(f, structs, out);
                }
                RawStmt::Loop { b, r, .. } => {
                    self.collect_body_writes(b, structs, out);
                    self.collect_body_writes(r, structs, out);
                }
                RawStmt::ArrayAccess { kind, .. } => self.collect_array_write(kind, out),
                RawStmt::Call { proc, args, .. } => {
                    self.collect_call_writes(proc, args, structs, out);
                }
            }
        }
    }

    fn collect_array_write(&mut self, kind: &ArrayAccessKind, out: &mut BranchWrites) {
        let name = match kind {
            ArrayAccessKind::Mem { x, .. } | ArrayAccessKind::Counted { x, .. } => x.text.as_str(),
            ArrayAccessKind::Update { slot, .. } => slot.text.as_str(),
        };
        out.direct.insert(self.interner.intern(name));
    }

    fn collect_call_writes(
        &mut self,
        proc: &Name,
        args: &[Arg],
        structs: &StructLayout,
        out: &mut BranchWrites,
    ) {
        if proc.text == MAIN {
            return;
        }
        let Some(&dst) = self.by_name.get(proc.text.as_str()) else {
            return;
        };
        out.callee.extend(self.writes[dst].globals.iter().copied());
        if args.len() != self.param_counts[dst] {
            return;
        }
        for &(k, field_opt) in &self.writes[dst].param_fields {
            let arg = &args[k];
            match (field_opt, &arg.kind) {
                (
                    None,
                    VarKind::Global(_)
                    | VarKind::GlobalField(_)
                    | VarKind::Local { .. }
                    | VarKind::Param(_)
                    | VarKind::ParamField(_),
                ) => {
                    out.direct.insert(self.interner.intern(&arg.name.text));
                }
                (Some(field_id), VarKind::GlobalStruct(_)) => {
                    let slot = structs
                        .instances
                        .get(&arg.name.text)
                        .and_then(|inst| inst.scalars.get(self.interner.resolve(field_id)));
                    if let Some(slot) = slot {
                        out.direct.insert(self.interner.intern(slot));
                    }
                }
                (Some(field_id), VarKind::StructParam(_))
                    if structs.payloads.contains(&arg.name.text) =>
                {
                    let slot = structs
                        .instances
                        .get(&arg.name.text)
                        .and_then(|inst| inst.scalars.get(self.interner.resolve(field_id)));
                    if let Some(slot) = slot {
                        out.direct.insert(self.interner.intern(slot));
                    }
                }
                (Some(field_id), VarKind::StructParam(_)) => {
                    out.buf.clear();
                    out.buf.push_str(&arg.name.text);
                    out.buf.push('.');
                    out.buf.push_str(self.interner.resolve(field_id));
                    out.direct.insert(self.interner.intern(&out.buf));
                }
                _ => {}
            }
        }
    }

    fn collect_core_writes(&mut self, st: &Stmt, out: &mut BranchWrites) {
        match &st.kind {
            StmtKind::Skip
            | StmtKind::Park { .. }
            | StmtKind::Wake { .. }
            | StmtKind::OutCommit(_) => {}
            StmtKind::Update { x, .. }
            | StmtKind::Mem { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x) => {
                out.direct.insert(self.interner.intern(&x.text));
            }
            StmtKind::Swap(x, y) => {
                out.direct.insert(self.interner.intern(&x.text));
                out.direct.insert(self.interner.intern(&y.text));
            }
            StmtKind::If { t, f, .. } => {
                for s in t {
                    self.collect_core_writes(s, out);
                }
                for s in f {
                    self.collect_core_writes(s, out);
                }
            }
            StmtKind::Loop { b, r, .. } => {
                for s in b {
                    self.collect_core_writes(s, out);
                }
                for s in r {
                    self.collect_core_writes(s, out);
                }
            }
            StmtKind::Call(p) | StmtKind::Uncall(p) => {
                if p.text != MAIN
                    && let Some(&dst) = self.by_name.get(p.text.as_str())
                {
                    out.callee.extend(self.writes[dst].globals.iter().copied());
                }
            }
        }
    }
}

fn collect_expr_reads<'a>(e: &'a Expr, out: &mut Vec<&'a str>, seen: &mut HashSet<&'a str>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => {
            if seen.insert(x.text.as_str()) {
                out.push(x.text.as_str());
            }
        }
        ExprKind::Bin(_, a, b) => {
            collect_expr_reads(a, out, seen);
            collect_expr_reads(b, out, seen);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => collect_expr_reads(a, out, seen),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| collect_expr_reads(a, out, seen)),
    }
}
