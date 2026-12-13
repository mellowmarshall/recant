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
use crate::const_expr::{ConstExpr, ConstValue};
use crate::structs_instance::{define_struct, instantiate_struct};
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::borrow::Cow;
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
    Axes(Vec<ConstWord>, Span),
    Lit(u32, Span),
    Ident(Name),
    Expr(ConstExpr, Span),
}

impl ConstWord {
    pub(crate) fn span(&self) -> Span {
        match self {
            ConstWord::Lit(_, span) | ConstWord::Axes(_, span) => *span,
            ConstWord::Ident(name) => name.span,
            ConstWord::Expr(_, span) => *span,
        }
    }
}

/// One parsed field inside `struct Type { ... }`; `secret` when the field
/// is declared `secret` (Law L8, [`crate::secret`]).
pub(crate) enum FieldDecl {
    Scalar {
        name: Name,
        ty: ScalarType,
        secret: bool,
    },
    Array {
        name: Name,
        elem_ty: ScalarType,
        size: ConstWord,
        secret: bool,
    },
    Struct {
        type_name: Name,
        name: Name,
        secret: bool,
        infer_enum: bool,
    },
}

/// A top-level declaration in source order.
pub(crate) enum TopDecl {
    ConstFunction(crate::const_fn::Function),
    ConstAssert(crate::const_assert::Assertion),
    EnumDef {
        name: Name,
        variants: Vec<crate::enums::VariantDecl>,
    },
    Const {
        name: Name,
        value: ConstExpr,
    },
    StructDef {
        name: Name,
        fields: Vec<FieldDecl>,
    },
    StructVar {
        type_name: Name,
        name: Name,
        secret: bool,
        infer_enum: bool,
    },
    Array {
        name: Name,
        elem_ty: ScalarType,
        size: ConstWord,
        secret: bool,
    },
    Scalar {
        name: Name,
        ty: ScalarType,
        secret: bool,
    },
}

/// Resolved kind of a struct field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldKind {
    Scalar(ScalarType),
    Array {
        dims: Vec<u32>,
        len: u32,
        elem_ty: ScalarType,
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
    /// Declared `secret`: every leaf word under it is secret (Law L8).
    pub(crate) secret: bool,
}

/// A named struct type definition: unique fields in declaration order.
#[derive(Clone, Debug)]
pub(crate) struct StructDef {
    pub(crate) variants: Option<Vec<crate::enums::Variant>>,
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
    /// Relative dotted field path (`"data"`, `"hdr.tag"`) -> `(array_key, len, elem_ty)`.
    pub(crate) arrays: HashMap<String, (String, u32, ScalarType)>,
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
    pub(crate) const_fn_environment: Option<std::sync::Arc<StructLayout>>,
    pub(crate) bound_underscore: bool,
    pub(crate) generic_records: HashMap<String, Vec<(String, crate::type_alias::Alias)>>,
    pub(crate) generic_consts: HashMap<String, crate::const_fn_generic_types::Length>,
    pub(crate) const_fns: HashMap<String, crate::const_fn::Function>,
    pub(crate) const_exprs: HashMap<String, ConstExpr>,
    pub(crate) aliases: HashMap<String, crate::type_alias::Alias>,
    pub(crate) tuple_keys: HashMap<String, String>,
    pub(crate) consts: HashMap<String, ConstValue>,
    pub(crate) array_dims: HashMap<String, Vec<u32>>,
    pub(crate) array_lengths: HashMap<String, u32>,
    pub(crate) record_lengths: HashMap<String, ConstWord>,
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
    pub(crate) slot_display: HashMap<String, String>,
    /// User-declared scalar variable names (excluding lowered struct fields).
    pub(crate) scalar_vars: HashSet<String>,
    /// Static [`ScalarType`] for every declared scalar variable and lowered
    /// struct scalar field slot (`"x"`, `"f__hdr__id"`).
    pub(crate) scalar_types: HashMap<String, ScalarType>,
    pub(crate) payloads: HashSet<String>,
}

impl StructLayout {
    pub(crate) fn record_key<'a>(&self, name: &'a str, infer_enum: bool) -> Cow<'a, str> {
        if let Some(key) = self.tuple_keys.get(name) {
            return Cow::Owned(key.clone());
        }
        if let Some(key) = crate::record_arrays::canonical(self, name) {
            return Cow::Owned(key);
        }
        if infer_enum && !self.types.contains_key(name) && !self.bad_types.contains(name) {
            let key = crate::enums::type_key(name);
            if self.types.contains_key(&key) || self.bad_types.contains(&key) {
                return Cow::Owned(key);
            }
        }
        Cow::Borrowed(name)
    }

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
                FieldKind::Scalar(ty) if ty.is_wide() => {
                    out.extend(crate::wide_places::PARAM_LANES.map(|lane| format!("{path}{lane}")));
                }
                FieldKind::Scalar(_) => out.push(path),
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
                FieldKind::Scalar(ty) if ty.is_wide() => {
                    out.extend(crate::wide_places::PARAM_LANES.map(|lane| format!("{path}{lane}")));
                }
                FieldKind::Scalar(_) | FieldKind::Array { .. } => out.push(path),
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
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<u32> {
    match word {
        ConstWord::Axes(_, _) => {
            crate::multi_dim::dimensions(word, layout, errors).map(|d| d.iter().product())
        }
        ConstWord::Lit(v, _) => Some(*v),
        ConstWord::Expr(expr, span) => crate::const_word::evaluate(expr, *span, layout, errors),
        ConstWord::Ident(name) => match layout.consts.get(&name.text).and_then(ConstValue::word) {
            Some(v) => Some(v),
            None => {
                if !layout.bad_consts.contains(&name.text) {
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
    crate::const_fn::register(decls, &mut layout, errors);
    layout.bound_underscore |= crate::const_fn_generics::decls_bind_underscore(decls);
    let mut vars = Vec::new();
    let mut arrays: HashMap<String, ArrayInfo> = HashMap::new();
    let mut taken_store: HashSet<String> = reserved_store.clone();
    taken_store.extend(decls.iter().filter_map(|d| match d {
        TopDecl::Scalar { name: v, .. }
        | TopDecl::Array { name: v, .. }
        | TopDecl::StructVar { name: v, .. } => Some(v.text.clone()),
        _ => None,
    }));
    let mut total_words = 0u32;
    let mut total_leaves = 0usize;

    for decl in decls {
        match decl {
            TopDecl::ConstFunction(_) | TopDecl::ConstAssert(_) => {}
            TopDecl::EnumDef { name, variants } => {
                crate::enums::define(name, variants, &mut layout, &arrays, errors);
            }
            TopDecl::Const { name, value } => {
                crate::const_records::prepare(value, &mut layout, errors);
                let resolved = value.eval(&layout, errors);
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
            TopDecl::StructVar {
                type_name,
                name,
                infer_enum,
                ..
            } => {
                if let Some(what) = existing_kind(&name.text, &layout, &arrays) {
                    let msg = if what == "struct" {
                        format!("struct `{}` is declared twice", name.text)
                    } else {
                        format!("struct `{}` has the name of a declared {what}", name.text)
                    };
                    errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
                    continue;
                }
                crate::record_arrays::ensure(&mut layout, type_name, errors);
                let key = layout.record_key(&type_name.text, *infer_enum);
                if layout.bad_types.contains(key.as_ref()) {
                    layout.bad_vars.insert(name.text.clone());
                    continue;
                }
                let Some(def_leaves) = layout.types.get(key.as_ref()).map(|d| d.leaf_count) else {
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
                    &key,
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
            TopDecl::Array {
                name,
                elem_ty,
                size,
                ..
            } => {
                declare_top_array(
                    name,
                    *elem_ty,
                    size,
                    &layout,
                    &mut arrays,
                    &mut total_words,
                    errors,
                );
                if let Some(info) = arrays.get(&name.text) {
                    layout.array_lengths.insert(name.text.clone(), info.len);
                    if info.len > 0
                        && let Some(dims) = crate::multi_dim::dimensions(size, &layout, errors)
                    {
                        layout.array_dims.insert(name.text.clone(), dims);
                    }
                }
            }
            TopDecl::Scalar { name: v, ty, .. } => {
                if let Some(what) = non_scalar_kind(&v.text, &layout, &arrays) {
                    errors.push(Diagnostic::new(
                        Code::Duplicate,
                        v.span,
                        format!("variable `{}` has the name of a declared {what}", v.text),
                    ));
                } else {
                    layout.scalar_vars.insert(v.text.clone());
                    layout.scalar_types.entry(v.text.clone()).or_insert(*ty);
                    if ty.is_wide() {
                        crate::wide_places::allocate_global(v, &mut vars, &mut taken_store, errors);
                    } else {
                        vars.push(v.clone());
                    }
                }
            }
        }
    }

    crate::const_fn::check(decls, &layout, errors);
    crate::const_assert::check(decls, &layout, errors);
    let slices = HashMap::new();
    (vars, ArrayLayout { arrays, slices }, layout)
}

fn declare_top_array(
    name: &Name,
    elem_ty: ScalarType,
    size: &ConstWord,
    layout: &StructLayout,
    arrays: &mut HashMap<String, ArrayInfo>,
    total_words: &mut u32,
    errors: &mut Vec<Diagnostic>,
) {
    let size_span = size.span();
    let resolved = resolve_const(size, layout, errors);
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
        match len
            .checked_mul(elem_ty.words())
            .and_then(|words| total_words.checked_add(words))
        {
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
    arrays.insert(name.text.clone(), ArrayInfo { base, len, elem_ty });
}

fn non_scalar_kind(
    name: &str,
    layout: &StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
) -> Option<&'static str> {
    if layout.const_fns.contains_key(name) {
        Some("const fn")
    } else if layout.consts.contains_key(name) || layout.bad_consts.contains(name) {
        Some("const")
    } else if layout.aliases.contains_key(name) {
        Some("type alias")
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

pub(crate) fn existing_kind(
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
