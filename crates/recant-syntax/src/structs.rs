//! Compile-time `const` words and named `struct` records (with scalar,
//! nested `struct`, and fixed-length `array` fields) as derived core forms
//! (spec/lang/README.md, Derived forms; issue #1058).
//!
//! Top-level `const NAME = e` definitions fold their constant expression
//! ([`crate::const_expr`]) and inline as core 32-bit literals in
//! expressions, `for` bounds, `array` sizes, shift amounts, and later
//! `const` definitions without taking store words.
//!
//! Top-level `struct Type { ... }` definitions and `struct Type var`
//! declarations recursively expand in declaration order into core scalar store
//! variables (`var__f`, `var__hdr__len`, ...) and contiguous core data-memory
//! array slices (`var__data`, `var__hdr__tag`, ...) via
//! [`crate::structs_instance`]. `struct Type param` procedure parameters
//! specialize per call site under L2 strict disjoint aliasing
//! ([`crate::structs_args`]).

use crate::arrays::{ArrayInfo, ArrayLayout};
use crate::ast::Name;
use crate::const_expr::ConstExpr;
use crate::diag::{Code, Diagnostic};
use crate::span::Span;
use crate::structs_instance::instantiate_struct;
use std::collections::{HashMap, HashSet};

/// Maximum nesting depth allowed in one `struct` type definition.
pub(crate) const MAX_STRUCT_DEPTH: usize = 32;

/// Maximum leaf fields (scalars + arrays) allowed in one `struct` type
/// definition, preventing exponential DAG blowup from nested structs.
pub(crate) const MAX_STRUCT_LEAVES: usize = 1024;

/// Maximum total leaf fields across all instantiated top-level `struct`
/// variables in a program.
pub(crate) const MAX_TOTAL_STRUCT_LEAVES: usize = 8192;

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

/// One parsed field inside `struct Type { ... }`.
pub(crate) enum FieldDecl {
    Scalar(Name),
    Array { name: Name, size: ConstWord },
    Struct { type_name: Name, name: Name },
}

/// A top-level declaration in source order.
pub(crate) enum TopDecl {
    Const { name: Name, value: ConstExpr },
    StructDef { name: Name, fields: Vec<FieldDecl> },
    StructVar { type_name: Name, name: Name },
    Array { name: Name, size: ConstWord },
    Scalar(Name),
}

/// Resolved kind of a struct field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldKind {
    Scalar,
    Array {
        len: u32,
    },
    Struct {
        type_name: String,
    },
    /// Field whose definition already emitted a diagnostic (suppresses cascades).
    Invalid,
}

/// One resolved field of a [`StructDef`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StructField {
    pub(crate) name: String,
    pub(crate) kind: FieldKind,
}

/// A named struct type definition: unique fields in declaration order.
#[derive(Clone, Debug)]
pub(crate) struct StructDef {
    pub(crate) fields: Vec<StructField>,
    /// Total leaf fields (scalars + arrays) recursively expanded by this type.
    pub(crate) leaf_count: usize,
    /// Maximum struct nesting depth (1 for a flat struct).
    pub(crate) depth: usize,
    /// Cached flag: whether this struct (or any nested struct) has an `array` field.
    pub(crate) has_arrays: bool,
}

/// Concrete lowered resources of a top-level `struct` variable or any nested
/// sub-struct inside it (indexed by its concrete instance key in
/// [`StructLayout::instances`]).
#[derive(Clone, Debug)]
pub(crate) struct StructInstance {
    pub(crate) type_name: String,
    /// Relative dotted field path (`"a"`, `"hdr.len"`) -> lowered store word.
    pub(crate) scalars: HashMap<String, String>,
    /// Relative dotted field path (`"data"`, `"hdr.tag"`) -> `(array_key, len)`.
    pub(crate) arrays: HashMap<String, (String, u32)>,
    /// Relative dotted sub-struct path (`"hdr"`, `"a.b"`) -> sub-instance key.
    pub(crate) sub_structs: HashMap<String, String>,
    /// All leaf scalar store words in declaration order.
    pub(crate) ordered_slots: Vec<String>,
    /// All leaf array keys in declaration order.
    pub(crate) ordered_arrays: Vec<String>,
}

/// Resolved compile-time constants, struct types, and lowered struct instances.
#[derive(Clone, Debug, Default)]
pub(crate) struct StructLayout {
    pub(crate) consts: HashMap<String, u32>,
    /// `const` names whose initializer was invalid (suppresses cascade errors).
    pub(crate) bad_consts: HashSet<String>,
    pub(crate) types: HashMap<String, StructDef>,
    /// `struct` type names rejected for exceeding [`MAX_STRUCT_LEAVES`].
    pub(crate) bad_types: HashSet<String>,
    /// Top-level declared struct variable names (subset of `instances` keys).
    pub(crate) vars: HashSet<String>,
    /// All concrete struct instances: both top-level struct vars (`"f"`) and
    /// nested sub-struct instances (`"f__hdr"`), keyed by concrete instance key.
    pub(crate) instances: HashMap<String, StructInstance>,
    /// Struct variables whose type was undefined or rejected (suppresses cascades).
    pub(crate) bad_vars: HashSet<String>,
    /// All lowered core store names produced for struct scalar fields (`s__f`).
    pub(crate) field_slots: HashSet<String>,
    /// All lowered array keys produced for struct array fields (`s__data`).
    pub(crate) array_field_slots: HashSet<String>,
    /// Lowered scalar or array field key -> surface spelling (`"f.hdr.len"`).
    pub(crate) field_display: HashMap<String, String>,
    /// User-declared scalar variable names (excluding lowered struct fields).
    pub(crate) scalar_vars: HashSet<String>,
}

impl StructLayout {
    /// Whether struct type `ty` contains any `array` field, directly or inside
    /// nested struct fields.
    pub(crate) fn type_has_arrays(&self, ty: &str) -> bool {
        self.types.get(ty).is_some_and(|d| d.has_arrays)
    }

    /// Relative dotted paths of all leaf scalar fields of `ty`, in order.
    pub(crate) fn leaf_scalars(&self, ty: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_leaf_scalars(ty, "", &mut out);
        out
    }

    fn collect_leaf_scalars(&self, ty: &str, prefix: &str, out: &mut Vec<String>) {
        let Some(def) = self.types.get(ty) else {
            return;
        };
        for f in &def.fields {
            let path = join_rel(prefix, &f.name);
            match &f.kind {
                FieldKind::Scalar => out.push(path),
                FieldKind::Struct { type_name } => {
                    self.collect_leaf_scalars(type_name, &path, out);
                }
                FieldKind::Array { .. } | FieldKind::Invalid => {}
            }
        }
    }

    /// Relative dotted paths of all leaf scalar and array fields of `ty`, in order.
    pub(crate) fn leaf_paths(&self, ty: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_leaf_paths(ty, "", &mut out);
        out
    }

    fn collect_leaf_paths(&self, ty: &str, prefix: &str, out: &mut Vec<String>) {
        let Some(def) = self.types.get(ty) else {
            return;
        };
        for f in &def.fields {
            let path = join_rel(prefix, &f.name);
            match &f.kind {
                FieldKind::Scalar | FieldKind::Array { .. } => out.push(path),
                FieldKind::Struct { type_name } => {
                    self.collect_leaf_paths(type_name, &path, out);
                }
                FieldKind::Invalid => {}
            }
        }
    }
}

fn join_rel(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}.{name}")
    }
}

/// Resolve a [`ConstWord`] against `consts`, reporting [`Code::InvalidConst`]
/// if an identifier does not name a declared `const`.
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
/// store variable list (`vars`), array memory layout (including struct array
/// fields), and struct/const layout.
pub(crate) fn build_decls(
    decls: &[TopDecl],
    reserved_store: &HashSet<String>,
    mut layout: StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> (Vec<Name>, ArrayLayout, StructLayout) {
    let mut vars = Vec::new();
    let mut arrays: HashMap<String, ArrayInfo> = HashMap::new();
    let mut taken_store: HashSet<String> = reserved_store.clone();
    taken_store.extend(decls.iter().filter_map(|d| match d {
        TopDecl::Scalar(v)
        | TopDecl::Array { name: v, .. }
        | TopDecl::StructVar { name: v, .. } => Some(v.text.clone()),
        _ => None,
    }));
    let mut total_words = 0u32;
    let mut total_leaves = 0usize;

    for decl in decls {
        match decl {
            TopDecl::Const { name, value } => {
                let resolved = value.eval(&layout.consts, &layout.bad_consts, errors);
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
                define_struct(name, fields, &mut layout, &arrays, errors);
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
                if layout.bad_types.contains(&type_name.text) {
                    layout.bad_vars.insert(name.text.clone());
                    continue;
                }
                let Some(def_leaves) = layout.types.get(&type_name.text).map(|d| d.leaf_count)
                else {
                    errors.push(Diagnostic::new(
                        Code::UnknownStruct,
                        type_name.span,
                        format!("unknown struct type `{}`", type_name.text),
                    ));
                    layout.bad_vars.insert(name.text.clone());
                    continue;
                };
                if total_leaves.saturating_add(def_leaves) > MAX_TOTAL_STRUCT_LEAVES {
                    errors.push(Diagnostic::new(
                        Code::TooDeep,
                        name.span,
                        format!(
                            "struct `{}` pushes total expanded struct leaf fields past {MAX_TOTAL_STRUCT_LEAVES}",
                            name.text
                        ),
                    ));
                    layout.bad_vars.insert(name.text.clone());
                    continue;
                }
                total_leaves += def_leaves;
                let inst = instantiate_struct(
                    &type_name.text,
                    &name.text,
                    name.span,
                    &mut layout,
                    &mut vars,
                    &mut arrays,
                    &mut taken_store,
                    &mut total_words,
                    errors,
                );
                layout.vars.insert(name.text.clone());
                layout.instances.insert(name.text.clone(), inst);
            }
            TopDecl::Array { name, size } => {
                declare_top_array(name, size, &layout, &mut arrays, &mut total_words, errors);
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

fn declare_top_array(
    name: &Name,
    size: &ConstWord,
    layout: &StructLayout,
    arrays: &mut HashMap<String, ArrayInfo>,
    total_words: &mut u32,
    errors: &mut Vec<Diagnostic>,
) {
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
    if let Some(what) = existing_kind(&name.text, layout, arrays) {
        let msg = if what == "array" {
            format!("array `{}` is declared twice", name.text)
        } else {
            format!("array `{}` has the name of a declared {what}", name.text)
        };
        errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
        return;
    }
    let len = resolved.unwrap_or(0);
    let base = *total_words;
    if valid_size {
        match total_words.checked_add(len) {
            Some(next) => *total_words = next,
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

fn define_struct(
    name: &Name,
    fields: &[FieldDecl],
    layout: &mut StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
    errors: &mut Vec<Diagnostic>,
) {
    if let Some(what) = existing_kind(&name.text, layout, arrays) {
        let msg = if what == "struct type" {
            format!("struct type `{}` is declared twice", name.text)
        } else {
            format!(
                "struct type `{}` has the name of a declared {what}",
                name.text
            )
        };
        errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
        return;
    }
    let mut seen_fields = HashSet::new();
    let mut resolved_fields = Vec::with_capacity(fields.len());
    let mut leaf_count = 0usize;
    let mut depth = 1usize;
    let mut has_arrays = false;
    let mut has_invalid = false;
    for f in fields {
        let fname = match f {
            FieldDecl::Scalar(n)
            | FieldDecl::Array { name: n, .. }
            | FieldDecl::Struct { name: n, .. } => n,
        };
        if !seen_fields.insert(fname.text.as_str()) {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                fname.span,
                format!(
                    "field `{}` is declared twice in struct `{}`",
                    fname.text, name.text
                ),
            ));
            continue;
        }
        let kind = match f {
            FieldDecl::Scalar(_) => {
                leaf_count = leaf_count.saturating_add(1);
                FieldKind::Scalar
            }
            FieldDecl::Array { name: fnm, size } => {
                leaf_count = leaf_count.saturating_add(1);
                has_arrays = true;
                let resolved = resolve_const(size, &layout.consts, &layout.bad_consts, errors);
                if resolved == Some(0) {
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        size.span(),
                        format!(
                            "array field `{}` in struct `{}` must have length at least 1",
                            fnm.text, name.text
                        ),
                    ));
                }
                FieldKind::Array {
                    len: resolved.unwrap_or(0),
                }
            }
            FieldDecl::Struct { type_name, .. } => {
                if let Some(sub) = layout.types.get(&type_name.text) {
                    leaf_count = leaf_count.saturating_add(sub.leaf_count);
                    depth = depth.max(sub.depth.saturating_add(1));
                    has_arrays |= sub.has_arrays;
                    FieldKind::Struct {
                        type_name: type_name.text.clone(),
                    }
                } else if layout.bad_types.contains(&type_name.text) {
                    has_invalid = true;
                    FieldKind::Invalid
                } else {
                    let msg = if type_name.text == name.text {
                        format!(
                            "struct `{}` cannot contain itself (recursive struct types are not allowed)",
                            name.text
                        )
                    } else {
                        format!("unknown struct type `{}`", type_name.text)
                    };
                    errors.push(Diagnostic::new(Code::UnknownStruct, type_name.span, msg));
                    has_invalid = true;
                    FieldKind::Invalid
                }
            }
        };
        resolved_fields.push(StructField {
            name: fname.text.clone(),
            kind,
        });
    }
    if has_invalid {
        layout.bad_types.insert(name.text.clone());
        return;
    }
    if depth > MAX_STRUCT_DEPTH {
        errors.push(Diagnostic::new(
            Code::TooDeep,
            name.span,
            format!(
                "struct `{}` nests more than {MAX_STRUCT_DEPTH} levels deep",
                name.text
            ),
        ));
        layout.bad_types.insert(name.text.clone());
        return;
    }
    if leaf_count > MAX_STRUCT_LEAVES {
        errors.push(Diagnostic::new(
            Code::TooDeep,
            name.span,
            format!(
                "struct `{}` expands to more than {MAX_STRUCT_LEAVES} leaf fields",
                name.text
            ),
        ));
        layout.bad_types.insert(name.text.clone());
        return;
    }
    layout.types.insert(
        name.text.clone(),
        StructDef {
            fields: resolved_fields,
            leaf_count,
            depth,
            has_arrays,
        },
    );
}

fn non_scalar_kind(
    name: &str,
    layout: &StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
) -> Option<&'static str> {
    if layout.consts.contains_key(name) || layout.bad_consts.contains(name) {
        Some("const")
    } else if layout.types.contains_key(name) || layout.bad_types.contains(name) {
        Some("struct type")
    } else if arrays.contains_key(name) && !layout.array_field_slots.contains(name) {
        Some("array")
    } else if layout.vars.contains(name) || layout.bad_vars.contains(name) {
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
