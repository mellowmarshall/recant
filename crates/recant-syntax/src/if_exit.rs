//! Static verification of omitted `fi` exit assertions on `if` statements
//! (`if c then t [else f] fi`, issue #1053).
//!
//! When an `if` omits its trailing exit assertion `d`, the front end reuses
//! the entry condition `c` (`fi c`) with zero extra ancillae, provided no
//! variable or struct field read by `c` is modified directly or transitively
//! by either branch. If a branch modifies a variable read by `c`, this pass
//! reports [`Code::IfConditionWrite`] (`R-WF-026`, Law L1).

use crate::arrays::ArrayAccessKind;
use crate::params::{RawProc, RawStmt, VarKind};
use crate::structs::StructLayout;
use recant_ast::ast::{Expr, ExprKind, Name, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// Transitive value-write summary for one procedure.
#[derive(Default)]
struct ProcWrites {
    /// Concrete store names (globals, lowered global struct fields `s__f`, and
    /// local slots) written directly or transitively by the procedure.
    globals: HashSet<String>,
    /// Parameter writes: `(param_idx, None)` for a scalar parameter, or
    /// `(param_idx, Some(field))` for a field of a struct parameter.
    param_fields: HashSet<(usize, Option<String>)>,
}

pub(crate) fn resolve_withs(
    procs: &mut [RawProc],
    from: usize,
    structs: &StructLayout,
    slots: &mut Vec<Name>,
    anchor: Option<&dyn Fn(usize) -> Span>,
    report: &mut dyn FnMut(usize, Diagnostic),
) {
    if !procs
        .iter()
        .skip(from)
        .any(|p| crate::branch_tokens::has_pending(&p.body))
    {
        return;
    }
    let originals = procs.to_vec();
    let by_name = index_procs(&originals);
    let param_maps = build_param_maps(&originals);
    let writes = compute_writes(&originals, &param_maps, &by_name, structs);
    for (i, proc) in procs.iter_mut().enumerate().skip(from) {
        let mut mutates = |c: &Expr, t: &[RawStmt], f: &[RawStmt], span| {
            check_omitted_fi(
                c,
                t,
                f,
                span,
                &param_maps[i],
                structs,
                &by_name,
                &originals,
                &writes,
            )
            .is_some()
        };
        let before = slots.len();
        crate::branch_tokens::resolve(proc, slots, &mut mutates, &mut |d| report(i, d));
        if let Some(span_of) = anchor {
            let root = span_of(i);
            for slot in &mut slots[before..] {
                slot.span = root;
            }
        }
    }
}

/// Check omitted `fi` assertions in `procs[check_from..]`, using the full
/// procedure slice `procs` to compute transitive call writes.
pub(crate) fn check_from(
    procs: &[RawProc],
    check_from: usize,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let by_name = index_procs(procs);
    let param_maps = build_param_maps(procs);
    let writes = compute_writes(procs, &param_maps, &by_name, structs);
    for (p, pmap) in procs.iter().zip(&param_maps).skip(check_from) {
        check_body(&p.body, pmap, structs, &by_name, procs, &writes, errors);
    }
}

/// Check omitted `fi` assertions in unanchored imported procedures before
/// span re-anchoring, returning `(proc_idx, diagnostic)` pairs.
pub(crate) fn check_imported(
    procs: &[RawProc],
    structs: &StructLayout,
) -> Vec<(usize, Diagnostic)> {
    let by_name = index_procs(procs);
    let param_maps = build_param_maps(procs);
    let writes = compute_writes(procs, &param_maps, &by_name, structs);
    let mut out = Vec::new();
    for (i, (p, pmap)) in procs.iter().zip(&param_maps).enumerate() {
        let mut proc_errs = Vec::new();
        check_body(
            &p.body,
            pmap,
            structs,
            &by_name,
            procs,
            &writes,
            &mut proc_errs,
        );
        for d in proc_errs {
            out.push((i, d));
        }
    }
    out
}

fn index_procs(procs: &[RawProc]) -> HashMap<&str, usize> {
    let mut by_name = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        by_name.entry(p.name.text.as_str()).or_insert(i);
    }
    by_name
}

fn build_param_maps(procs: &[RawProc]) -> Vec<HashMap<&str, usize>> {
    procs
        .iter()
        .map(|p| {
            p.params
                .iter()
                .enumerate()
                .map(|(k, param)| (param.name.text.as_str(), k))
                .collect()
        })
        .collect()
}

fn compute_writes(
    procs: &[RawProc],
    param_maps: &[HashMap<&str, usize>],
    by_name: &HashMap<&str, usize>,
    structs: &StructLayout,
) -> Vec<ProcWrites> {
    let mut writes: Vec<ProcWrites> = (0..procs.len()).map(|_| ProcWrites::default()).collect();
    loop {
        let mut changed = false;
        for (i, p) in procs.iter().enumerate() {
            let mut direct_written = HashSet::new();
            let mut callee_globals = HashSet::new();
            collect_body_writes(
                &p.body,
                structs,
                by_name,
                procs,
                &writes,
                &mut direct_written,
                &mut callee_globals,
            );
            let pmap = &param_maps[i];
            for name in direct_written {
                if let Some(&k) = pmap.get(name.as_str()) {
                    changed |= writes[i].param_fields.insert((k, None));
                } else if let Some((base, field)) = name.split_once('.')
                    && let Some(&k) = pmap.get(base)
                {
                    changed |= writes[i].param_fields.insert((k, Some(field.to_string())));
                } else {
                    changed |= writes[i].globals.insert(name);
                }
            }
            for name in callee_globals {
                changed |= writes[i].globals.insert(name);
            }
        }
        if !changed {
            break;
        }
    }
    writes
}

fn check_body(
    body: &[RawStmt],
    pmap: &HashMap<&str, usize>,
    structs: &StructLayout,
    by_name: &HashMap<&str, usize>,
    procs: &[RawProc],
    writes: &[ProcWrites],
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
                if (d.is_none() || *for_bounds)
                    && let Some(mut d) =
                        check_omitted_fi(c, t, f, *fi_span, pmap, structs, by_name, procs, writes)
                {
                    if *for_bounds {
                        d.code = Code::ForBounds;
                        d.message =
                            "the loop body must not write a variable read by its bounds".into();
                    }
                    errors.push(d);
                }
                check_body(t, pmap, structs, by_name, procs, writes, errors);
                check_body(f, pmap, structs, by_name, procs, writes, errors);
            }
            RawStmt::Loop { b, r, .. } => {
                check_body(b, pmap, structs, by_name, procs, writes, errors);
                check_body(r, pmap, structs, by_name, procs, writes, errors);
            }
            RawStmt::Core(_) | RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } => {}
            RawStmt::PendingWith(_) => unreachable!("with already resolved"),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_omitted_fi(
    c: &Expr,
    t: &[RawStmt],
    f: &[RawStmt],
    fi_span: Span,
    pmap: &HashMap<&str, usize>,
    structs: &StructLayout,
    by_name: &HashMap<&str, usize>,
    procs: &[RawProc],
    writes: &[ProcWrites],
) -> Option<Diagnostic> {
    let mut reads = Vec::new();
    let mut seen_reads = HashSet::new();
    collect_expr_reads(c, &mut reads, &mut seen_reads);
    if reads.is_empty() {
        return None;
    }
    let mut direct_t = HashSet::new();
    let mut callee_t = HashSet::new();
    let mut direct_f = HashSet::new();
    let mut callee_f = HashSet::new();
    collect_body_writes(
        t,
        structs,
        by_name,
        procs,
        writes,
        &mut direct_t,
        &mut callee_t,
    );
    collect_body_writes(
        f,
        structs,
        by_name,
        procs,
        writes,
        &mut direct_f,
        &mut callee_f,
    );

    let mut modified_t = false;
    let mut modified_f = false;
    let mut hits = Vec::new();
    for var in reads {
        let is_param = pmap.contains_key(var.as_str())
            || var
                .split_once('.')
                .is_some_and(|(base, _)| pmap.contains_key(base));
        let in_t = direct_t.contains(&var) || (!is_param && callee_t.contains(&var));
        let in_f = direct_f.contains(&var) || (!is_param && callee_f.contains(&var));
        if in_t || in_f {
            modified_t |= in_t;
            modified_f |= in_f;
            let disp = structs
                .field_display
                .get(&var)
                .or_else(|| structs.slot_display.get(&var))
                .map_or(var.as_str(), String::as_str);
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

fn collect_expr_reads(e: &Expr, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => {
            if seen.insert(x.text.clone()) {
                out.push(x.text.clone());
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

fn collect_body_writes(
    body: &[RawStmt],
    structs: &StructLayout,
    by_name: &HashMap<&str, usize>,
    procs: &[RawProc],
    writes: &[ProcWrites],
    direct: &mut HashSet<String>,
    callee_globals: &mut HashSet<String>,
) {
    for s in body {
        match s {
            RawStmt::PendingWith(w) => {
                for body in [&w.block.setup, &w.block.body] {
                    collect_body_writes(
                        body,
                        structs,
                        by_name,
                        procs,
                        writes,
                        direct,
                        callee_globals,
                    );
                }
            }
            RawStmt::Core(st) => {
                collect_core_writes(st, by_name, writes, direct, callee_globals);
            }
            RawStmt::If { t, f, .. } => {
                collect_body_writes(t, structs, by_name, procs, writes, direct, callee_globals);
                collect_body_writes(f, structs, by_name, procs, writes, direct, callee_globals);
            }
            RawStmt::Loop { b, r, .. } => {
                collect_body_writes(b, structs, by_name, procs, writes, direct, callee_globals);
                collect_body_writes(r, structs, by_name, procs, writes, direct, callee_globals);
            }
            RawStmt::ArrayAccess { kind, .. } => match kind {
                ArrayAccessKind::Mem { x, .. } | ArrayAccessKind::Counted { x, .. } => {
                    direct.insert(x.text.clone());
                }
                ArrayAccessKind::Update { slot, .. } => {
                    direct.insert(slot.text.clone());
                }
            },
            RawStmt::Call { proc, args, .. } => {
                if proc.text == MAIN {
                    continue;
                }
                let Some(&dst) = by_name.get(proc.text.as_str()) else {
                    continue;
                };
                callee_globals.extend(writes[dst].globals.iter().cloned());
                if args.len() != procs[dst].params.len() {
                    continue;
                }
                for (k, field_opt) in &writes[dst].param_fields {
                    let arg = &args[*k];
                    match (field_opt, &arg.kind) {
                        (
                            None,
                            VarKind::Global(_)
                            | VarKind::GlobalField(_)
                            | VarKind::Local { .. }
                            | VarKind::Param(_)
                            | VarKind::ParamField(_),
                        ) => {
                            direct.insert(arg.name.text.clone());
                        }
                        (Some(field), VarKind::GlobalStruct(_)) => {
                            if let Some(slot) = structs
                                .instances
                                .get(&arg.name.text)
                                .and_then(|inst| inst.scalars.get(field))
                            {
                                direct.insert(slot.clone());
                            }
                        }
                        (Some(field), VarKind::StructParam(_))
                            if structs.payloads.contains(&arg.name.text) =>
                        {
                            if let Some(slot) = structs
                                .instances
                                .get(&arg.name.text)
                                .and_then(|inst| inst.scalars.get(field))
                            {
                                direct.insert(slot.clone());
                            }
                        }
                        (Some(field), VarKind::StructParam(_)) => {
                            direct.insert(format!("{}.{field}", arg.name.text));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn collect_core_writes(
    st: &Stmt,
    by_name: &HashMap<&str, usize>,
    writes: &[ProcWrites],
    direct: &mut HashSet<String>,
    callee_globals: &mut HashSet<String>,
) {
    match &st.kind {
        StmtKind::Skip | StmtKind::Park { .. } | StmtKind::Wake { .. } | StmtKind::OutCommit(_) => {
        }
        StmtKind::Update { x, .. }
        | StmtKind::Mem { x, .. }
        | StmtKind::Burn(x)
        | StmtKind::InExch(x)
        | StmtKind::InEnd(x) => {
            direct.insert(x.text.clone());
        }
        StmtKind::Swap(x, y) => {
            direct.insert(x.text.clone());
            direct.insert(y.text.clone());
        }
        StmtKind::If { t, f, .. } => {
            for s in t {
                collect_core_writes(s, by_name, writes, direct, callee_globals);
            }
            for s in f {
                collect_core_writes(s, by_name, writes, direct, callee_globals);
            }
        }
        StmtKind::Loop { b, r, .. } => {
            for s in b {
                collect_core_writes(s, by_name, writes, direct, callee_globals);
            }
            for s in r {
                collect_core_writes(s, by_name, writes, direct, callee_globals);
            }
        }
        StmtKind::Call(p) | StmtKind::Uncall(p) => {
            if p.text != MAIN
                && let Some(&dst) = by_name.get(p.text.as_str())
            {
                callee_globals.extend(writes[dst].globals.iter().cloned());
            }
        }
    }
}
