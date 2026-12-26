#![doc = "Edition 2027 portable reversible SIMD lane vector (`simd<T, N>`) validation and metadata."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::params::{Arg, VarKind};
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use crate::type_alias::{Alias, AliasKind, token_node};
use crate::types::ScalarType;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[doc = "Tracks which declared arrays, parameters, locals, and struct fields are `simd<T, N>` vectors."]
#[derive(Clone, Debug, Default)]
pub(crate) struct SimdRegistry {
    pub(crate) globals: HashSet<String>,
    pub(crate) fields: HashSet<(String, String)>,
    pub(crate) params: HashSet<String>,
    pub(crate) proc_params: HashMap<String, Vec<bool>>,
    pub(crate) locals: HashSet<String>,
}

impl SimdRegistry {
    pub(crate) fn close_params(&mut self) {
        self.params.clear();
    }

    pub(crate) fn register_proc(&mut self, proc: &str, flags: Vec<bool>) {
        self.proc_params.insert(proc.to_owned(), flags);
    }

    pub(crate) fn is_simd_arg<'a>(
        &self,
        arg: &Arg,
        struct_param_type: impl Fn(&str) -> Option<&'a str>,
        structs: &StructLayout,
    ) -> bool {
        match &arg.kind {
            VarKind::GlobalArray(..) => {
                if self.globals.contains(&arg.name.text) || self.locals.contains(&arg.name.text) {
                    return true;
                }
                if let Some(path) = structs.field_display.get(&arg.name.text) {
                    return self.is_field_path_simd(path, structs);
                }
                false
            }
            VarKind::ArrayParam(..) => {
                if self.params.contains(&arg.name.text) {
                    return true;
                }
                if let Some((base, rel)) = arg.name.text.split_once('.') {
                    return struct_param_type(base)
                        .is_some_and(|ty| self.walk_field_simd(ty, rel, structs));
                }
                false
            }
            _ => false,
        }
    }

    fn is_field_path_simd(&self, path: &str, structs: &StructLayout) -> bool {
        let Some((root, rest)) = path.split_once('.') else {
            return false;
        };
        let Some(inst) = structs.instances.get(root) else {
            return false;
        };
        self.walk_field_simd(&inst.type_name, rest, structs)
    }

    fn walk_field_simd<'a>(&self, mut ty: &'a str, rest: &str, structs: &'a StructLayout) -> bool {
        let mut parts = rest.split('.').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                return self.fields.contains(&(ty.to_owned(), part.to_owned()))
                    || crate::tuples::field_is_simd(ty, part);
            }
            let Some(def) = structs.types.get(ty) else {
                return false;
            };
            let Some(field) = def.fields.iter().find(|f| f.name == part) else {
                return false;
            };
            match &field.kind {
                crate::structs::FieldKind::Struct { type_name } => ty = type_name.as_str(),
                _ => return false,
            }
        }
        false
    }
}

#[doc = "Whether `ty` is a valid integer lane type for `simd<T, N>`."]
pub(crate) const fn valid_lane_type(ty: ScalarType) -> bool {
    matches!(
        ty,
        ScalarType::U8
            | ScalarType::I8
            | ScalarType::U16
            | ScalarType::I16
            | ScalarType::U32
            | ScalarType::I32
    )
}

#[doc = "Whether `len` is a valid compile-time power-of-2 lane count for `simd<T, N>`."]
pub(crate) const fn valid_lane_count(len: u32) -> bool {
    matches!(len, 2 | 4 | 8 | 16)
}

#[doc = "Validate lane element type and compile-time power-of-2 lane count for `simd<T, N>`."]
pub(crate) fn validate_simd(
    elem_ty: ScalarType,
    len: Option<u32>,
    type_span: Span,
    size_span: Span,
    errors: &mut Vec<Diagnostic>,
) {
    if !valid_lane_type(elem_ty) {
        errors.push(Diagnostic::new(
            Code::TypeMismatch,
            type_span,
            format!(
                "`simd<T, N>` lane type must be one of `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, found `{}`",
                elem_ty.name()
            ),
        ));
    }
    if let Some(n) = len
        && !valid_lane_count(n)
    {
        errors.push(Diagnostic::new(
            Code::ArraySize,
            size_span,
            format!("`simd<T, N>` lane count must be a power of 2 in {{2, 4, 8, 16}}, found {n}"),
        ));
    }
}

#[doc = "Whether an `ArrayDeclaration`, `ModernArrayType`, or local binding carries an empty `ModernSimdType` marker."]
pub(crate) fn is_simd_node(node: &Cst) -> bool {
    node.kids
        .iter()
        .any(|k| k.rule == ModernSimdType && k.kids.is_empty())
}

#[doc = "Build `(scalar, size, marker)` CST parts for a lowered `AliasKind::Simd` declaration."]
pub(crate) fn build_simd_parts(
    tokens: &mut Vec<Token>,
    rule: crate::grammar::Rule,
    length: &crate::const_word::Syntax,
    span: Span,
) -> (Cst, Cst, Cst) {
    let size = length.insert(tokens, span);
    let elem = crate::type_alias::scalar(tokens, rule, span);
    let marker = simd_marker(elem.start, size.end);
    (elem, size, marker)
}

#[doc = "Build a zero-token marker node recording that a declaration lowered from `simd<T, N>`."]
pub(crate) fn simd_marker(span_start: usize, span_end: usize) -> Cst {
    Cst {
        rule: ModernSimdType,
        start: span_start,
        end: span_end,
        kids: Vec::new(),
    }
}

#[doc = "Extract element type CST and length `ConstWord` from a `ModernSimdType` node."]
pub(crate) fn parts(node: &Cst) -> Option<(&Cst, &Cst, bool)> {
    let ty = node.kids.iter().find(|k| {
        matches!(
            k.rule,
            ModernType | ScalarType | ModernScalarType | ModernNamedType
        )
    })?;
    let len = kids(node, ConstWord).first().copied()?;
    let inner_secret = !kids(ty, SecretQualifier).is_empty();
    Some((ty, len, inner_secret))
}

#[doc = "Normalize a `ModernSimdType` inside `ed2027_lower::typed` into `ArrayDeclaration` parts."]
pub(crate) fn normalize_simd_form(form: Cst, name: Cst, outer_secret: &mut Vec<Cst>) -> Vec<Cst> {
    let mut parts_out = vec![name];
    let marker = simd_marker(form.start, form.end);
    for child in form.kids {
        match child.rule {
            ModernType => {
                for grand in child.kids {
                    if grand.rule == SecretQualifier {
                        if outer_secret.is_empty() {
                            outer_secret.push(grand);
                        }
                    } else if grand.rule == ModernNamedType {
                        parts_out.push(Cst {
                            rule: ModernScalarType,
                            start: grand.start,
                            end: grand.end,
                            kids: vec![grand],
                        });
                    } else {
                        parts_out.push(grand);
                    }
                }
            }
            ScalarType | ModernScalarType | ConstWord => parts_out.push(child),
            _ => {}
        }
    }
    parts_out.push(marker);
    parts_out
}

#[doc = "Read a `ModernSimdType` during `type_alias::read_type`."]
pub(crate) fn read_alias_simd(
    node: &Cst,
    reader: &Reader<'_>,
    lookup: &mut impl FnMut(&str, Span) -> Result<Alias, Diagnostic>,
) -> Result<Alias, Diagnostic> {
    let (elem_node, size, inner_secret) = parts(node).ok_or_else(|| reader.odd(node))?;
    let elem = crate::type_alias::read_type(elem_node, reader, lookup)?;
    let AliasKind::Scalar(rule) = elem.kind else {
        return Err(Diagnostic::new(
            Code::TypeMismatch,
            reader.span(elem_node),
            "`simd<T, N>` lane type must be an integer scalar (`u8`, `i8`, `u16`, `i16`, `u32`, `i32`)",
        ));
    };
    if let Some(ty) = ScalarType::from_rule(rule)
        && !valid_lane_type(ty)
    {
        return Err(Diagnostic::new(
            Code::TypeMismatch,
            reader.span(elem_node),
            format!(
                "`simd<T, N>` lane type must be one of `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, found `{}`",
                ty.name()
            ),
        ));
    }
    let syntax = crate::const_word::Syntax::capture(size, reader.toks);
    Ok(Alias {
        kind: AliasKind::Simd(rule, syntax),
        secret: elem.secret || inner_secret,
    })
}

#[doc = "Expand a `ModernSimdType` inside a `LocalStatement` or `LetStatement` into `ModernArrayType` + marker."]
pub(crate) fn expand_local_simd(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    if !matches!(node.rule, LocalStatement | LetStatement) {
        return Ok(());
    }
    let Some(pos) = node
        .kids
        .iter()
        .position(|k| k.rule == ModernSimdType && !k.kids.is_empty())
    else {
        return Ok(());
    };
    let simd = node.kids.remove(pos);
    let span = Reader::new(tokens).span(&simd);
    let alias = read_alias_simd(&simd, &Reader::new(tokens), &mut |name, sp| {
        aliases.get(name).cloned().ok_or_else(|| {
            Diagnostic::new(Code::UnknownStruct, sp, format!("unknown type `{name}`"))
        })
    })?;
    let AliasKind::Simd(rule, length) = alias.kind else {
        return Ok(());
    };
    let elem = crate::type_alias::scalar(tokens, rule, span);
    let size = length.insert(tokens, span);
    let arr = Cst {
        rule: ModernArrayType,
        start: elem.start,
        end: size.end,
        kids: vec![elem, size],
    };
    node.kids.insert(pos, arr);
    node.kids.push(simd_marker(simd.start, simd.end));
    if alias.secret && kids(node, SecretQualifier).is_empty() {
        node.kids.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    Ok(())
}

#[doc = "Collect and validate all global, struct-field, nested-array, and alias `simd<T, N>` declarations from a program CST."]
pub(crate) fn collect_decls(
    tree: &Cst,
    tokens: &[Token],
    structs: &StructLayout,
    registry: &mut SimdRegistry,
    errors: &mut Vec<Diagnostic>,
) {
    let reader = Reader::new(tokens);
    for decl in crate::read_decl::header_kids(tree, Declaration) {
        let Some(child) = decl.kids.first() else {
            continue;
        };
        if child.rule == ArrayDeclaration {
            if is_simd_node(child)
                && let Ok((name, elem_ty, size)) = read_simd_array(child, &reader)
            {
                let len = crate::structs::resolve_const(&size, structs, &mut Vec::new());
                validate_simd(elem_ty, len, reader.span(child), size.span(), errors);
                registry.globals.insert(name);
            }
            crate::simd_calls::validate_nested_simd(child, &reader, structs, errors);
        }
    }
    crate::simd_calls::collect_struct_fields(tree, tokens, structs, registry, errors);
    crate::simd_calls::validate_aliases(structs, errors);
}

pub(crate) fn read_simd_array(
    node: &Cst,
    reader: &Reader<'_>,
) -> Result<(String, ScalarType, crate::structs::ConstWord), Diagnostic> {
    let name = reader.name(kids(node, Identifier)[0])?.text;
    let (elem_ty, size) = reader.array_type(node)?;
    Ok((name, elem_ty, size))
}
