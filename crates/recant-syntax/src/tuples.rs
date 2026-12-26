use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::structs::{ConstWord, FieldDecl, FieldKind, StructLayout};
use crate::type_alias::{Alias, AliasKind, token_node};
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashMap;

pub(crate) fn contains(node: &Cst) -> bool {
    node.rule == ModernTupleType || node.kids.iter().any(contains)
}

pub(crate) fn contains_index(node: &Cst, tokens: &[Token]) -> bool {
    (node.rule == Identifier && matches!(tokens[node.start].kind, Kind::Number(_)))
        || node.kids.iter().any(|n| contains_index(n, tokens))
}

pub(crate) fn check_indices(node: &Cst, tokens: &[Token]) -> Result<(), Diagnostic> {
    if node.rule == TupleIndex {
        let token = &tokens[node.start];
        if !matches!(token.kind, Kind::Number(v) if token.text == v.to_string()) {
            return Err(Diagnostic::new(
                Code::UnknownField,
                token.span,
                "tuple indices must be canonical decimal integers",
            ));
        }
    }
    for child in &node.kids {
        check_indices(child, tokens)?;
    }
    Ok(())
}

pub(crate) fn read_type(
    node: &Cst,
    reader: &Reader<'_>,
    lookup: &mut impl FnMut(&str, Span) -> Result<Alias, Diagnostic>,
) -> Result<Alias, Diagnostic> {
    let fields = kids(node, ModernType)
        .into_iter()
        .map(|n| crate::type_alias::read_type(n, reader, lookup))
        .collect::<Result<Vec<_>, _>>()?;
    let leaves: usize = fields.iter().map(|a| shape_leaves(&a.kind)).sum();
    if leaves > crate::structs::MAX_STRUCT_LEAVES {
        return Err(Diagnostic::new(
            Code::TooDeep,
            reader.span(node),
            "tuple exceeds the record leaf limit",
        ));
    }
    let fields = fields.iter().map(spelling).collect::<Vec<_>>().join(",");
    Ok(Alias {
        kind: AliasKind::Named(format!("({fields})"), false),
        secret: false,
    })
}

fn shape_leaves(kind: &AliasKind) -> usize {
    match kind {
        AliasKind::Named(name, _) if name.starts_with('(') => {
            name.bytes().filter(|b| *b == b',').count() + 1
        }
        AliasKind::Array(element, _) => shape_leaves(element),
        _ => 1,
    }
}

fn spelling(alias: &Alias) -> String {
    let kind = match &alias.kind {
        AliasKind::Scalar(rule) => ScalarType::from_rule(*rule).unwrap().name().to_owned(),
        AliasKind::Named(name, true) => format!("enum {name}"),
        AliasKind::Named(name, false) => name.clone(),
        AliasKind::Array(element, length) => {
            let mut tokens = Vec::new();
            let tree = length.insert(&mut tokens, Span::default());
            let element = spelling(&Alias {
                kind: *element.clone(),
                secret: false,
            });
            format!("[{element};{}]", crate::const_word::text(&tree, &tokens))
        }
        AliasKind::Simd(rule, length) => {
            let mut tokens = Vec::new();
            let tree = length.insert(&mut tokens, Span::default());
            let element = ScalarType::from_rule(*rule).unwrap().name();
            format!(
                "simd<{element};{}>",
                crate::const_word::text(&tree, &tokens)
            )
        }
    };
    if alias.secret {
        format!("secret {kind}")
    } else {
        kind
    }
}

pub(crate) fn expand(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    if node.rule != VariableDeclaration {
        return Ok(());
    }
    let Some(tuple) = kids(node, ModernTupleType).first().copied() else {
        return Ok(());
    };
    let span = Reader::new(tokens).span(tuple);
    let alias = read_type(tuple, &Reader::new(tokens), &mut |name, span| {
        aliases.get(name).cloned().ok_or_else(|| {
            Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
        })
    })?;
    let AliasKind::Named(name, _) = alias.kind else {
        return Ok(());
    };
    node.kids.retain(|k| k.rule != ModernTupleType);
    node.kids.insert(
        0,
        token_node(tokens, Identifier, name, Kind::Identifier, span),
    );
    node.rule = StructDeclaration;
    Ok(())
}

pub(crate) fn ensure(layout: &mut StructLayout, name: &Name, errors: &mut Vec<Diagnostic>) {
    let Some(body) = name
        .text
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
    else {
        return;
    };
    if layout.tuple_keys.contains_key(&name.text) || layout.bad_types.contains(&name.text) {
        return;
    }
    if layout.types.contains_key(&name.text) {
        layout
            .tuple_keys
            .insert(name.text.clone(), name.text.clone());
        return;
    }
    let mut depth = 0usize;
    let parts = body.split(|c| {
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' | ']' | '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c == ',' && depth == 0
    });
    let mut fields = Vec::new();
    let mut simd_indices = Vec::new();
    for (i, text) in parts.enumerate() {
        match field(
            text,
            Name {
                text: i.to_string(),
                span: name.span,
            },
            layout,
        ) {
            Ok((field, is_simd)) => {
                if is_simd {
                    simd_indices.push(i);
                }
                fields.push(field);
            }
            Err(d) => {
                errors.push(d);
                layout.bad_types.insert(name.text.clone());
                return;
            }
        }
    }
    crate::structs_instance::define_struct(name, &fields, layout, &HashMap::new(), errors);
    if let Some(def) = layout.types.remove(&name.text) {
        let fields = def
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let kind = match &f.kind {
                    FieldKind::Scalar(t) => t.name().to_owned(),
                    FieldKind::Struct { type_name } => type_name.clone(),
                    FieldKind::Array { dims, elem_ty, .. }
                        if simd_indices.contains(&i) && dims.len() == 1 =>
                    {
                        format!("simd<{};{}>", elem_ty.name(), dims[0])
                    }
                    FieldKind::Array { dims, elem_ty, .. } => dims
                        .iter()
                        .rev()
                        .fold(elem_ty.name().to_owned(), |inner, n| {
                            format!("[{inner};{n}]")
                        }),
                    FieldKind::Invalid => return String::new(),
                };
                if f.secret {
                    format!("secret {kind}")
                } else {
                    kind
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let key = format!("({fields})");
        layout.tuple_keys.insert(name.text.clone(), key.clone());
        layout.types.entry(key).or_insert(def);
    }
}

fn dimension(size: &str, name: &Name, layout: &StructLayout) -> Result<ConstWord, Diagnostic> {
    let mut lexed = crate::lexer::lex(&format!("edition \"2027\" {size}"));
    for token in &mut lexed.tokens {
        token.span = name.span;
    }
    let stream = crate::parse::Tokens {
        toks: &lexed.tokens,
        source: None,
    };
    let tree = crate::engine::run(&stream, Rule::ConstWord, 2).map_err(|_| {
        Diagnostic::new(Code::InvalidConst, name.span, "invalid tuple array length")
    })?;
    let tree = crate::ed2027_lower::normalize(tree, &lexed.tokens);
    let reader = Reader::new(&lexed.tokens);
    reader.locals.borrow_mut().structs = layout.clone();
    reader.const_word(&tree)
}

fn field(text: &str, name: Name, layout: &StructLayout) -> Result<(FieldDecl, bool), Diagnostic> {
    let mut secret = text.starts_with("secret ");
    let mut text = text.strip_prefix("secret ").unwrap_or(text).to_owned();
    let mut dimensions = Vec::new();
    for _ in 0..=32 {
        while let Some((element, size)) = crate::record_arrays::parts(&text) {
            dimensions.push(dimension(size, &name, layout)?);
            text = element.to_owned();
        }
        let Some(alias) = layout.aliases.get(&text) else {
            break;
        };
        secret |= alias.secret;
        text = spelling(&Alias {
            kind: alias.kind.clone(),
            secret: false,
        });
    }
    let text = text.as_str();
    if let Some(inner) = text.strip_prefix("simd<").and_then(|s| s.strip_suffix('>'))
        && let Some((elem_str, size_str)) = inner.split_once(';')
    {
        let elem_ty = Rule::ALL
            .iter()
            .filter_map(|r| ScalarType::from_rule(*r))
            .find(|ty| ty.name() == elem_str)
            .ok_or_else(|| {
                Diagnostic::new(
                    Code::TypeMismatch,
                    name.span,
                    format!("invalid `simd<T, N>` lane type `{elem_str}`"),
                )
            })?;
        let simd_dim = dimension(size_str, &name, layout)?;
        let mut errs = Vec::new();
        let len = crate::structs::resolve_const(&simd_dim, layout, &mut errs);
        crate::ed2027_simd::validate_simd(elem_ty, len, name.span, simd_dim.span(), &mut errs);
        if let Some(err) = errs.into_iter().next() {
            return Err(err);
        }
        let is_direct_simd = dimensions.is_empty();
        dimensions.push(simd_dim);
        let span = name.span;
        return Ok((
            FieldDecl::Array {
                name,
                elem_ty,
                secret,
                size: ConstWord::Axes(dimensions, span),
            },
            is_direct_simd,
        ));
    }
    let scalar = Rule::ALL
        .iter()
        .filter_map(|r| ScalarType::from_rule(*r))
        .find(|ty| ty.name() == text);
    if let Some(ty) = scalar {
        return Ok((
            if dimensions.is_empty() {
                FieldDecl::Scalar { name, ty, secret }
            } else {
                let span = name.span;
                FieldDecl::Array {
                    name,
                    elem_ty: ty,
                    secret,
                    size: ConstWord::Axes(dimensions, span),
                }
            },
            false,
        ));
    }
    if !dimensions.is_empty() {
        let mut errors = Vec::new();
        let mut record = layout.record_key(text, true).into_owned();
        for size in dimensions.iter().rev() {
            let len = crate::structs::resolve_const(size, layout, &mut errors);
            if let Some(error) = errors.into_iter().next() {
                return Err(error);
            }
            let Some(len) = len else {
                return Err(Diagnostic::new(
                    Code::InvalidConst,
                    name.span,
                    "invalid tuple array length",
                ));
            };
            record = format!("[{record};{len}]");
            errors = Vec::new();
        }
        return Ok((
            FieldDecl::Struct {
                type_name: Name {
                    text: record,
                    span: name.span,
                },
                name,
                secret,
                infer_enum: false,
            },
            false,
        ));
    }
    Ok((
        FieldDecl::Struct {
            type_name: Name {
                text: text.to_owned(),
                span: name.span,
            },
            name,
            secret,
            infer_enum: true,
        },
        false,
    ))
}

#[doc = "Whether field `part` of canonical tuple type `tuple_key` is a direct `simd<T, N>` lane vector."]
pub(crate) fn field_is_simd(tuple_key: &str, part: &str) -> bool {
    let Some(body) = tuple_key
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
    else {
        return false;
    };
    let Ok(idx) = part.parse::<usize>() else {
        return false;
    };
    let mut depth = 0usize;
    let Some(entry) = body
        .split(|c| {
            match c {
                '(' | '[' | '<' => depth += 1,
                ')' | ']' | '>' => depth = depth.saturating_sub(1),
                _ => {}
            }
            c == ',' && depth == 0
        })
        .nth(idx)
    else {
        return false;
    };
    let bare = entry.strip_prefix("secret ").unwrap_or(entry);
    bare.starts_with("simd<")
}

pub(crate) fn host_name(name: &str) -> Option<String> {
    name.starts_with('(').then(|| {
        let bytes = name.bytes().map(|b| format!("{b:02X}")).collect::<String>();
        format!("Tuple{bytes}")
    })
}

pub(crate) fn host_field(name: &str) -> String {
    if name.bytes().all(|c| c.is_ascii_digit()) {
        format!("f{name}")
    } else {
        name.to_owned()
    }
}
