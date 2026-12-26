use crate::imports_load::LoadedModule;
use crate::imports_span::anchor;
use crate::structs::StructLayout;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

pub(crate) fn merge_exports(
    mod_idx: usize,
    m: &LoadedModule,
    target: &mut StructLayout,
    origins: &mut HashMap<String, String>,
    reported_dups: &mut HashSet<(usize, String)>,
    errors: &mut Vec<Diagnostic>,
) {
    if m.prefix.is_empty() && m.exports.contains("_") {
        target.bound_underscore = true;
    }
    for name in &m.own_const_fns {
        if let Some(previous) = origins.get(name) {
            if reported_dups.insert((mod_idx, name.clone())) {
                errors.push(Diagnostic::new(
                    Code::Duplicate,
                    m.root_span,
                    format!("const fn {name} is already imported from {previous}"),
                ));
            }
        } else if let Some(function) = m.visible_layout.const_fns.get(name) {
            origins.insert(name.clone(), m.display.clone());
            let mut exported = function.clone();
            if crate::visibility::is_pub_module(mod_idx) && !exported.is_pub {
                exported.private_from = Some(m.display.clone());
            }
            target.const_fns.insert(name.clone(), exported);
        }
    }
    target
        .record_lengths
        .extend(m.visible_layout.record_lengths.clone());
    target
        .tuple_keys
        .extend(m.visible_layout.tuple_keys.clone());
    for (name, def) in &m.visible_layout.types {
        if crate::record_arrays::parts(name).is_some() || name.starts_with('(') {
            target
                .types
                .entry(name.clone())
                .or_insert_with(|| def.clone());
        }
    }
    for (name, alias) in &m.own_aliases {
        if let Some(previous) = origins.get(name) {
            if reported_dups.insert((mod_idx, name.clone())) {
                errors.push(Diagnostic::new(
                    Code::Duplicate,
                    m.root_span,
                    format!("type alias {name} is already imported from {previous}"),
                ));
            }
        } else {
            origins.insert(name.clone(), m.display.clone());
            target.aliases.insert(name.clone(), alias.imported());
        }
    }
    for (name, val, span) in &m.own_consts {
        if let Some(prev) = origins.get(name) {
            if reported_dups.insert((mod_idx, name.clone())) {
                let d = Diagnostic::new(
                    Code::Duplicate,
                    *span,
                    format!("const `{name}` is already imported from `{prev}`"),
                );
                errors.push(anchor(d, &m.display, &m.src, m.root_span));
            }
        } else {
            origins.insert(name.clone(), m.display.clone());
            target.consts.insert(name.clone(), val.clone());
        }
    }
    for name in &m.own_bad_consts {
        target.bad_consts.insert(name.clone());
    }
    for (name, def, span) in &m.own_types {
        if let Some(prev) = origins.get(name) {
            if reported_dups.insert((mod_idx, name.clone())) {
                let d = Diagnostic::new(
                    Code::Duplicate,
                    *span,
                    format!("struct type `{name}` is already imported from `{prev}`"),
                );
                errors.push(anchor(d, &m.display, &m.src, m.root_span));
            }
        } else {
            origins.insert(name.clone(), m.display.clone());
            target.types.insert(name.clone(), def.clone());
        }
    }
    for name in &m.own_bad_types {
        target.bad_types.insert(name.clone());
    }
}
