#![doc = "Topological declaration and export resolution for loaded imported modules."]

use crate::grammar::Rule;
use crate::imports_exports::merge_exports;
use crate::imports_load::LoadedModule;
use crate::imports_span::anchor;
use crate::read::Reader;
use crate::read_decl::header_kids;
use crate::structs::{self, StructLayout, TopDecl};
use recant_ast::diag::Diagnostic;
use std::collections::{HashMap, HashSet};

#[doc = "Resolve each imported module's own `const` and `struct` type definitions in topological order and merge all exports into the root's initial layout."]
pub(crate) fn resolve_module_decls(
    modules: &mut [LoadedModule],
    errors: &mut Vec<Diagnostic>,
) -> StructLayout {
    let mut reported_dups: HashSet<(usize, String)> = HashSet::new();
    for i in 0..modules.len() {
        let mut closure = HashSet::new();
        closure.insert(i);
        let deps = modules[i].deps.clone();
        for d in &deps {
            closure.extend(modules[*d].closure.iter().copied());
        }
        let mut ordered_deps: Vec<usize> = closure.iter().copied().filter(|&id| id != i).collect();
        ordered_deps.sort_unstable();

        let mut base = StructLayout::default();
        let mut origins: HashMap<String, String> = HashMap::new();
        let mut mod_errors = Vec::new();
        for &dep in &ordered_deps {
            merge_exports(
                dep,
                &modules[dep],
                &mut base,
                &mut origins,
                &mut reported_dups,
                &mut mod_errors,
            );
        }

        let module = &mut modules[i];
        let aliases =
            match crate::type_alias::prepare(&mut module.cst, &mut module.tokens, &mut base) {
                Ok(aliases) => aliases,
                Err(d) => {
                    errors.push(anchor(d, &module.display, &module.src, module.root_span));
                    continue;
                }
            };
        module.own_aliases = aliases
            .iter()
            .filter(|(name, _)| !base.aliases.contains_key(*name))
            .map(|(n, a)| (n.clone(), a.clone()))
            .collect();
        base.aliases = aliases;
        let reader = Reader::new(&modules[i].tokens);
        let mut module_decls = Vec::new();
        for d in header_kids(&modules[i].cst, Rule::Declaration) {
            match reader.top_decl(d) {
                Ok(td) => module_decls.push(td),
                Err(err) => mod_errors.push(err),
            }
        }
        if !module_decls
            .iter()
            .any(|d| matches!(d, TopDecl::ConstAssert(_)))
        {
            module_decls.retain(|d| {
                matches!(
                    d,
                    TopDecl::ConstFunction(_)
                        | TopDecl::Const { .. }
                        | TopDecl::StructDef { .. }
                        | TopDecl::EnumDef { .. }
                )
            });
        }
        let reserved = HashSet::new();
        let pre_consts: HashSet<String> = base.consts.keys().cloned().collect();
        let pre_bad: HashSet<String> = base.bad_consts.iter().cloned().collect();
        let pre_types: HashSet<String> = base.types.keys().cloned().collect();
        let pre_bad_types: HashSet<String> = base.bad_types.iter().cloned().collect();
        let (_, _, mut layout) =
            structs::build_decls(&module_decls, &reserved, base, &mut mod_errors);
        crate::const_word::validate_aliases(&layout, &mut mod_errors);
        crate::record_arrays::prepare_params(
            &modules[i].cst,
            &modules[i].tokens,
            &mut layout,
            &mut mod_errors,
        );

        let mut own_consts = Vec::new();
        let mut own_bad_consts = Vec::new();
        let mut own_types = Vec::new();
        let mut own_bad_types = Vec::new();
        for decl in &module_decls {
            match decl {
                TopDecl::Const { name, .. } => {
                    if !pre_consts.contains(&name.text)
                        && let Some(val) = layout.consts.get(&name.text)
                    {
                        own_consts.push((name.text.clone(), val.clone(), name.span));
                    } else if !pre_bad.contains(&name.text)
                        && layout.bad_consts.contains(&name.text)
                    {
                        own_bad_consts.push(name.text.clone());
                    }
                }
                TopDecl::StructDef { name, .. } | TopDecl::EnumDef { name, .. } => {
                    if !pre_types.contains(&name.text)
                        && let Some(def) = layout.types.get(&name.text)
                    {
                        own_types.push((name.text.clone(), def.clone(), name.span));
                    } else if !pre_bad_types.contains(&name.text)
                        && layout.bad_types.contains(&name.text)
                    {
                        own_bad_types.push(name.text.clone());
                    }
                }
                _ => {}
            }
        }

        let display = modules[i].display.clone();
        let src = modules[i].src.clone();
        let root_span = modules[i].root_span;
        for err in mod_errors {
            if err.span == root_span && err.message.starts_with("in imported file ") {
                errors.push(err);
            } else {
                errors.push(anchor(err, &display, &src, root_span));
            }
        }
        modules[i].closure = closure;
        modules[i].own_const_fns = module_decls
            .iter()
            .filter_map(|d| {
                if let TopDecl::ConstFunction(f) = d {
                    Some(f.name.text.clone())
                } else {
                    None
                }
            })
            .collect();
        modules[i].own_consts = own_consts;
        modules[i].own_bad_consts = own_bad_consts;
        modules[i].own_types = own_types;
        modules[i].own_bad_types = own_bad_types;
        let environment = std::sync::Arc::new(layout.clone());
        for function in layout.const_fns.values_mut() {
            if function.environment.is_none() {
                function.environment = Some(environment.clone());
            }
        }
        modules[i].visible_layout = layout;
    }

    let mut root_initial = StructLayout::default();
    let mut origins = HashMap::new();
    for (idx, m) in modules.iter().enumerate() {
        merge_exports(
            idx,
            m,
            &mut root_initial,
            &mut origins,
            &mut reported_dups,
            errors,
        );
    }
    root_initial
}
