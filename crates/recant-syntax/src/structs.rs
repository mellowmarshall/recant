//! Compile-time `const` words and named scalar-field `struct` records as
//! derived core forms (spec/lang/README.md, Derived forms).
//!
//! Top-level `const NAME = VALUE` definitions inline as core 32-bit literals
//! in expressions, `for` bounds, `array` sizes, shift amounts, and later
//! `const` definitions without taking store words.
//!
//! Top-level `struct Type { f1, f2, ... }` definitions and `struct Type var`
//! declarations expand in declaration order into core scalar store variables
//! `var__f1`, `var__f2`, ... (suffixed if a declared scalar variable, array,
//! or procedure parameter already holds that name), and `struct Type param`
//! procedure parameters specialize per call site under L2 strict disjoint
//! struct/field aliasing.

use crate::arrays::{ArrayInfo, ArrayLayout, Param, ParamKind};
use crate::ast::Name;
use crate::diag::{Code, Diagnostic};
use crate::params::{Arg, VarKind};
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// A compile-time 32-bit word literal or `const` name.
#[derive(Clone, Debug)]
pub(crate) enum ConstWord {
    Lit(u32, Span),
    Ident(Name),
}

impl ConstWord {
    pub(crate) fn span(&self) -> Span {
        match self {
            ConstWord::Lit(_, span) => *span,
            ConstWord::Ident(name) => name.span,
        }
    }
}

/// A top-level declaration in source order.
pub(crate) enum TopDecl {
    Const { name: Name, value: ConstWord },
    StructDef { name: Name, fields: Vec<Name> },
    StructVar { type_name: Name, name: Name },
    Array { name: Name, size: ConstWord },
    Scalar(Name),
}

/// A named struct type definition: unique scalar word fields in source order.
#[derive(Clone, Debug)]
pub(crate) struct StructDef {
    pub(crate) fields: Vec<String>,
}

/// One top-level `struct Type var` declaration lowered to core scalar words.
#[derive(Clone, Debug)]
pub(crate) struct StructVar {
    pub(crate) type_name: String,
    /// `field_name -> lowered core store variable name` (e.g. `"a" -> "s__a"`).
    pub(crate) fields: HashMap<String, String>,
    /// Lowered core store variable names in field declaration order.
    pub(crate) ordered_slots: Vec<String>,
}

/// Resolved compile-time constants, struct types, and lowered struct variables.
#[derive(Clone, Debug, Default)]
pub(crate) struct StructLayout {
    pub(crate) consts: HashMap<String, u32>,
    /// `const` names whose initializer was invalid (suppresses cascade errors).
    pub(crate) bad_consts: HashSet<String>,
    pub(crate) types: HashMap<String, StructDef>,
    pub(crate) vars: HashMap<String, StructVar>,
    /// Struct variables whose type was undefined (suppresses cascade errors).
    pub(crate) bad_vars: HashSet<String>,
    /// All lowered core store names produced for struct fields (`s__f`).
    pub(crate) field_slots: HashSet<String>,
    /// Lowered core store name (`s__f`) -> surface spelling (`s.f`).
    pub(crate) field_display: HashMap<String, String>,
    /// User-declared scalar variable names (excluding lowered struct fields).
    pub(crate) scalar_vars: HashSet<String>,
}

impl StructLayout {
    /// Atomic store/resource keys covered by `arg` for L2 disjoint aliasing.
    pub(crate) fn arg_footprint(&self, arg: &Arg) -> Vec<String> {
        match &arg.kind {
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalArray(_)
            | VarKind::ArrayParam(_)
            | VarKind::GlobalField
            | VarKind::ParamField => vec![arg.name.text.clone()],
            VarKind::GlobalStruct(_) => self
                .vars
                .get(&arg.name.text)
                .map(|sv| sv.ordered_slots.clone())
                .unwrap_or_default(),
            VarKind::StructParam(ty) => self
                .types
                .get(ty)
                .map(|def| {
                    def.fields
                        .iter()
                        .map(|f| format!("{}.{f}", arg.name.text))
                        .collect()
                })
                .unwrap_or_default(),
            VarKind::Free | VarKind::Invalid => Vec::new(),
        }
    }
}

/// Resolve a [`ConstWord`] against `consts`, reporting [`Code::InvalidConst`]
/// if an identifier does not name a declared `const` (suppressing cascades
/// when it names a `const` whose own definition already failed).
pub(crate) fn resolve_const(
    word: &ConstWord,
    consts: &HashMap<String, u32>,
    bad_consts: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) -> Option<u32> {
    match word {
        ConstWord::Lit(v, _) => Some(*v),
        ConstWord::Ident(name) => match consts.get(&name.text) {
            Some(&v) => Some(v),
            None => {
                if !bad_consts.contains(&name.text) {
                    errors.push(Diagnostic::new(
                        Code::InvalidConst,
                        name.span,
                        format!("`{}` is not a declared const", name.text),
                    ));
                }
                None
            }
        },
    }
}

/// Resolve all top-level declarations in source order, returning the core
/// store variable list (`vars`), array memory layout, and struct/const layout.
///
/// `reserved_store` lists procedure parameter names (scalar, array, and struct)
/// so lowered struct field slots (`s__f`) never collide with a formal parameter
/// or declared scalar/array name during aliasing checks or specialization.
/// Scalar-only duplicates remain in `vars` for [`crate::check`] so core
/// duplicate-variable diagnostics stay unchanged.
pub(crate) fn build_decls(
    decls: &[TopDecl],
    reserved_store: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) -> (Vec<Name>, ArrayLayout, StructLayout) {
    let mut vars = Vec::new();
    let mut arrays: HashMap<String, ArrayInfo> = HashMap::new();
    let mut layout = StructLayout::default();
    let mut taken_store: HashSet<String> = reserved_store.clone();
    taken_store.extend(decls.iter().filter_map(|d| match d {
        TopDecl::Scalar(v) | TopDecl::Array { name: v, .. } => Some(v.text.clone()),
        _ => None,
    }));
    let mut total_words = 0u32;

    for decl in decls {
        match decl {
            TopDecl::Const { name, value } => {
                let resolved = resolve_const(value, &layout.consts, &layout.bad_consts, errors);
                if let Some(what) = existing_kind(&name.text, &layout, &arrays) {
                    let msg = if what == "const" {
                        format!("const `{}` is declared twice", name.text)
                    } else {
                        format!("const `{}` has the name of a declared {what}", name.text)
                    };
                    errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
                    continue;
                }
                match resolved {
                    Some(v) => {
                        layout.consts.insert(name.text.clone(), v);
                    }
                    None => {
                        layout.bad_consts.insert(name.text.clone());
                    }
                }
            }
            TopDecl::StructDef { name, fields } => {
                if let Some(what) = existing_kind(&name.text, &layout, &arrays) {
                    let msg = if what == "struct type" {
                        format!("struct type `{}` is declared twice", name.text)
                    } else {
                        format!(
                            "struct type `{}` has the name of a declared {what}",
                            name.text
                        )
                    };
                    errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
                    continue;
                }
                let mut seen_fields = HashSet::new();
                let mut unique = Vec::with_capacity(fields.len());
                for f in fields {
                    if !seen_fields.insert(f.text.as_str()) {
                        errors.push(Diagnostic::new(
                            Code::Duplicate,
                            f.span,
                            format!(
                                "field `{}` is declared twice in struct `{}`",
                                f.text, name.text
                            ),
                        ));
                    } else {
                        unique.push(f.text.clone());
                    }
                }
                layout
                    .types
                    .insert(name.text.clone(), StructDef { fields: unique });
            }
            TopDecl::StructVar { type_name, name } => {
                if let Some(what) = existing_kind(&name.text, &layout, &arrays) {
                    let msg = if what == "struct" {
                        format!("struct `{}` is declared twice", name.text)
                    } else {
                        format!("struct `{}` has the name of a declared {what}", name.text)
                    };
                    errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
                    continue;
                }
                let Some(def) = layout.types.get(&type_name.text) else {
                    errors.push(Diagnostic::new(
                        Code::UnknownStruct,
                        type_name.span,
                        format!("unknown struct type `{}`", type_name.text),
                    ));
                    layout.bad_vars.insert(name.text.clone());
                    continue;
                };
                let mut fields = HashMap::with_capacity(def.fields.len());
                let mut ordered_slots = Vec::with_capacity(def.fields.len());
                for f in &def.fields {
                    let slot = fresh_field_slot(&name.text, f, &mut taken_store);
                    layout.field_slots.insert(slot.clone());
                    layout
                        .field_display
                        .insert(slot.clone(), format!("{}.{f}", name.text));
                    vars.push(Name {
                        text: slot.clone(),
                        span: name.span,
                    });
                    fields.insert(f.clone(), slot.clone());
                    ordered_slots.push(slot);
                }
                layout.vars.insert(
                    name.text.clone(),
                    StructVar {
                        type_name: type_name.text.clone(),
                        fields,
                        ordered_slots,
                    },
                );
            }
            TopDecl::Array { name, size } => {
                let size_span = size.span();
                let resolved = resolve_const(size, &layout.consts, &layout.bad_consts, errors);
                let mut valid_size = resolved.is_some();
                if resolved == Some(0) {
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        size_span,
                        format!("array `{}` must have length at least 1", name.text),
                    ));
                    valid_size = false;
                }
                if let Some(what) = existing_kind(&name.text, &layout, &arrays) {
                    let msg = if what == "array" {
                        format!("array `{}` is declared twice", name.text)
                    } else {
                        format!("array `{}` has the name of a declared {what}", name.text)
                    };
                    errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
                    continue;
                }
                let len = resolved.unwrap_or(0);
                let base = total_words;
                if valid_size {
                    match total_words.checked_add(len) {
                        Some(next) => total_words = next,
                        None => errors.push(Diagnostic::new(
                            Code::ArraySize,
                            size_span,
                            format!(
                                "array `{}` pushes total declared array memory past 2^32 - 1 words",
                                name.text
                            ),
                        )),
                    }
                }
                arrays.insert(name.text.clone(), ArrayInfo { base, len });
            }
            TopDecl::Scalar(v) => {
                if let Some(what) = non_scalar_kind(&v.text, &layout, &arrays) {
                    errors.push(Diagnostic::new(
                        Code::Duplicate,
                        v.span,
                        format!("variable `{}` has the name of a declared {what}", v.text),
                    ));
                } else {
                    layout.scalar_vars.insert(v.text.clone());
                    vars.push(v.clone());
                }
            }
        }
    }

    (vars, ArrayLayout { arrays }, layout)
}

fn non_scalar_kind(
    name: &str,
    layout: &StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
) -> Option<&'static str> {
    if layout.consts.contains_key(name) || layout.bad_consts.contains(name) {
        Some("const")
    } else if layout.types.contains_key(name) {
        Some("struct type")
    } else if arrays.contains_key(name) {
        Some("array")
    } else if layout.vars.contains_key(name) || layout.bad_vars.contains(name) {
        Some("struct")
    } else {
        None
    }
}

fn existing_kind(
    name: &str,
    layout: &StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
) -> Option<&'static str> {
    if layout.scalar_vars.contains(name) {
        Some("variable")
    } else {
        non_scalar_kind(name, layout, arrays)
    }
}

fn fresh_field_slot(var: &str, field: &str, taken: &mut HashSet<String>) -> String {
    let stem = format!("{var}__{field}");
    let mut slot = stem.clone();
    let mut k = 0usize;
    while taken.contains(&slot) {
        k += 1;
        slot = format!("{stem}_{k}");
    }
    taken.insert(slot.clone());
    slot
}

/// Check that `arg` matches `param`'s scalar/array/struct kind, array length,
/// or struct type. Returns `true` when the argument may proceed to
/// `IndexWrite` and L2 aliasing checks.
pub(crate) fn check_arg_kind(
    param: &Param,
    arg: &Arg,
    callee: &str,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    match (&param.kind, &arg.kind) {
        (_, VarKind::Free | VarKind::Invalid) => false,
        (
            ParamKind::Scalar,
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalField
            | VarKind::ParamField,
        ) => true,
        (ParamKind::Scalar, VarKind::GlobalArray(_) | VarKind::ArrayParam(_)) => {
            errors.push(Diagnostic::new(
                Code::ArrayKind,
                arg.name.span,
                format!(
                    "argument `{}` is an array, expected a scalar variable for parameter `{}` of `{callee}`",
                    arg.source, param.name.text
                ),
            ));
            false
        }
        (ParamKind::Scalar, VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)) => {
            errors.push(Diagnostic::new(
                Code::StructKind,
                arg.name.span,
                format!(
                    "argument `{}` is a struct of type `{ty}`, expected a scalar variable for parameter `{}` of `{callee}`",
                    arg.source, param.name.text
                ),
            ));
            false
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::GlobalArray(got) | VarKind::ArrayParam(got),
        ) => {
            if want == got {
                true
            } else if *want == 0 || *got == 0 {
                false
            } else {
                errors.push(Diagnostic::new(
                    Code::ArraySize,
                    arg.name.span,
                    format!(
                        "argument `{}` has length {got}, expected `array[{want}]` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
                false
            }
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalField
            | VarKind::ParamField,
        ) => {
            if *want != 0 {
                errors.push(Diagnostic::new(
                    Code::ArrayKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a scalar variable, expected `array[{want}]` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty),
        ) => {
            if *want != 0 {
                errors.push(Diagnostic::new(
                    Code::ArrayKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a struct of type `{ty}`, expected `array[{want}]` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Struct {
                type_name: want,
                valid_type,
                ..
            },
            VarKind::GlobalStruct(got) | VarKind::StructParam(got),
        ) => {
            if !valid_type {
                false
            } else if want == got {
                true
            } else {
                errors.push(Diagnostic::new(
                    Code::StructKind,
                    arg.name.span,
                    format!(
                        "argument `{}` has type `struct {got}`, expected `struct {want}` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
                false
            }
        }
        (
            ParamKind::Struct {
                type_name: want,
                valid_type,
                ..
            },
            VarKind::GlobalArray(_) | VarKind::ArrayParam(_),
        ) => {
            if *valid_type {
                errors.push(Diagnostic::new(
                    Code::StructKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is an array, expected `struct {want}` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Struct {
                type_name: want,
                valid_type,
                ..
            },
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalField
            | VarKind::ParamField,
        ) => {
            if *valid_type {
                errors.push(Diagnostic::new(
                    Code::StructKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a scalar variable, expected `struct {want}` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
    }
}
