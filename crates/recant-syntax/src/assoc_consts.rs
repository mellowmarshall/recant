use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

pub(crate) fn check_self_context(node: &Cst, tokens: &[Token]) -> Result<(), Diagnostic> {
    if matches!(node.rule, ImplBlock | TraitDefinition) {
        return Ok(());
    }
    if node.rule == Identifier {
        let name = Reader::new(tokens).name(node)?;
        if name.text == "Self" || name.text.starts_with("Self::") {
            return Err(Diagnostic::new(
                Code::Syntax,
                name.span,
                "`Self` is only valid inside an `impl` block",
            ));
        }
    }
    for child in &node.kids {
        check_self_context(child, tokens)?;
    }
    Ok(())
}

pub(crate) fn self_references(node: &mut Cst, tokens: &mut Vec<Token>, owner: &str) {
    if node.rule == Identifier
        && let Ok(name) = Reader::new(tokens).name(node)
    {
        let text = if name.text == "Self" {
            Some(owner.to_owned())
        } else {
            name.text
                .strip_prefix("Self::")
                .map(|tail| format!("{owner}::{tail}"))
        };
        if let Some(text) = text {
            *node = crate::impl_methods::token(tokens, Identifier, &text, name.span);
        }
    }
    for child in &mut node.kids {
        self_references(child, tokens, owner);
    }
}

pub(crate) fn extract(tree: &mut Cst, tokens: &mut Vec<Token>) -> Result<(), Diagnostic> {
    let mut names = HashSet::new();
    for d in header_kids(tree, Declaration) {
        let d = &d.kids[0];
        if d.rule == EnumDefinition {
            let owner = Reader::new(tokens).name(kids(d, Identifier)[0])?.text;
            for v in kids(d, EnumVariant) {
                names.insert(format!(
                    "{owner}::{}",
                    Reader::new(tokens).name(kids(v, Identifier)[0])?.text
                ));
            }
        }
    }
    let mut declarations = Vec::new();
    for block in tree.kids.iter_mut().filter(|n| n.rule == ImplBlock) {
        let Some(owner_id) = kids(block, Identifier).first().copied() else {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                Reader::new(tokens).span(block),
                "impl requires a struct or enum name",
            ));
        };
        let owner = Reader::new(tokens).name(owner_id)?.text;
        for item in block
            .kids
            .iter_mut()
            .filter(|n| matches!(n.rule, ConstDeclaration | Procedure | ConstFunction))
        {
            let id = kids(item, Identifier)[0];
            let name = Reader::new(tokens).name(id)?;
            let full = format!("{owner}::{}", name.text);
            if !names.insert(full.clone()) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    name.span,
                    format!("associated item `{full}` is declared twice"),
                ));
            }
            self_references(item, tokens, &owner);
            if item.rule == ConstDeclaration {
                let mut decl = item.clone();
                let id = decl.kids.iter_mut().find(|n| n.rule == Identifier).unwrap();
                *id = crate::impl_methods::token(tokens, Identifier, &full, name.span);
                declarations.push(Cst {
                    rule: Declaration,
                    start: decl.start,
                    end: decl.end,
                    kids: vec![decl],
                });
            }
        }
    }
    if !declarations.is_empty() {
        let header = tree
            .kids
            .iter_mut()
            .find(|n| n.rule == ModuleHeader)
            .unwrap();
        let mut owners = std::collections::HashMap::new();
        for declaration in &header.kids {
            if let Some(d) = declaration.kids.first()
                && d.rule == TypeAlias
                && let Some(target) = named_type(d)
            {
                owners.insert(
                    Reader::new(tokens).name(kids(d, Identifier)[0])?.text,
                    Reader::new(tokens).name(target)?.text,
                );
            }
        }
        let mut pending = declarations
            .into_iter()
            .map(|d| {
                let name = Reader::new(tokens)
                    .name(kids(&d.kids[0], Identifier)[0])
                    .unwrap()
                    .text;
                (name, d)
            })
            .collect::<std::collections::HashMap<_, _>>();
        let mut out = Vec::new();
        let mut active = HashSet::new();
        for item in std::mem::take(&mut header.kids) {
            emit_dependencies(&item, tokens, &owners, &mut pending, &mut active, &mut out)?;
            out.push(item);
        }
        let mut remaining = pending.keys().cloned().collect::<Vec<_>>();
        remaining.sort();
        for name in remaining {
            emit(&name, tokens, &owners, &mut pending, &mut active, &mut out)?;
        }
        header.kids = out;
    }
    Ok(())
}

pub(crate) fn aliases(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &std::collections::HashMap<String, crate::type_alias::Alias>,
) {
    if !matches!(
        node.rule,
        VariantTag | Place | ConstAtom | CallStatement | UncallStatement
    ) {
        return;
    }
    let Some(id) = node.kids.iter_mut().find(|n| n.rule == Identifier) else {
        return;
    };
    let Ok(name) = Reader::new(tokens).name(id) else {
        return;
    };
    let (owner, tail) = if node.rule == VariantTag {
        (name.text.as_str(), None)
    } else if let Some((owner, tail)) = name.text.rsplit_once("::") {
        (owner, Some(tail))
    } else {
        return;
    };
    if let Some(alias) = aliases.get(owner)
        && let crate::type_alias::AliasKind::Named(target, _) = &alias.kind
    {
        let text = tail.map_or_else(|| target.clone(), |tail| format!("{target}::{tail}"));
        *id = crate::impl_methods::token(tokens, Identifier, &text, name.span);
    }
}

fn emit_dependencies(
    node: &Cst,
    tokens: &[Token],
    owners: &std::collections::HashMap<String, String>,
    pending: &mut std::collections::HashMap<String, Cst>,
    active: &mut HashSet<String>,
    out: &mut Vec<Cst>,
) -> Result<(), Diagnostic> {
    let reader = Reader::new(tokens);
    if node.rule == VariantTag {
        let ids = kids(node, Identifier);
        if ids.len() == 2 {
            let name = format!(
                "{}::{}",
                reader.name(ids[0])?.text,
                reader.name(ids[1])?.text
            );
            emit(&name, tokens, owners, pending, active, out)?;
        }
    } else if node.rule == Identifier {
        emit(
            &reader.name(node)?.text,
            tokens,
            owners,
            pending,
            active,
            out,
        )?;
    }
    for child in &node.kids {
        emit_dependencies(child, tokens, owners, pending, active, out)?;
    }
    Ok(())
}

fn emit(
    name: &str,
    tokens: &[Token],
    owners: &std::collections::HashMap<String, String>,
    pending: &mut std::collections::HashMap<String, Cst>,
    active: &mut HashSet<String>,
    out: &mut Vec<Cst>,
) -> Result<(), Diagnostic> {
    let mut full = name.to_owned();
    for _ in 0..64 {
        let Some((owner, member)) = full.rsplit_once("::") else {
            break;
        };
        let Some(target) = owners.get(owner) else {
            break;
        };
        full = format!("{target}::{member}");
    }
    let name = full.as_str();
    if active.contains(name) {
        return Err(Diagnostic::new(
            Code::InvalidConst,
            recant_ast::span::Span::default(),
            "cyclic associated constant",
        ));
    }
    let Some(decl) = pending.remove(name) else {
        return Ok(());
    };
    active.insert(name.to_owned());
    for expr in decl.kids[0].kids.iter().filter(|n| {
        matches!(
            n.rule,
            Expression | ConstArrayValue | ConstArrayLiteral | ModernType
        )
    }) {
        emit_dependencies(expr, tokens, owners, pending, active, out)?;
    }
    active.remove(name);
    out.push(decl);
    Ok(())
}

fn named_type(node: &Cst) -> Option<&Cst> {
    if node.rule == ModernNamedType {
        return kids(node, Identifier).first().copied();
    }
    node.kids.iter().find_map(named_type)
}

pub(crate) fn seed(tree: &Cst, tokens: &[Token], layout: &mut crate::structs::StructLayout) {
    if !kids(tree, ImplBlock).iter().any(|n| {
        !kids(n, ConstDeclaration).is_empty()
            && kids(n, ConstParameters).is_empty()
            && kids(n, TypeConstArguments).is_empty()
    }) {
        return;
    }
    let mut tree = Cst {
        rule: tree.rule,
        start: tree.start,
        end: tree.end,
        kids: tree
            .kids
            .iter()
            .filter(|n| {
                n.rule == ModuleHeader
                    || (n.rule == ImplBlock
                        && kids(n, ConstParameters).is_empty()
                        && kids(n, TypeConstArguments).is_empty())
            })
            .cloned()
            .collect(),
    };
    let mut tokens = tokens.to_vec();
    if extract(&mut tree, &mut tokens).is_err() {
        return;
    }
    let reader = Reader::new(&tokens);
    for d in header_kids(&tree, Declaration) {
        let d = &d.kids[0];
        if d.rule == ConstDeclaration
            && let (Ok(name), Ok(expr)) = (
                reader.name(kids(d, Identifier)[0]),
                reader.const_initializer(d),
            )
            && let Some(value) = expr.eval(layout, &mut Vec::new())
        {
            layout.consts.insert(name.text, value);
        }
    }
}
