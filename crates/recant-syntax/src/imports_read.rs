use crate::arrays::{ArrayLayout, ParamKind};
use crate::engine::Cst;
use crate::imports_load::LoadedModule;
use crate::imports_span::anchor;
use crate::params::RawProc;
use crate::read::Reader;
use crate::scoped::Locals;
use crate::specialize::check_template_body;
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

#[allow(clippy::too_many_arguments)]
pub(super) fn read_one_imported(
    root: &Reader<'_>,
    layout: &mut ArrayLayout,
    mod_idx: usize,
    m: &LoadedModule,
    proc_cst: &Cst,
    program_has_arrays: bool,
    root_proc_names: &HashSet<String>,
    shared_taken: &mut HashSet<String>,
    imported_slots: &mut Vec<Name>,
    imported_structs: &mut StructLayout,
    unanchored_imported: &mut Vec<(usize, RawProc)>,
    imported_effects: &mut HashMap<String, crate::effects::ProcEffects>,
    imported_simd: &mut crate::ed2027_simd::SimdRegistry,
    imported_suppressed: &mut HashSet<String>,
    errors: &mut Vec<Diagnostic>,
    had_import_errors: &mut bool,
) {
    let mut mod_errors = Vec::new();
    let sub = Reader::new(&m.tokens);
    sub.has_arrays.set(program_has_arrays);
    let mut locals = Locals::new(&HashMap::new(), m.visible_layout.clone());
    locals
        .simd
        .fields
        .extend(imported_simd.fields.iter().cloned());
    crate::ed2027_simd::collect_decls(
        &m.cst,
        &m.tokens,
        &locals.structs,
        &mut locals.simd,
        &mut mod_errors,
    );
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
    imported_simd
        .proc_params
        .extend(locals_done.simd.proc_params.clone());
    imported_simd.fields.extend(locals_done.simd.fields.clone());
    imported_simd.locals.extend(locals_done.simd.locals.clone());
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
        imported_effects.extend(sub.proc_effects.take());
        unanchored_imported.push((mod_idx, raw));
    }
}
