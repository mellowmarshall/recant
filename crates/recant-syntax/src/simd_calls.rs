#![doc = "SIMD call-site compatibility checks, nested `[simd<T, N>; M]` validation, and type-alias SIMD checks."]

use crate::ed2027_simd::{SimdRegistry, is_simd_node, validate_simd};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::params::{Arg, RawProc, RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use crate::type_alias::AliasKind;
use crate::types::ScalarType;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashMap;

#[doc = "Validate a procedure array/SIMD parameter and any nested `[simd<T, N>; M]` dimensions."]
pub(crate) fn validate_array_param(
    child: &Cst,
    is_simd: bool,
    elem_ty: ScalarType,
    resolved: Option<u32>,
    reader: &Reader<'_>,
    size_span: Span,
) {
    let mut locals = reader.locals.borrow_mut();
    if is_simd {
        validate_simd(
            elem_ty,
            resolved,
            reader.span(child),
            size_span,
            &mut locals.errors,
        );
    }
    let structs = locals.structs.clone();
    validate_nested_simd(child, reader, &structs, &mut locals.errors);
}

#[doc = "Recursively validate every nested `ModernArrayType` node carrying an empty `ModernSimdType` marker."]
pub(crate) fn validate_nested_simd(
    node: &Cst,
    reader: &Reader<'_>,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    for child in &node.kids {
        if child.rule == ModernArrayType {
            if is_simd_node(child)
                && let Ok((elem_ty, size)) = reader.array_type(child)
            {
                let len = crate::structs::resolve_const(&size, structs, &mut Vec::new());
                validate_simd(elem_ty, len, reader.span(child), size.span(), errors);
            }
            validate_nested_simd(child, reader, structs, errors);
        }
    }
}

#[doc = "Validate every `AliasKind::Simd` entry (including inside `AliasKind::Array`) in `structs.aliases`."]
pub(crate) fn validate_aliases(structs: &StructLayout, errors: &mut Vec<Diagnostic>) {
    fn walk(kind: &AliasKind, structs: &StructLayout, errors: &mut Vec<Diagnostic>) {
        match kind {
            AliasKind::Simd(rule, syntax) => {
                let Some(elem_ty) = ScalarType::from_rule(*rule) else {
                    return;
                };
                let mut tokens = Vec::new();
                let tree = syntax.insert(&mut tokens, Span::default());
                let reader = Reader::new(&tokens);
                if let Ok(cw) = reader.const_word(&tree) {
                    let len = crate::structs::resolve_const(&cw, structs, &mut Vec::new());
                    validate_simd(elem_ty, len, cw.span(), cw.span(), errors);
                }
            }
            AliasKind::Array(inner, _) => walk(inner, structs, errors),
            _ => {}
        }
    }
    for alias in structs.aliases.values() {
        walk(&alias.kind, structs, errors);
    }
}

#[doc = "Walk lowered procedure bodies in `procs[from..]` and verify SIMD vs plain array compatibility at every call site."]
pub(crate) fn check_program_calls(
    procs: &[RawProc],
    from: usize,
    simd: &SimdRegistry,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    if simd.proc_params.is_empty()
        && simd.globals.is_empty()
        && simd.fields.is_empty()
        && simd.locals.is_empty()
    {
        return;
    }
    let by_name: HashMap<&str, &RawProc> =
        procs.iter().map(|p| (p.name.text.as_str(), p)).collect();
    for proc in procs.iter().skip(from) {
        check_one_proc(proc, &by_name, simd, structs, errors);
    }
}

#[doc = "Check SIMD vs plain array call compatibility across imported procedures, tagging each diagnostic with its procedure index."]
pub(crate) fn check_imported_calls(
    procs: &[RawProc],
    simd: &SimdRegistry,
    structs: &StructLayout,
) -> Vec<(usize, Diagnostic)> {
    if simd.proc_params.is_empty()
        && simd.globals.is_empty()
        && simd.fields.is_empty()
        && simd.locals.is_empty()
    {
        return Vec::new();
    }
    let by_name: HashMap<&str, &RawProc> =
        procs.iter().map(|p| (p.name.text.as_str(), p)).collect();
    let mut out = Vec::new();
    for (idx, proc) in procs.iter().enumerate() {
        let mut errs = Vec::new();
        check_one_proc(proc, &by_name, simd, structs, &mut errs);
        out.extend(errs.into_iter().map(|d| (idx, d)));
    }
    out
}

fn check_one_proc(
    proc: &RawProc,
    by_name: &HashMap<&str, &RawProc>,
    simd: &SimdRegistry,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let mut local_simd = simd.clone();
    local_simd.close_params();
    if let Some(flags) = simd.proc_params.get(&proc.name.text) {
        for (param, &is_simd) in proc.params.iter().zip(flags) {
            if is_simd {
                local_simd.params.insert(param.name.text.clone());
            }
        }
    }
    let mut struct_params = HashMap::new();
    for param in &proc.params {
        if let crate::arrays::ParamKind::Struct {
            type_name,
            valid_type: true,
            ..
        } = &param.kind
        {
            struct_params.insert(param.name.text.as_str(), type_name.as_str());
        }
    }
    check_stmts(
        &proc.body,
        by_name,
        &local_simd,
        &struct_params,
        structs,
        errors,
    );
}

fn check_stmts(
    body: &[RawStmt],
    by_name: &HashMap<&str, &RawProc>,
    simd: &SimdRegistry,
    struct_params: &HashMap<&str, &str>,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    for stmt in body {
        match stmt {
            RawStmt::Call { proc, args, .. } => {
                if let Some(callee) = by_name.get(proc.text.as_str()) {
                    for (idx, (param, arg)) in callee.params.iter().zip(args).enumerate() {
                        check_call_simd(
                            &proc.text,
                            idx,
                            &param.name.text,
                            arg,
                            simd,
                            struct_params,
                            structs,
                            errors,
                        );
                    }
                }
            }
            RawStmt::If { t, f, .. } => {
                check_stmts(t, by_name, simd, struct_params, structs, errors);
                check_stmts(f, by_name, simd, struct_params, structs, errors);
            }
            RawStmt::Loop { b, r, .. } => {
                check_stmts(b, by_name, simd, struct_params, structs, errors);
                check_stmts(r, by_name, simd, struct_params, structs, errors);
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_call_simd(
    callee: &str,
    param_idx: usize,
    param_name: &str,
    arg: &Arg,
    simd: &SimdRegistry,
    struct_params: &HashMap<&str, &str>,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let Some(flags) = simd.proc_params.get(callee) else {
        return;
    };
    let Some(&want_simd) = flags.get(param_idx) else {
        return;
    };
    if !matches!(arg.kind, VarKind::GlobalArray(..) | VarKind::ArrayParam(..)) {
        return;
    }
    let got_simd = simd.is_simd_arg(arg, |base| struct_params.get(base).copied(), structs);
    if want_simd != got_simd {
        let (got_desc, want_desc) = if want_simd {
            ("array", "simd vector")
        } else {
            ("simd vector", "array")
        };
        errors.push(Diagnostic::new(
            Code::TypeMismatch,
            arg.name.span,
            format!(
                "argument `{}` is a {got_desc}, expected a {want_desc} for parameter `{param_name}` of `{callee}`",
                arg.source
            ),
        ));
    }
}

#[doc = "Collect struct-field `simd<T, N>` metadata across all loaded imported modules, anchoring diagnostics."]
pub(crate) fn collect_loaded_modules(
    modules: &[crate::imports_load::LoadedModule],
    registry: &mut SimdRegistry,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    let mut had_err = false;
    for m in modules {
        let mut mod_errs = Vec::new();
        collect_struct_fields(
            &m.cst,
            &m.tokens,
            &m.visible_layout,
            registry,
            &mut mod_errs,
        );
        if !mod_errs.is_empty() {
            had_err = true;
            for d in mod_errs {
                errors.push(crate::imports_span::anchor(
                    d,
                    &m.display,
                    &m.src,
                    m.root_span,
                ));
            }
        }
    }
    had_err
}

#[doc = "Collect struct-field `simd<T, N>` metadata from a module CST."]
pub(crate) fn collect_struct_fields(
    tree: &Cst,
    tokens: &[crate::lexer::Token],
    structs: &StructLayout,
    registry: &mut SimdRegistry,
    errors: &mut Vec<Diagnostic>,
) {
    let reader = Reader::new(tokens);
    for decl in crate::read_decl::header_kids(tree, Declaration) {
        let Some(child) = decl.kids.first() else {
            continue;
        };
        if child.rule == StructDefinition
            && let Some(sname_id) = kids(child, Identifier).first()
            && let Ok(sname) = reader.name(sname_id)
            && let Some(fl) = kids(child, FieldList).first()
        {
            for fd in kids(fl, FieldDeclaration) {
                if let Some(arr) = fd.kids.iter().find(|k| k.rule == ArrayDeclaration) {
                    if is_simd_node(arr)
                        && let Ok((fname, elem_ty, size)) =
                            crate::ed2027_simd::read_simd_array(arr, &reader)
                    {
                        let len = crate::structs::resolve_const(&size, structs, &mut Vec::new());
                        validate_simd(elem_ty, len, reader.span(arr), size.span(), errors);
                        registry.fields.insert((sname.text.clone(), fname));
                    }
                    validate_nested_simd(arr, &reader, structs, errors);
                }
            }
        }
    }
}
