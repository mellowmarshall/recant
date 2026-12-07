use crate::const_fn_generic_types::Length;
use crate::const_generic_types::{Expansion, Failure};
use crate::grammar::Rule::*;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;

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
        for d in header_kids(&u.tree, Declaration) {
            if matches!(
                d.kids[0].rule,
                StructDefinition | EnumDefinition | ConstFunction
            ) {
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
