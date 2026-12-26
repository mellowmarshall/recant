use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

pub(crate) fn token(tokens: &mut Vec<Token>, rule: Rule, text: &str, span: Span) -> Cst {
    let start = tokens.len();
    tokens.push(Token {
        kind: if rule == Identifier {
            Kind::Identifier
        } else {
            Kind::Terminal
        },
        text: text.to_owned(),
        span,
    });
    Cst {
        rule,
        start,
        end: start + 1,
        kids: Vec::new(),
    }
}

pub(crate) fn definitions(tree: &mut Cst, tokens: &mut Vec<Token>) -> Result<(), Diagnostic> {
    let reader = Reader::new(tokens);
    let types: HashMap<_, _> = header_kids(tree, Declaration)
        .into_iter()
        .filter_map(|d| d.kids.first())
        .filter(|d| matches!(d.rule, StructDefinition | EnumDefinition))
        .map(|d| {
            Ok((
                reader.name(kids(d, Identifier)[0])?.text,
                d.rule == EnumDefinition,
            ))
        })
        .collect::<Result<_, Diagnostic>>()?;
    crate::assoc_consts::extract(tree, tokens)?;
    let mut methods = HashSet::new();
    let mut out = Vec::new();
    let mut functions = Vec::new();
    for mut item in std::mem::take(&mut tree.kids) {
        if item.rule != ImplBlock {
            if item.rule == Procedure {
                parameters(&mut item, tokens, None)?;
            }
            out.push(item);
            continue;
        }
        let Some(ty_id) = kids(&item, Identifier).first().copied() else {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                Reader::new(tokens).span(&item),
                "impl requires a struct or enum defined in this module",
            ));
        };
        let ty = Reader::new(tokens).name(ty_id)?;
        let Some(&is_enum) = types.get(&ty.text) else {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                ty.span,
                format!(
                    "impl requires a struct or enum defined in this module; `{}` is not one",
                    ty.text
                ),
            ));
        };
        for mut function in item
            .kids
            .iter()
            .filter(|p| p.rule == ConstFunction)
            .cloned()
        {
            crate::const_impl_fns::lower(&mut function, tokens, &ty.text)?;
            functions.push(Cst {
                rule: Declaration,
                start: function.start,
                end: function.end,
                kids: vec![function],
            });
        }
        for mut proc in item.kids.into_iter().filter(|p| p.rule == Procedure) {
            let id = proc
                .kids
                .iter_mut()
                .find(|n| n.rule == Identifier)
                .expect("method name");
            let name = Reader::new(tokens).name(id)?;
            let full = format!("{}::{}", ty.text, name.text);
            if !methods.insert(full.clone()) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    name.span,
                    format!("method `{full}` is declared twice"),
                ));
            }
            *id = token(tokens, Identifier, &full, name.span);
            parameters(&mut proc, tokens, Some((&ty.text, is_enum)))?;
            out.push(proc);
        }
    }
    if let Some(header) = out.iter_mut().find(|n| n.rule == ModuleHeader) {
        header.kids.extend(functions);
    }
    tree.kids = out;
    Ok(())
}

fn parameters(
    proc: &mut Cst,
    tokens: &mut Vec<Token>,
    owner: Option<(&str, bool)>,
) -> Result<(), Diagnostic> {
    let Some(list) = proc.kids.iter_mut().find(|p| p.rule == ParameterList) else {
        return Ok(());
    };
    for (index, param) in list
        .kids
        .iter_mut()
        .filter(|p| matches!(p.rule, Parameter | ReceiverParameter))
        .enumerate()
    {
        if param.rule != ReceiverParameter {
            continue;
        }
        let span = Reader::new(tokens).span(param);
        let Some((ty, is_enum)) = owner.filter(|_| index == 0) else {
            return Err(Diagnostic::new(
                Code::Syntax,
                span,
                "self receiver must be the first parameter of an impl method",
            ));
        };
        if kids(param, SecretQualifier).len() > 1 {
            return Err(Diagnostic::new(
                Code::Syntax,
                span,
                "duplicate secret qualifier on receiver",
            ));
        }
        let self_span = tokens[param.end - 1].span;
        let ty_node = token(tokens, Identifier, ty, self_span);
        let self_node = token(tokens, Identifier, "self", self_span);
        let decl = Cst {
            rule: if is_enum {
                EnumDeclaration
            } else {
                StructDeclaration
            },
            start: param.start,
            end: param.end,
            kids: vec![ty_node, self_node],
        };
        param.rule = Parameter;
        param
            .kids
            .retain(|k| matches!(k.rule, And | MutableQualifier | SecretQualifier));
        param.kids.push(Cst {
            rule: ParameterDeclaration,
            start: param.start,
            end: param.end,
            kids: vec![decl],
        });
    }
    Ok(())
}
