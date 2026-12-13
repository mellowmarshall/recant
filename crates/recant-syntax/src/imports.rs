//! Multi-file `import "path.rc"` assembly for `recant-syntax` (#1023).
//!
//! Filesystem graph loading and topological `const`/`struct` export resolution
//! live in [`crate::imports_load`]. This module indexes imported non-`main`
//! procedures, prunes to procedures reachable from the root file (enforcing
//! per-module callee visibility), reads each reachable imported procedure in
//! lexical isolation from the importer's store variables, anchors imported AST
//! spans onto the root `import` directive, and hands the merged program to
//! [`Reader::finish_program`].

use crate::arrays::ParamKind;
use crate::engine::Cst;
use crate::file_context::FileContext;
use crate::grammar::Rule;
use crate::imports_load::{LoadedModule, load_graph_snapshot, resolve_module_decls};
use crate::imports_span::{anchor, reanchor_proc};
use crate::lexer::Token;
use crate::params::{self, RawProc};
use crate::read::{Reader, kids};
use crate::read_decl::{header_kids, proc_has_array_param};
use crate::scoped::Locals;
use crate::specialize::check_template_body;
use crate::structs::{self, StructLayout, TopDecl};
use recant_ast::ast::{Name, Program};
use recant_ast::check::MAIN;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet, VecDeque};

/// One non-`main` procedure defined in an imported module.
struct ImportedProc<'a> {
    mod_idx: usize,
    cst: &'a Cst,
    name_span: Span,
}

/// Collect direct `call`/`uncall` callee names inside a procedure CST.
fn collect_cst_callees(n: &Cst, toks: &[Token], out: &mut Vec<(String, Span)>) {
    if matches!(n.rule, Rule::CallStatement | Rule::UncallStatement) {
        if let Some(id) = kids(n, Rule::Identifier).first()
            && let Ok(t) = Reader::new(toks).name(id)
        {
            out.push((t.text, t.span));
        }
        return;
    }
    for k in &n.kids {
        collect_cst_callees(k, toks, out);
    }
}

/// Build a full [`Program`] for root CST `root_cst` that contains `import`s.
pub(crate) fn build_program(
    root: &Reader<'_>,
    root_cst: &Cst,
    root_imports: &[crate::imports_alias::Import],
    file: &FileContext<'_>,
) -> Result<Program, Vec<Diagnostic>> {
    build_program_inner(root, root_cst, root_imports, file).map_err(|mut ds| {
        for d in &mut ds {
            d.message = crate::imports_span::strip_private_scope(&d.message);
        }
        ds
    })
}

fn build_program_inner(
    root: &Reader<'_>,
    root_cst: &Cst,
    root_imports: &[crate::imports_alias::Import],
    file: &FileContext<'_>,
) -> Result<Program, Vec<Diagnostic>> {
    crate::imports_alias::check(root_cst, root.toks, root_imports).map_err(|d| vec![d])?;
    let (mut modules, mut errors, snap) = load_graph_snapshot(file, root_imports);
    root.contracts.borrow_mut().imported_sources = snap;
    if errors.iter().any(|d| d.code == Code::UnknownEdition) {
        return Err(recant_ast::diag::sorted_unique(errors));
    }
    let mut tokens = root.toks.to_vec();
    let mut tree = root_cst.clone();
    let doc_types = crate::doc_surface::generic_names(file.capture_doc, &tree, &tokens, &modules);
    crate::const_generic_types::prepare(&mut tree, &mut tokens, &mut modules)?;
    crate::const_generic_impls::lower_modules(&mut tree, &mut tokens, &mut modules)?;
    let mut initial_layout = resolve_module_decls(&mut modules, &mut errors);
    initial_layout.aliases =
        crate::type_alias::prepare(&mut tree, &mut tokens, &mut initial_layout)
            .map_err(|d| vec![d])?;
    let host = crate::host_layout::capture(Some(file), &tokens, &tree, &initial_layout, &modules);
    crate::method_calls::prepare(&mut tree, &mut tokens, &initial_layout, &mut modules)?;
    crate::const_generics::prepare(&mut tree, &mut tokens, &mut initial_layout, &mut modules)?;
    let reader = Reader::with_doc(&tokens, file.capture_doc, doc_types);
    let result = build_loaded(&reader, &tree, modules, initial_layout, errors);
    let snap = root.contracts.borrow().imported_sources.clone();
    root.contracts
        .replace(reader.contracts.take().with_parsed(snap, host));
    result
}

fn build_loaded(
    root: &Reader<'_>,
    root_cst: &Cst,
    modules: Vec<LoadedModule>,
    initial_layout: StructLayout,
    mut errors: Vec<Diagnostic>,
) -> Result<Program, Vec<Diagnostic>> {
    let (imported_index, proc_origins) = index_imported_procs(&modules, &mut errors);
    let root_proc_csts = kids(root_cst, Rule::Procedure);
    let root_proc_names =
        collect_root_proc_names(root, &root_proc_csts, &proc_origins, &mut errors);

    let reachable = find_reachable_procs(
        root,
        &root_proc_csts,
        &root_proc_names,
        &modules,
        &imported_index,
        &mut errors,
    );

    // Reserve all root + reachable imported parameter names before building root decls.
    let mut reserved = root
        .collect_param_names(&root_proc_csts)
        .map_err(|d| vec![d])?;
    let mut has_imported_array_param = false;
    for pname in &reachable {
        let ip = &imported_index[pname];
        let m = &modules[ip.mod_idx];
        has_imported_array_param |= proc_has_array_param(ip.cst, &m.tokens, &m.visible_layout);
        let sub = Reader::new(&m.tokens);
        if let Ok(names) = sub.collect_param_names(&[ip.cst]) {
            reserved.extend(names);
        }
    }

    let root_decls: Vec<TopDecl> = header_kids(root_cst, Rule::Declaration)
        .into_iter()
        .map(|d| root.top_decl(d))
        .collect::<Result<_, _>>()
        .map_err(|d| vec![d])?;
    let (vars, mut layout, mut struct_layout) =
        structs::build_decls(&root_decls, &reserved, initial_layout, &mut errors);
    crate::const_word::validate_aliases(&struct_layout, &mut errors);
    let program_has_arrays = !layout.arrays.is_empty()
        || has_imported_array_param
        || root_proc_csts
            .iter()
            .any(|p| proc_has_array_param(p, root.toks, &struct_layout));
    root.contracts.borrow_mut().declared = vars.len();
    root.has_arrays.set(program_has_arrays);

    let mut shared_taken: HashSet<String> = HashSet::new();
    shared_taken.extend(vars.iter().map(|v| v.text.clone()));
    shared_taken.extend(layout.arrays.keys().cloned());
    shared_taken.extend(struct_layout.consts.keys().cloned());
    shared_taken.extend(struct_layout.types.keys().cloned());
    shared_taken.extend(struct_layout.instances.keys().cloned());

    let mut imported_slots: Vec<Name> = Vec::new();
    let mut imported_structs = StructLayout::default();
    let mut unanchored_imported: Vec<(usize, RawProc)> = Vec::new();
    let mut imported_suppressed: HashSet<String> = HashSet::new();
    let mut had_import_errors = !errors.is_empty();
    for pname in &reachable {
        let ip = &imported_index[pname];
        let m = &modules[ip.mod_idx];
        let collision = if struct_layout.aliases.contains_key(pname) {
            Some("type alias")
        } else if struct_layout.consts.contains_key(pname)
            || struct_layout.bad_consts.contains(pname)
        {
            Some("const")
        } else if struct_layout.types.contains_key(pname) || struct_layout.bad_types.contains(pname)
        {
            Some("struct type")
        } else {
            None
        };
        if let Some(what) = collision {
            had_import_errors = true;
            let d = Diagnostic::new(
                Code::Duplicate,
                ip.name_span,
                format!("procedure `{pname}` has the name of a declared {what}"),
            );
            errors.push(anchor(d, &m.display, &m.src, m.root_span));
        }
        read_one_imported(
            root,
            &mut layout,
            ip.mod_idx,
            m,
            ip.cst,
            program_has_arrays,
            &root_proc_names,
            &mut shared_taken,
            &mut imported_slots,
            &mut imported_structs,
            &mut unanchored_imported,
            &mut imported_suppressed,
            &mut errors,
            &mut had_import_errors,
        );
    }

    // Check imported procedure calls (arity, kind, size, L2 aliasing, index
    // writes, parameter recursion) before re-anchoring spans so diagnostics
    // carry the imported file's exact path and line:column.
    let imported_layout = crate::imports_payloads::checked(&struct_layout, &imported_structs);
    let mut check_raw: Vec<RawProc> = unanchored_imported.iter().map(|(_, p)| p.clone()).collect();
    let anchor_slot = |idx: usize| modules[unanchored_imported[idx].0].root_span;
    crate::if_exit::resolve_withs(
        &mut check_raw,
        0,
        &imported_layout,
        &mut imported_slots,
        Some(&anchor_slot),
        &mut |idx, d| {
            had_import_errors = true;
            let m = &modules[unanchored_imported[idx].0];
            errors.push(anchor(d, &m.display, &m.src, m.root_span));
        },
    );
    for (idx, d) in params::check_imported(
        &imported_slots,
        &imported_layout,
        &imported_suppressed,
        &check_raw,
    ) {
        had_import_errors = true;
        let m = &modules[unanchored_imported[idx].0];
        errors.push(anchor(d, &m.display, &m.src, m.root_span));
    }
    let imported_slot_names: HashSet<&str> =
        imported_slots.iter().map(|s| s.text.as_str()).collect();
    for (idx, d) in crate::if_exit::check_imported(&check_raw, &imported_layout) {
        had_import_errors = true;
        let m = &modules[unanchored_imported[idx].0];
        errors.push(anchor(d, &m.display, &m.src, m.root_span));
    }
    for (idx, d) in
        crate::with_uncompute::check_imported(&check_raw, &imported_layout, &imported_slot_names)
    {
        had_import_errors = true;
        let m = &modules[unanchored_imported[idx].0];
        errors.push(anchor(d, &m.display, &m.src, m.root_span));
    }
    let mut imported_procs: Vec<RawProc> = Vec::with_capacity(unanchored_imported.len());
    for ((mod_idx, _), mut raw) in unanchored_imported.into_iter().zip(check_raw) {
        reanchor_proc(&mut raw, modules[mod_idx].root_span);
        imported_procs.push(raw);
    }

    let secret = crate::secret::globals(&root_decls, &struct_layout);
    crate::imports_payloads::merge(&mut struct_layout, &imported_structs);
    let mut root_locals = Locals::new(&layout.arrays, struct_layout);
    root_locals.secret = secret;
    root_locals.reserve_taken(shared_taken);
    root_locals.reserve_foreign_slots(imported_slots.iter().map(|s| s.text.clone()));
    root.locals.replace(root_locals);
    let mut root_procs = Vec::with_capacity(root_proc_csts.len());
    for p in root_proc_csts {
        let raw = root.read_proc(p, true, &mut errors).map_err(|d| vec![d])?;
        root_procs.push(raw);
    }
    root.locals.borrow_mut().append_local_arrays(&mut layout);
    let (root_slots, struct_layout, mut suppressed, loc_errs) = root.locals.take().finish();
    errors.extend(loc_errs);
    suppressed.extend(imported_suppressed);
    if had_import_errors {
        return Err(recant_ast::diag::sorted_unique(errors));
    }

    let mut all_slots = imported_slots;
    all_slots.extend(root_slots);
    let imported_count = imported_procs.len();
    let mut all_procs = imported_procs;
    all_procs.extend(root_procs);

    root.finish_program(
        vars,
        all_slots,
        layout,
        struct_layout,
        suppressed,
        all_procs,
        imported_count,
        root.span(root_cst),
        errors,
    )
}

fn index_imported_procs<'a>(
    modules: &'a [LoadedModule],
    errors: &mut Vec<Diagnostic>,
) -> (HashMap<String, ImportedProc<'a>>, HashMap<String, String>) {
    let mut index = HashMap::new();
    let mut origins: HashMap<String, String> = HashMap::new();
    for (mod_idx, m) in modules.iter().enumerate() {
        let reader = Reader::new(&m.tokens);
        for p in kids(&m.cst, Rule::Procedure) {
            let Some(id_cst) = kids(p, Rule::Identifier).into_iter().next() else {
                continue;
            };
            let Ok(name) = reader.name(id_cst) else {
                continue;
            };
            if name.text == MAIN {
                continue;
            }
            if let Some(prev) = origins.get(&name.text) {
                let msg = if prev == &m.display {
                    format!("procedure `{}` is declared twice", name.text)
                } else {
                    format!(
                        "procedure `{}` is already imported from `{prev}`",
                        name.text
                    )
                };
                let d = Diagnostic::new(Code::Duplicate, name.span, msg);
                errors.push(anchor(d, &m.display, &m.src, m.root_span));
            } else {
                origins.insert(name.text.clone(), m.display.clone());
                index.insert(
                    name.text.clone(),
                    ImportedProc {
                        mod_idx,
                        cst: p,
                        name_span: name.span,
                    },
                );
            }
        }
    }
    (index, origins)
}

fn collect_root_proc_names(
    root: &Reader<'_>,
    root_proc_csts: &[&Cst],
    proc_origins: &HashMap<String, String>,
    errors: &mut Vec<Diagnostic>,
) -> HashSet<String> {
    let mut names = HashSet::new();
    for p in root_proc_csts {
        if let Some(id_cst) = kids(p, Rule::Identifier).into_iter().next()
            && let Ok(name) = root.name(id_cst)
        {
            if let Some(prev) = proc_origins.get(&name.text) {
                errors.push(Diagnostic::new(
                    Code::Duplicate,
                    name.span,
                    format!(
                        "procedure `{}` is already imported from `{prev}`",
                        name.text
                    ),
                ));
            }
            names.insert(name.text);
        }
    }
    names
}

fn find_reachable_procs(
    root: &Reader<'_>,
    root_proc_csts: &[&Cst],
    root_proc_names: &HashSet<String>,
    modules: &[LoadedModule],
    imported_index: &HashMap<String, ImportedProc<'_>>,
    errors: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let mut reachable = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    for p in root_proc_csts {
        let mut callees = Vec::new();
        collect_cst_callees(p, root.toks, &mut callees);
        for (callee, _) in callees {
            if !root_proc_names.contains(&callee)
                && imported_index.contains_key(&callee)
                && seen.insert(callee.clone())
            {
                queue.push_back(callee);
            }
        }
    }
    while let Some(pname) = queue.pop_front() {
        reachable.push(pname.clone());
        let ip = &imported_index[&pname];
        let m = &modules[ip.mod_idx];
        let mut callees = Vec::new();
        collect_cst_callees(ip.cst, &m.tokens, &mut callees);
        for (callee, span) in callees {
            if callee == MAIN {
                let d = Diagnostic::new(
                    Code::UnknownProcedure,
                    span,
                    format!("`{MAIN}` is the program, not a procedure of the table (R-WF)"),
                );
                errors.push(anchor(d, &m.display, &m.src, m.root_span));
                continue;
            }
            match imported_index.get(&callee) {
                Some(target) if m.closure.contains(&target.mod_idx) => {
                    if seen.insert(callee.clone()) {
                        queue.push_back(callee);
                    }
                }
                _ => {
                    let d = Diagnostic::new(
                        Code::UnknownProcedure,
                        span,
                        format!("no procedure `{callee}` in this module or its imports (R-WF)"),
                    );
                    errors.push(anchor(d, &m.display, &m.src, m.root_span));
                }
            }
        }
    }
    reachable.sort_by_key(|name| {
        let ip = &imported_index[name];
        (ip.mod_idx, ip.name_span.start)
    });
    reachable
}

#[allow(clippy::too_many_arguments)]
fn read_one_imported(
    root: &Reader<'_>,
    layout: &mut crate::arrays::ArrayLayout,
    mod_idx: usize,
    m: &LoadedModule,
    proc_cst: &Cst,
    program_has_arrays: bool,
    root_proc_names: &HashSet<String>,
    shared_taken: &mut HashSet<String>,
    imported_slots: &mut Vec<Name>,
    imported_structs: &mut StructLayout,
    unanchored_imported: &mut Vec<(usize, RawProc)>,
    imported_suppressed: &mut HashSet<String>,
    errors: &mut Vec<Diagnostic>,
    had_import_errors: &mut bool,
) {
    let mut mod_errors = Vec::new();
    let sub = Reader::new(&m.tokens);
    sub.has_arrays.set(program_has_arrays);
    let mut locals = Locals::new(&HashMap::new(), m.visible_layout.clone());
    locals.reserve_taken(shared_taken.iter().cloned());
    sub.locals.replace(locals);
    let raw = match sub.read_proc(proc_cst, false, &mut mod_errors) {
        Ok(p) => p,
        Err(d) => {
            *had_import_errors = true;
            errors.push(anchor(d, &m.display, &m.src, m.root_span));
            return;
        }
    };
    let mut locals_done = sub.locals.take();
    locals_done.append_local_arrays(layout);
    shared_taken.extend(
        locals_done
            .local_arrays
            .iter()
            .map(|(n, _, _)| n.text.clone()),
    );
    let free_globals = locals_done.free_globals();
    let (mut slots, made, sup, mut loc_errs) = locals_done.finish();
    crate::imports_payloads::absorb(imported_structs, made, shared_taken);
    mod_errors.append(&mut loc_errs);
    let mut sup_check = sup.clone();
    for x in free_globals {
        sup_check.insert(x.text.clone());
        mod_errors.push(Diagnostic::new(
            Code::Undeclared,
            x.span,
            format!(
                "variable `{}` is not declared (imported procedures cannot access top-level store variables; pass them as parameters)",
                x.text
            ),
        ));
    }
    let mut known: HashSet<String> = slots.iter().map(|s| s.text.clone()).collect();
    for param in &raw.params {
        match &param.kind {
            ParamKind::Scalar(_) => {
                known.insert(param.name.text.clone());
            }
            ParamKind::Array { .. } | ParamKind::Slice(_) => {
                sup_check.insert(param.name.text.clone());
            }
            ParamKind::Struct {
                type_name,
                valid_type,
                ..
            } => {
                sup_check.insert(param.name.text.clone());
                if *valid_type {
                    for rel in m.visible_layout.leaf_scalars(type_name) {
                        known.insert(format!("{}.{rel}", param.name.text));
                    }
                }
            }
        }
    }
    check_template_body(&raw.body, &known, &sup_check, &mut mod_errors);

    if !mod_errors.is_empty() {
        *had_import_errors = true;
    }
    for d in mod_errors {
        errors.push(anchor(d, &m.display, &m.src, m.root_span));
    }
    for s in &mut slots {
        shared_taken.insert(s.text.clone());
        s.span = m.root_span;
    }
    imported_slots.extend(slots);
    imported_suppressed.extend(sup);
    let sub_found = sub.contracts.take();
    let mut found = root.contracts.borrow_mut();
    for mut dname in sub_found.denied {
        dname.span = m.root_span;
        if !found.denied.iter().any(|x| x.text == dname.text) {
            found.denied.push(dname);
        }
    }
    for mut b in sub_found.budgets {
        b.proc.span = m.root_span;
        b.limits.iter_mut().for_each(|l| l.span = m.root_span);
        crate::attrs::add_budget(&mut found.budgets, b);
    }
    drop(found);
    if !root_proc_names.contains(&raw.name.text) {
        unanchored_imported.push((mod_idx, raw));
    }
}
