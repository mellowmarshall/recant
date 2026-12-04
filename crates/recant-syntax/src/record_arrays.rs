use crate::ast::Name;
use crate::diag::{Code, Diagnostic};
use crate::structs::{ConstWord, FieldKind, StructDef, StructField, StructLayout, resolve_const};

pub(crate) fn parts(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('[')?.strip_suffix(']')?.rsplit_once(';')
}

pub(crate) fn prepare_params(
    tree: &crate::engine::Cst,
    tokens: &[crate::lexer::Token],
    layout: &mut StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    use crate::grammar::Rule;
    use crate::read::{Reader, kids};
    let reader = Reader::new(tokens);
    for proc in kids(tree, Rule::Procedure) {
        if !kids(proc, Rule::ConstParameters).is_empty() {
            continue;
        }
        for list in kids(proc, Rule::ParameterList) {
            for param in kids(list, Rule::Parameter) {
                if let Some(decl) = kids(param, Rule::ParameterDeclaration)
                    .first()
                    .and_then(|d| d.kids.first())
                    && decl.rule == Rule::StructDeclaration
                    && let Some(id) = kids(decl, Rule::Identifier).first()
                    && let Ok(name) = reader.name(id)
                {
                    ensure(layout, &name, errors);
                }
            }
        }
    }
}

pub(crate) fn canonical(layout: &StructLayout, name: &str) -> Option<String> {
    let (record, size) = parts(name)?;
    let len = size
        .parse::<u32>()
        .ok()
        .or_else(|| layout.consts.get(size)?.word())?;
    Some(format!("[{record};{len}]"))
}

pub(crate) fn ensure(layout: &mut StructLayout, name: &Name, errors: &mut Vec<Diagnostic>) {
    let Some((record, size)) = parts(&name.text) else {
        return;
    };
    let size = size
        .parse()
        .map(|v| ConstWord::Lit(v, name.span))
        .unwrap_or_else(|_| {
            ConstWord::Ident(Name {
                text: size.into(),
                span: name.span,
            })
        });
    let Some(len) = resolve_const(&size, &layout.consts, &layout.bad_consts, errors) else {
        return;
    };
    let key = format!("[{record};{len}]");
    if layout.types.contains_key(&key) || layout.bad_types.contains(&key) {
        return;
    }
    if len == 0 {
        errors.push(Diagnostic::new(
            Code::ArraySize,
            name.span,
            "record arrays must have length at least 1",
        ));
        layout.bad_types.insert(key);
        return;
    }
    let Some(def) = layout.types.get(record).cloned() else {
        errors.push(Diagnostic::new(
            Code::UnknownStruct,
            name.span,
            format!("unknown record type {record}"),
        ));
        layout.bad_types.insert(key);
        return;
    };
    if def.has_arrays {
        errors.push(Diagnostic::new(
            Code::ArrayKind,
            name.span,
            "record array elements cannot contain fixed-length array fields",
        ));
        layout.bad_types.insert(key);
        return;
    }
    let fields = def
        .fields
        .into_iter()
        .map(|field| {
            let kind = match field.kind {
                FieldKind::Scalar(elem_ty) => FieldKind::Array { len, elem_ty },
                FieldKind::Struct { type_name } => {
                    let nested = Name {
                        text: format!("[{type_name};{len}]"),
                        span: name.span,
                    };
                    ensure(layout, &nested, errors);
                    FieldKind::Struct {
                        type_name: nested.text,
                    }
                }
                other => other,
            };
            StructField { kind, ..field }
        })
        .collect();
    layout.types.insert(
        key,
        StructDef {
            fields,
            variants: def.variants,
            leaf_count: def.leaf_count,
            depth: def.depth,
            has_arrays: true,
        },
    );
}
