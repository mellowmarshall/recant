#![doc = "Core type-generic and trait type representations, substitution, display, and mangling."]

use crate::grammar::Rule;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::span::Span;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[doc = "A single trait bound on a generic type parameter."]
pub(crate) struct TraitBoundSpec {
    pub(crate) trait_name: String,
    pub(crate) args: Vec<GenericArg>,
    pub(crate) span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[doc = "Whether a generic parameter is a type parameter or a const parameter."]
pub(crate) enum GenericParamKind {
    Type { bounds: Vec<TraitBoundSpec> },
    Const,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[doc = "One generic parameter declared in `<...>`."]
pub(crate) struct GenericParam {
    pub(crate) name: Name,
    pub(crate) kind: GenericParamKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[doc = "Explicit `struct` or `enum` tag on a named type."]
pub(crate) enum NamedKind {
    Struct,
    Enum,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[doc = "Compile-time array length or const generic argument."]
pub(crate) enum ConstArgExpr {
    Value(u32),
    Param(String),
    Raw(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[doc = "A generic argument inside `<...>` or `::<...>`."]
pub(crate) enum GenericArg {
    Type(TypeExpr),
    Const(ConstArgExpr),
    Hole,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[doc = "A type expression with optional secrecy."]
pub(crate) struct TypeExpr {
    pub(crate) secret: bool,
    pub(crate) kind: TypeKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[doc = "Structural shape of a Recant Edition 2027 type expression."]
pub(crate) enum TypeKind {
    Scalar(Rule),
    Param(String),
    SelfType,
    Named {
        name: String,
        args: Vec<GenericArg>,
        explicit_kind: Option<NamedKind>,
    },
    Array(Box<TypeExpr>, ConstArgExpr),
    Simd(Box<TypeExpr>, ConstArgExpr),
    Tuple(Vec<TypeExpr>),
    Slice(Box<TypeExpr>),
}

impl TypeExpr {
    pub(crate) fn named(name: impl Into<String>, args: Vec<GenericArg>) -> Self {
        Self {
            secret: false,
            kind: TypeKind::Named {
                name: name.into(),
                args,
                explicit_kind: None,
            },
        }
    }
}

pub(crate) fn subst_type(
    ty: &TypeExpr,
    type_map: &HashMap<String, TypeExpr>,
    const_map: &HashMap<String, u32>,
    self_ty: Option<&TypeExpr>,
) -> TypeExpr {
    let mut out = match &ty.kind {
        TypeKind::Scalar(r) => TypeExpr {
            secret: false,
            kind: TypeKind::Scalar(*r),
        },
        TypeKind::SelfType => self_ty.cloned().unwrap_or_else(|| ty.clone()),
        TypeKind::Param(name) => type_map.get(name).cloned().unwrap_or_else(|| TypeExpr {
            secret: false,
            kind: TypeKind::Param(name.clone()),
        }),
        TypeKind::Named {
            name,
            args,
            explicit_kind,
        } => TypeExpr {
            secret: false,
            kind: TypeKind::Named {
                name: name.clone(),
                args: args
                    .iter()
                    .map(|a| subst_arg(a, type_map, const_map, self_ty))
                    .collect(),
                explicit_kind: *explicit_kind,
            },
        },
        TypeKind::Array(elem, dim) => TypeExpr {
            secret: false,
            kind: TypeKind::Array(
                Box::new(subst_type(elem, type_map, const_map, self_ty)),
                subst_dim(dim, const_map),
            ),
        },
        TypeKind::Simd(elem, dim) => TypeExpr {
            secret: false,
            kind: TypeKind::Simd(
                Box::new(subst_type(elem, type_map, const_map, self_ty)),
                subst_dim(dim, const_map),
            ),
        },
        TypeKind::Tuple(elems) => TypeExpr {
            secret: false,
            kind: TypeKind::Tuple(
                elems
                    .iter()
                    .map(|e| subst_type(e, type_map, const_map, self_ty))
                    .collect(),
            ),
        },
        TypeKind::Slice(elem) => TypeExpr {
            secret: false,
            kind: TypeKind::Slice(Box::new(subst_type(elem, type_map, const_map, self_ty))),
        },
    };
    out.secret |= ty.secret;
    out
}

pub(crate) fn subst_arg(
    arg: &GenericArg,
    type_map: &HashMap<String, TypeExpr>,
    const_map: &HashMap<String, u32>,
    self_ty: Option<&TypeExpr>,
) -> GenericArg {
    match arg {
        GenericArg::Type(t) => GenericArg::Type(subst_type(t, type_map, const_map, self_ty)),
        GenericArg::Const(d) => GenericArg::Const(subst_dim(d, const_map)),
        GenericArg::Hole => GenericArg::Hole,
    }
}

pub(crate) fn type_has_secret(ty: &TypeExpr) -> bool {
    ty.secret
        || match &ty.kind {
            TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => type_has_secret(e),
            TypeKind::Tuple(es) => es.iter().any(type_has_secret),
            _ => false,
        }
}

pub(crate) fn needs_outer_secret(ty: &TypeExpr) -> bool {
    ty.secret
        || match &ty.kind {
            TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => type_has_secret(e),
            _ => false,
        }
}

pub(crate) fn subst_type_with_const_exprs(
    ty: &TypeExpr,
    type_map: &HashMap<String, TypeExpr>,
    const_map: &HashMap<String, ConstArgExpr>,
    self_ty: Option<&TypeExpr>,
) -> TypeExpr {
    let mut out = match &ty.kind {
        TypeKind::Scalar(_) => ty.clone(),
        TypeKind::Param(name) => type_map.get(name).cloned().unwrap_or_else(|| ty.clone()),
        TypeKind::SelfType => self_ty.cloned().unwrap_or_else(|| ty.clone()),
        TypeKind::Named {
            name,
            args,
            explicit_kind,
        } => TypeExpr {
            secret: false,
            kind: TypeKind::Named {
                name: name.clone(),
                args: args
                    .iter()
                    .map(|a| match a {
                        GenericArg::Type(t) => GenericArg::Type(subst_type_with_const_exprs(
                            t, type_map, const_map, self_ty,
                        )),
                        GenericArg::Const(d) => GenericArg::Const(subst_dim_expr(d, const_map)),
                        GenericArg::Hole => GenericArg::Hole,
                    })
                    .collect(),
                explicit_kind: *explicit_kind,
            },
        },
        TypeKind::Array(elem, dim) => TypeExpr {
            secret: false,
            kind: TypeKind::Array(
                Box::new(subst_type_with_const_exprs(
                    elem, type_map, const_map, self_ty,
                )),
                subst_dim_expr(dim, const_map),
            ),
        },
        TypeKind::Simd(elem, dim) => TypeExpr {
            secret: false,
            kind: TypeKind::Simd(
                Box::new(subst_type_with_const_exprs(
                    elem, type_map, const_map, self_ty,
                )),
                subst_dim_expr(dim, const_map),
            ),
        },
        TypeKind::Tuple(elems) => TypeExpr {
            secret: false,
            kind: TypeKind::Tuple(
                elems
                    .iter()
                    .map(|e| subst_type_with_const_exprs(e, type_map, const_map, self_ty))
                    .collect(),
            ),
        },
        TypeKind::Slice(elem) => TypeExpr {
            secret: false,
            kind: TypeKind::Slice(Box::new(subst_type_with_const_exprs(
                elem, type_map, const_map, self_ty,
            ))),
        },
    };
    out.secret |= ty.secret;
    out
}

fn subst_dim_expr(dim: &ConstArgExpr, const_map: &HashMap<String, ConstArgExpr>) -> ConstArgExpr {
    match dim {
        ConstArgExpr::Param(name) => const_map.get(name).cloned().unwrap_or_else(|| dim.clone()),
        ConstArgExpr::Raw(raw) if !const_map.is_empty() => {
            let lexed = crate::lexer::lex(raw);
            let mut parts = Vec::with_capacity(lexed.tokens.len());
            let mut changed = false;
            for tok in lexed.tokens {
                if tok.kind == crate::lexer::Kind::Identifier
                    && let Some(repl) = const_map.get(&tok.text)
                {
                    parts.push(display_dim(repl));
                    changed = true;
                } else {
                    parts.push(tok.text);
                }
            }
            if changed {
                ConstArgExpr::Raw(parts.join(" "))
            } else {
                dim.clone()
            }
        }
        _ => dim.clone(),
    }
}

fn subst_dim(dim: &ConstArgExpr, const_map: &HashMap<String, u32>) -> ConstArgExpr {
    match dim {
        ConstArgExpr::Param(name) => const_map
            .get(name)
            .copied()
            .map_or_else(|| dim.clone(), ConstArgExpr::Value),
        ConstArgExpr::Raw(raw) if !const_map.is_empty() => {
            let lexed = crate::lexer::lex(raw);
            let mut parts = Vec::with_capacity(lexed.tokens.len());
            let mut changed = false;
            for tok in lexed.tokens {
                if tok.kind == crate::lexer::Kind::Identifier
                    && let Some(&val) = const_map.get(&tok.text)
                {
                    parts.push(val.to_string());
                    changed = true;
                } else {
                    parts.push(tok.text);
                }
            }
            if changed {
                let expr = parts.join(" ");
                eval_closed_raw(&expr).map_or(ConstArgExpr::Raw(expr), ConstArgExpr::Value)
            } else {
                dim.clone()
            }
        }
        _ => dim.clone(),
    }
}

fn eval_closed_raw(expr: &str) -> Option<u32> {
    let lexed = crate::lexer::lex(expr);
    if !lexed.errors.is_empty() {
        return None;
    }
    let stream = crate::parse::Tokens {
        toks: &lexed.tokens,
        source: None,
    };
    let tree = crate::engine::run(&stream, crate::grammar::Rule::ConstWord, 0).ok()?;
    if tree.end != lexed.tokens.len() {
        return None;
    }
    let reader = crate::read::Reader::new(&lexed.tokens);
    let ce = reader.const_expr(&tree).ok()?;
    let layout = crate::structs::StructLayout::default();
    let mut errs = Vec::new();
    ce.eval(&layout, &mut errs)?.word()
}

pub(crate) fn display_type(ty: &TypeExpr) -> String {
    let body = match &ty.kind {
        TypeKind::Scalar(r) => ScalarType::from_rule(*r)
            .map_or("u32", ScalarType::name)
            .to_owned(),
        TypeKind::Param(name) => name.clone(),
        TypeKind::SelfType => "Self".to_owned(),
        TypeKind::Named { name, args, .. } => {
            let shown = crate::imports_span::strip_private_scope(name);
            if args.is_empty() {
                shown
            } else {
                let list = args.iter().map(display_arg).collect::<Vec<_>>().join(", ");
                format!("{shown}<{list}>")
            }
        }
        TypeKind::Array(elem, dim) => format!("[{}; {}]", display_type(elem), display_dim(dim)),
        TypeKind::Simd(elem, dim) => {
            format!("simd<{}, {}>", display_type(elem), display_dim(dim))
        }
        TypeKind::Tuple(elems) => {
            let list = elems
                .iter()
                .map(display_type)
                .collect::<Vec<_>>()
                .join(", ");
            format!("({list})")
        }
        TypeKind::Slice(elem) => format!("[{}]", display_type(elem)),
    };
    if ty.secret {
        format!("secret {body}")
    } else {
        body
    }
}

pub(crate) fn display_arg(arg: &GenericArg) -> String {
    match arg {
        GenericArg::Type(t) => display_type(t),
        GenericArg::Const(d) => display_dim(d),
        GenericArg::Hole => "_".to_owned(),
    }
}

fn display_dim(dim: &ConstArgExpr) -> String {
    match dim {
        ConstArgExpr::Value(v) => v.to_string(),
        ConstArgExpr::Param(p) | ConstArgExpr::Raw(p) => p.clone(),
    }
}

pub(crate) fn mangle_segment(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"::") {
            escaped.push_str("_ns_");
            i += 2;
            continue;
        }
        let ch = bytes[i] as char;
        if ch.is_ascii_alphanumeric() || ch == '_' {
            escaped.push(ch);
        } else {
            escaped.push('_');
            escaped.push_str(&format!("{:02x}", bytes[i]));
            escaped.push('_');
        }
        i += 1;
    }
    format!("{}_{escaped}", escaped.len())
}

pub(crate) fn mangle_type(ty: &TypeExpr) -> String {
    let body = match &ty.kind {
        TypeKind::Scalar(r) => format!(
            "s_{}",
            ScalarType::from_rule(*r).map_or("u32", ScalarType::name)
        ),
        TypeKind::Param(name) => format!("p_{}", mangle_segment(name)),
        TypeKind::SelfType => "S".to_owned(),
        TypeKind::Named { name, args, .. } => {
            let base = mangle_segment(name);
            if args.is_empty() {
                format!("n_{base}")
            } else {
                format!("g_{base}_a{}_{}", args.len(), mangle_args(args))
            }
        }
        TypeKind::Array(elem, dim) => {
            format!(
                "a_{}_{}",
                mangle_type(elem),
                mangle_segment(&display_dim(dim))
            )
        }
        TypeKind::Simd(elem, dim) => {
            format!(
                "v_{}_{}",
                mangle_type(elem),
                mangle_segment(&display_dim(dim))
            )
        }
        TypeKind::Tuple(elems) => {
            let parts = elems.iter().map(mangle_type).collect::<Vec<_>>().join("_");
            format!("t{}_{parts}", elems.len())
        }
        TypeKind::Slice(elem) => format!("l_{}", mangle_type(elem)),
    };
    if ty.secret { format!("k_{body}") } else { body }
}

pub(crate) fn mangle_args(args: &[GenericArg]) -> String {
    args.iter()
        .map(|arg| match arg {
            GenericArg::Type(t) => format!("T_{}", mangle_type(t)),
            GenericArg::Const(d) => format!("C_{}", mangle_segment(&display_dim(d))),
            GenericArg::Hole => "H".to_owned(),
        })
        .collect::<Vec<_>>()
        .join("_")
}

pub(crate) fn mangle_trait_item(
    ty: &TypeExpr,
    trait_name: &str,
    trait_args: &[GenericArg],
    item: &str,
) -> String {
    let tr = if trait_args.is_empty() {
        format!("{}_a0", mangle_segment(trait_name))
    } else {
        format!(
            "{}_a{}_{}",
            mangle_segment(trait_name),
            trait_args.len(),
            mangle_args(trait_args)
        )
    };
    format!("{}__trait_{tr}__{item}", mangle_type(ty))
}
