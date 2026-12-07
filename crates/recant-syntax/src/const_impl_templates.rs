use crate::const_fn_generic_types::Length;
use crate::const_generic_types::{Expansion, Failure};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::type_alias::{Alias, AliasKind};
use recant_ast::diag::Diagnostic;
use std::collections::{HashMap, HashSet};

pub(crate) fn check(expansion: &Expansion) -> Result<(), Failure> {
    for unit in 0..expansion.units.len() {
        let templates = expansion
            .impls
            .values()
            .flatten()
            .filter(|t| t.unit == unit)
            .collect::<Vec<_>>();
        if !templates
            .iter()
            .any(|t| !kids(&t.tree, ConstFunction).is_empty())
        {
            continue;
        }
        let u = &expansion.units[unit];
        let mut tokens = u.tokens.clone();
        let mut layout = u.layout.clone();
        let mut decls = Vec::new();
        let types = header_types(&u.tree, &tokens);
        for d in header_kids(&u.tree, Declaration) {
            if matches!(
                d.kids[0].rule,
                StructDefinition | EnumDefinition | ConstFunction
            ) {
                let concrete =
                    d.kids[0].rule != ConstFunction && kids(&d.kids[0], ConstParameters).is_empty();
                let lowered = concrete.then(|| {
                    let mut tree = d.clone();
                    crate::type_alias::expand(&mut tree, &mut tokens, types.as_ref().ok()?).ok()?;
                    Some(tree)
                });
                let d = match &lowered {
                    Some(Some(tree)) => tree,
                    Some(None) if d.kids[0].rule == EnumDefinition => continue,
                    _ => d,
                };
                decls.push(Reader::new(&tokens).top_decl(d).map_err(|d| (unit, d))?);
            }
        }
        let mut errors = Vec::new();
        let (_, _, base) =
            crate::structs::build_decls(&decls, &Default::default(), layout, &mut errors);
        layout = base;
        for (name, ty) in &expansion.types {
            if ty.unit != unit || ty.tree.rule != StructDefinition {
                continue;
            }
            let mut fields = Vec::new();
            for list in kids(&ty.tree, FieldList) {
                for field in kids(list, FieldDeclaration) {
                    let colon = (field.start..field.end).find(|i| tokens[*i].text == ":");
                    let Some(colon) = colon else { continue };
                    let stream = crate::parse::Tokens {
                        toks: &tokens,
                        source: None,
                    };
                    let node =
                        crate::engine::run(&stream, ModernType, colon + 1).map_err(|_| {
                            (
                                unit,
                                crate::const_fn::invalid(
                                    Reader::new(&tokens).span(field),
                                    "invalid generic const field type",
                                ),
                            )
                        })?;
                    fields.push((
                        tokens[colon - 1].text.clone(),
                        Reader::new(&tokens)
                            .const_type(&crate::ed2027_lower::normalize(node, &tokens))
                            .map_err(|d| (unit, d))?,
                    ));
                }
            }
            layout.generic_records.insert(name.clone(), fields);
        }
        let mut functions = Vec::new();
        for template in templates {
            let owner = Reader::new(&tokens)
                .name(kids(&template.tree, Identifier)[0])
                .map_err(|d| (unit, d))?
                .text;
            let ty = &expansion.types[&owner];
            let mut bound = std::collections::HashMap::new();
            if template.params.is_empty() {
                for (param, word) in ty
                    .params
                    .iter()
                    .zip(kids(kids(&template.tree, TypeConstArguments)[0], ConstWord))
                {
                    bound.insert(
                        param.text.clone(),
                        Length::Known(expansion.word(unit, word)?),
                    );
                }
            } else {
                for (param, source) in ty.params.iter().zip(&template.params) {
                    bound.insert(param.text.clone(), Length::Symbolic(source.text.clone()));
                    bound.insert(source.text.clone(), Length::Symbolic(source.text.clone()));
                }
            }
            for constant in kids(&template.tree, ConstDeclaration) {
                let mut constant = constant.clone();
                crate::assoc_consts::self_references(&mut constant, &mut tokens, &owner);
                let reader = Reader::new(&tokens);
                let name = reader
                    .name(kids(&constant, Identifier)[0])
                    .map_err(|d| (unit, d))?;
                layout.const_exprs.insert(
                    format!("{owner}::{}", name.text),
                    reader.const_initializer(&constant).map_err(|d| (unit, d))?,
                );
            }
            for function in kids(&template.tree, ConstFunction) {
                let mut function = function.clone();
                crate::const_impl_fns::lower(&mut function, &mut tokens, &owner)
                    .map_err(|d| (unit, d))?;
                let function = Reader::new(&tokens)
                    .const_function(&function)
                    .map_err(|d| (unit, d))?;
                layout
                    .const_fns
                    .insert(function.name.text.clone(), function.clone());
                functions.push((function, bound.clone()));
            }
        }
        for (function, bound) in &functions {
            let mut scope = layout.clone();
            scope.generic_consts = bound.clone();
            for (name, length) in bound {
                if let Length::Known(value) = length {
                    scope
                        .consts
                        .insert(name.clone(), crate::const_expr::ConstValue::Word(*value));
                }
            }
            crate::const_fn_check::function(function, &scope).map_err(|d| (unit, d))?;
        }
    }
    Ok(())
}

fn header_types(tree: &Cst, tokens: &[Token]) -> Result<HashMap<String, Alias>, Diagnostic> {
    let mut raw = HashMap::new();
    let mut structs = HashSet::new();
    let mut enums = HashSet::new();
    let mut types = HashMap::new();
    let reader = Reader::new(tokens);
    for other in header_kids(tree, Declaration) {
        let node = &other.kids[0];
        let Some(id) = kids(node, Identifier).first().copied() else {
            continue;
        };
        let name = reader.name(id)?.text;
        match node.rule {
            TypeAlias => {
                raw.insert(name, kids(node, ModernType)[0].clone());
            }
            StructDefinition => {
                structs.insert(name);
            }
            EnumDefinition => {
                enums.insert(name);
            }
            _ => {}
        }
    }
    for name in raw.keys() {
        let mut visiting = HashSet::new();
        let _ = crate::type_alias::resolve(
            name,
            &raw,
            &structs,
            &enums,
            &reader,
            &mut types,
            &mut visiting,
        );
    }
    for (names, is_enum) in [(structs, false), (enums, true)] {
        for name in names {
            types.entry(name.clone()).or_insert(Alias {
                kind: AliasKind::Named(name, is_enum),
                secret: false,
            });
        }
    }
    types.entry("word".into()).or_insert(Alias {
        kind: AliasKind::Scalar(Identifier),
        secret: false,
    });
    Ok(types)
}
