use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

pub(crate) fn parameters(proc: &Cst, tokens: &[Token]) -> Result<Vec<Name>, Diagnostic> {
    let reader = Reader::new(tokens);
    kids(proc, ConstParameters)
        .into_iter()
        .flat_map(|p| kids(p, ConstParameter))
        .map(|p| {
            let ids = kids(p, Identifier);
            if let Some(ty) = ids.get(1) {
                let ty_name = reader.name(ty)?;
                if ty_name.text != "usize" {
                    return Err(Diagnostic::new(
                        Code::InvalidConst,
                        ty_name.span,
                        format!(
                            "const generic parameter type must be `u32` or `usize`, found `{}`",
                            ty_name.text
                        ),
                    ));
                }
            }
            reader.name(ids[0])
        })
        .collect()
}

pub(crate) fn has_type_params(node: &Cst) -> bool {
    kids(node, ConstParameters)
        .into_iter()
        .any(|p| !kids(p, TypeParameter).is_empty())
}

pub(crate) fn export_collisions(
    tree: &Cst,
    tokens: &[Token],
    exports: &HashSet<String>,
) -> Result<(), Diagnostic> {
    for proc in kids(tree, Procedure) {
        for param in parameters(proc, tokens)? {
            if exports.contains(&param.text) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    param.span,
                    format!("const parameter `{}` is already declared", param.text),
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn validate(
    tree: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
) -> Result<(), Diagnostic> {
    let reader = Reader::new(tokens);
    let mut globals: HashSet<String> = layout
        .consts
        .keys()
        .cloned()
        .chain(
            layout
                .types
                .keys()
                .map(|n| n.strip_prefix("enum ").unwrap_or(n).to_owned()),
        )
        .chain(layout.aliases.keys().cloned())
        .collect();
    let mut reserved = globals.clone();
    for node in header_kids(tree, Declaration)
        .into_iter()
        .filter_map(|d| d.kids.first())
        .chain(header_kids(tree, ImportDeclaration))
        .chain(kids(tree, Procedure))
    {
        let ids = kids(node, Identifier);
        let id = if matches!(node.rule, StructDeclaration | EnumDeclaration) {
            ids.last()
        } else {
            ids.first()
        };
        if let Some(id) = id {
            let name = reader.name(id)?.text;
            if matches!(
                node.rule,
                ConstDeclaration
                    | TypeAlias
                    | StructDefinition
                    | EnumDefinition
                    | ImportDeclaration
            ) {
                reserved.insert(name.clone());
            }
            globals.insert(name);
        }
    }
    for decl in header_kids(tree, Declaration) {
        if let Some(node) = decl.kids.first() {
            let _ = parameters(node, tokens)?;
        }
    }
    for block in kids(tree, ImplBlock) {
        let _ = parameters(block, tokens)?;
        for item in &block.kids {
            if matches!(item.rule, Procedure | ConstFunction) {
                let _ = parameters(item, tokens)?;
            }
        }
    }
    for proc in kids(tree, Procedure) {
        let params = parameters(proc, tokens)?;
        if params.is_empty() {
            continue;
        }
        let name = reader.name(kids(proc, Identifier)[0])?;
        if reserved.contains(&name.text) {
            return Err(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("procedure `{}` is already declared", name.text),
            ));
        }
        if name.text == "main" {
            return Err(Diagnostic::new(
                Code::InvalidConst,
                name.span,
                "main cannot have const generic parameters",
            ));
        }
        let mut names = HashSet::new();
        for param in params {
            if !names.insert(param.text.clone()) || globals.contains(&param.text) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    param.span,
                    format!("const parameter `{}` is already declared", param.text),
                ));
            }
        }
        check_proc_const_params(proc, tokens, &names)?;
    }
    Ok(())
}

pub(crate) fn check_proc_const_params(
    proc: &Cst,
    tokens: &[Token],
    names: &HashSet<String>,
) -> Result<(), Diagnostic> {
    if names.is_empty() {
        return Ok(());
    }
    check_bindings(proc, tokens, names)?;
    let mut scope = names.clone();
    for decl in kids(proc, ParameterList)
        .into_iter()
        .flat_map(|p| kids(p, Parameter))
        .filter_map(|p| {
            kids(p, ParameterDeclaration)
                .first()
                .and_then(|d| d.kids.first())
        })
    {
        if let Some(name) = binding(decl, tokens)?
            && !scope.insert(name.text.clone())
        {
            return Err(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("parameter `{}` is declared twice", name.text),
            ));
        }
    }
    for body in kids(proc, Statements) {
        lexical(body, tokens, &mut scope)?;
    }
    Ok(())
}

fn binding(node: &Cst, tokens: &[Token]) -> Result<Option<Name>, Diagnostic> {
    let ids = kids(node, Identifier);
    let id = match node.rule {
        StructDeclaration | EnumDeclaration => ids.last(),
        VariableDeclaration | ArrayDeclaration | LocalStatement | LetStatement | ForStatement => {
            ids.first()
        }
        _ => None,
    };
    id.map(|id| Reader::new(tokens).name(id)).transpose()
}

fn lexical(node: &Cst, tokens: &[Token], scope: &mut HashSet<String>) -> Result<(), Diagnostic> {
    let mut inner = scope.clone();
    if let Some(name) = binding(node, tokens)?
        && !inner.insert(name.text.clone())
    {
        return Err(Diagnostic::new(
            Code::Shadow,
            name.span,
            format!("`{}` shadows an enclosing binding", name.text),
        ));
    }
    let isolate_kids = matches!(node.rule, IfStatement | ModernIfLet | LoopStatement);
    for child in &node.kids {
        if isolate_kids {
            let mut branch = inner.clone();
            lexical(child, tokens, &mut branch)?;
        } else {
            lexical(child, tokens, &mut inner)?;
        }
    }
    if matches!(node.rule, LetStatement | Statement | Statements) {
        *scope = inner;
    }
    Ok(())
}

fn check_bindings(node: &Cst, tokens: &[Token], names: &HashSet<String>) -> Result<(), Diagnostic> {
    if matches!(node.rule, TuplePattern | RecordPattern) {
        for id in kids(node, Identifier) {
            let name = Reader::new(tokens).name(id)?;
            if name.text != "_" && names.contains(&name.text) {
                return Err(Diagnostic::new(
                    Code::Shadow,
                    name.span,
                    format!("`{}` shadows a const generic parameter", name.text),
                ));
            }
        }
    }
    if matches!(
        node.rule,
        VariableDeclaration
            | ArrayDeclaration
            | StructDeclaration
            | EnumDeclaration
            | LocalStatement
            | LetStatement
            | ForStatement
    ) {
        let ids = kids(node, Identifier);
        let id = if matches!(node.rule, StructDeclaration | EnumDeclaration) {
            ids.last()
        } else {
            ids.first()
        };
        if let Some(id) = id {
            let name = Reader::new(tokens).name(id)?;
            if names.contains(&name.text) {
                return Err(Diagnostic::new(
                    Code::Shadow,
                    name.span,
                    format!("`{}` shadows a const generic parameter", name.text),
                ));
            }
        }
    }
    for child in &node.kids {
        if child.rule == Place
            && let Some(id) = kids(child, Identifier).first()
        {
            let name = Reader::new(tokens).name(id)?;
            if names.contains(&name.text) {
                if node.rule != Primary {
                    return Err(Diagnostic::new(
                        Code::InvalidConst,
                        name.span,
                        format!(
                            "const generic parameter `{}` cannot be used as a place",
                            name.text
                        ),
                    ));
                }
                if child.kids.len() > 1 {
                    return Err(Diagnostic::new(
                        Code::InvalidConst,
                        name.span,
                        format!("const generic parameter `{}` has no fields", name.text),
                    ));
                }
            }
        }
        check_bindings(child, tokens, names)?;
    }
    Ok(())
}

pub(crate) fn replace(node: &mut Cst, tokens: &mut Vec<Token>, text: String, value: Option<u32>) {
    let span = Reader::new(tokens).span(node);
    node.start = tokens.len();
    node.end = node.start + 1;
    node.rule = if value.is_some() { Number } else { Identifier };
    node.kids.clear();
    tokens.push(Token {
        text,
        span,
        kind: value.map_or(Kind::Identifier, Kind::Number),
    });
}

pub(crate) fn substitute(node: &mut Cst, tokens: &mut Vec<Token>, values: &HashMap<String, u32>) {
    substitute_inner(node, tokens, values, None);
}

fn substitute_inner(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    values: &HashMap<String, u32>,
    parent: Option<Rule>,
) {
    if matches!(node.rule, ConstWord | ConstAtom) || (node.rule == Place && parent == Some(Primary))
    {
        let ids = kids(node, Identifier);
        if ids.len() == 1 && node.kids.len() == 1 {
            let name = Reader::new(tokens).name(ids[0]).expect("identifier");
            if let Some(value) = values.get(&name.text) {
                if matches!(node.rule, ConstWord | ConstAtom) {
                    replace(&mut node.kids[0], tokens, value.to_string(), Some(*value));
                } else {
                    replace(node, tokens, value.to_string(), Some(*value));
                }
                return;
            }
        }
    }
    if parent == Some(ConstCall)
        && matches!(node.rule, MethodTarget | ConstReceiver | ConstFieldReceiver)
        && let Some(head) = node.kids.first_mut().filter(|k| k.rule == Identifier)
        && let Ok(name) = Reader::new(tokens).name(head)
        && !name.text.contains("::")
        && let Some(value) = values.get(&name.text)
    {
        replace(head, tokens, value.to_string(), Some(*value));
    }
    let rule = node.rule;
    for child in &mut node.kids {
        substitute_inner(child, tokens, values, Some(rule));
    }
}
