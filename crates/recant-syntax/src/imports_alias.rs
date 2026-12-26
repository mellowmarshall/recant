use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

pub(crate) type Import = (String, Span, Option<Name>);
pub(crate) type PrivateAliases = HashMap<String, (String, HashSet<String>)>;

pub(crate) fn check(tree: &Cst, tokens: &[Token], imports: &[Import]) -> Result<(), Diagnostic> {
    let mut aliases = HashSet::new();
    for (_, _, alias) in imports {
        if let Some(alias) = alias
            && !aliases.insert(alias.text.clone())
        {
            return Err(Diagnostic::new(
                Code::Duplicate,
                alias.span,
                format!("import alias `{}` is declared twice", alias.text),
            ));
        }
    }
    let reader = Reader::new(tokens);
    let declarations = header_kids(tree, Declaration)
        .into_iter()
        .filter_map(|d| d.kids.first())
        .chain(kids(tree, TraitDefinition))
        .chain(kids(tree, Procedure))
        .chain(kids(tree, LawDefinition))
        .chain(kids(tree, ProofDefinition));
    for decl in declarations {
        let ids = kids(decl, Identifier);
        let id = if matches!(decl.rule, StructDeclaration | EnumDeclaration) {
            ids.last()
        } else {
            ids.first()
        };
        if let Some(id) = id {
            let name = reader.name(id)?;
            if aliases.contains(&name.text) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    name.span,
                    format!("`{}` has the name of an import alias", name.text),
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn qualify(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    prefix: &str,
    exports: &HashSet<String>,
    private_aliases: &PrivateAliases,
) {
    if prefix.is_empty() && private_aliases.is_empty() {
        return;
    }
    visit(
        tree,
        tokens,
        prefix,
        exports,
        private_aliases,
        &HashSet::new(),
        &HashSet::new(),
    );
}

fn replace_name(node: &mut Cst, tokens: &mut Vec<Token>, text: String) {
    let Ok(name) = Reader::new(tokens).name(node) else {
        return;
    };
    let start = tokens.len();
    tokens.push(Token {
        text,
        span: name.span,
        kind: crate::lexer::Kind::Identifier,
    });
    node.start = start;
    node.end = start + 1;
    node.kids.clear();
}

fn rename(node: &mut Cst, tokens: &mut Vec<Token>, prefix: &str) {
    let Ok(name) = Reader::new(tokens).name(node) else {
        return;
    };
    replace_name(node, tokens, format!("{prefix}{}", name.text));
}

fn bind(node: &Cst, tokens: &[Token], bound: &mut HashSet<String>) {
    if matches!(
        node.rule,
        VariableDeclaration
            | ArrayDeclaration
            | StructDeclaration
            | EnumDeclaration
            | ConstFunctionParameter
            | ConstNamePattern
            | ConstParameter
            | TypeParameter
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
        if let Some(id) = id
            && let Ok(name) = Reader::new(tokens).name(id)
        {
            bound.insert(name.text);
        }
    }
    for child in &node.kids {
        bind(child, tokens, bound);
    }
}

/// Rewrite the tag `alias::NAME` of a private alias whose module exports
/// `NAME`. A module in a namespace gives `namespace::NAME`; a module in the
/// root namespace gives the plain name `NAME`, which is a pattern atom under
/// a pattern and a place in an expression.
fn alias_tag(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    private_aliases: &PrivateAliases,
    parent: crate::grammar::Rule,
) -> bool {
    let ids: Vec<usize> = node
        .kids
        .iter()
        .enumerate()
        .filter_map(|(i, k)| (k.rule == Identifier).then_some(i))
        .collect();
    let [first, second] = ids[..] else {
        return false;
    };
    let reader = Reader::new(tokens);
    let (Ok(head), Ok(tail)) = (
        reader.name(&node.kids[first]),
        reader.name(&node.kids[second]),
    ) else {
        return false;
    };
    let Some((target_prefix, target_exports)) = private_aliases.get(&head.text) else {
        return false;
    };
    if head.text.contains("::") || !target_exports.contains(&tail.text) {
        return false;
    }
    if !target_prefix.is_empty() {
        let namespace = target_prefix.trim_end_matches("::").to_owned();
        replace_name(&mut node.kids[first], tokens, namespace);
        return true;
    }
    let name = node.kids.swap_remove(second);
    if matches!(
        parent,
        MatchPattern | ModernPatternAlternative | ScalarPatternAtom
    ) {
        *node = name;
    } else {
        (node.rule, node.start, node.end) = (Place, name.start, name.end);
        node.kids = vec![name];
    }
    true
}

fn visit(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    prefix: &str,
    exports: &HashSet<String>,
    private_aliases: &PrivateAliases,
    bound: &HashSet<String>,
    type_bound: &HashSet<String>,
) {
    let mut scope = bound.clone();
    let mut tscope = type_bound.clone();
    if node.rule == ImplBlock {
        for method in node
            .kids
            .iter()
            .filter(|n| matches!(n.rule, Procedure | ConstDeclaration | ConstFunction))
        {
            if let Some(id) = kids(method, Identifier).first()
                && let Ok(name) = Reader::new(tokens).name(id)
            {
                scope.insert(name.text);
            }
        }
    }
    if matches!(
        node.rule,
        ConstFunction
            | Procedure
            | LawDefinition
            | ProofDefinition
            | StructDefinition
            | EnumDefinition
            | ImplBlock
            | TraitDefinition
            | TraitMethodItem
            | TraitConstFnItem
    ) {
        for params in kids(node, ConstParameters) {
            bind(params, tokens, &mut scope);
            crate::visibility_isolate::bind_type_params(params, tokens, &mut tscope);
        }
        for params in kids(node, ConstFunctionParameters) {
            bind(params, tokens, &mut scope);
        }
        for params in kids(node, ParameterList) {
            bind(params, tokens, &mut scope);
        }
    }
    if node.rule == MatchArm {
        for pattern in kids(node, MatchPattern) {
            for payload in pattern
                .kids
                .iter()
                .filter(|p| matches!(p.rule, TuplePattern | RecordPattern))
            {
                for id in kids(payload, Identifier) {
                    if let Ok(name) = Reader::new(tokens).name(id) {
                        scope.insert(name.text);
                    }
                }
            }
        }
    }
    if matches!(node.rule, ConstMatchArm | ConstMatchExprArm) {
        scope.extend(crate::const_if_let::bindings(node, tokens));
    }
    let mut matched = if crate::const_if_let::is_let(node) {
        crate::const_if_let::bindings(node, tokens)
    } else {
        HashSet::new()
    };
    let mut local = HashSet::new();
    if matches!(node.rule, LocalStatement | ForStatement) {
        local.extend(
            kids(node, Identifier)
                .first()
                .and_then(|id| Reader::new(tokens).name(id).ok())
                .map(|n| n.text),
        );
    }
    if matches!(node.rule, ConstFor | ConstComprehension) {
        for pattern in kids(node, ConstBindingPattern) {
            bind(pattern, tokens, &mut local);
        }
    }
    let parent = node.rule;
    let indexed_method = parent == MethodTarget && !kids(node, Place).is_empty();
    let mut id_index = 0;
    for child in &mut node.kids {
        if child.rule == Identifier {
            let Ok(name) = Reader::new(tokens).name(child) else {
                continue;
            };
            let declaration = matches!(
                parent,
                ConstFunction
                    | ConstDeclaration
                    | TypeAlias
                    | StructDefinition
                    | EnumDefinition
                    | TraitDefinition
                    | Procedure
                    | LawDefinition
                    | ProofDefinition
            ) && id_index == 0
                && name.text != "main";
            let reference = match parent {
                ConstStructPattern | ConstRecordLiteral | StructDeclaration | EnumDeclaration
                | ModernNamedType | ImplBlock | ImplTraitHeader | TraitBound | AssociatedTarget
                | ConstCall | CallStatement | UncallStatement | VariantTag => {
                    id_index == 0 && !tscope.contains(&name.text)
                }
                ProofDefinition => id_index == 1 && !tscope.contains(&name.text),
                ConstWord | ConstAtom | ScalarPatternAtom => !scope.contains(&name.text),
                Place | ByteLength | MethodTarget | ConstReceiver | ConstFieldReceiver => {
                    id_index == 0 && !indexed_method && !scope.contains(&name.text)
                }
                _ => false,
            };
            if declaration
                && !(matches!(parent, Procedure | ConstDeclaration | ConstFunction)
                    && bound.contains(&name.text))
            {
                if !prefix.is_empty() {
                    rename(child, tokens, prefix);
                }
            } else if reference {
                if let Some((head, tail)) = name.text.split_once("::")
                    && !tscope.contains(head)
                    && let Some((target_prefix, target_exports)) = private_aliases.get(head)
                    && (target_exports.contains(tail)
                        || tail
                            .split_once("::")
                            .is_some_and(|(head, _)| target_exports.contains(head)))
                {
                    replace_name(child, tokens, format!("{target_prefix}{tail}"));
                } else if !prefix.is_empty()
                    && !name
                        .text
                        .split_once("::")
                        .is_some_and(|(head, _)| tscope.contains(head))
                    && (exports.contains(&name.text)
                        || name
                            .text
                            .split_once("::")
                            .is_some_and(|(head, _)| exports.contains(head)))
                {
                    rename(child, tokens, prefix);
                }
            }
            id_index += 1;
        } else if child.rule == VariantTag && alias_tag(child, tokens, private_aliases, parent) {
            continue;
        } else {
            let mut child_scope = scope.clone();
            if child.rule == Statements
                || child.rule == ConstBlock
                || (parent == ConstComprehension && child.rule == ConstArrayValue)
            {
                child_scope.extend(local.iter().cloned());
            }
            if child.rule == ConstBlock {
                child_scope.extend(std::mem::take(&mut matched));
            }
            visit(
                child,
                tokens,
                prefix,
                exports,
                private_aliases,
                &child_scope,
                &tscope,
            );
            if matches!(parent, Statements | ConstBlock)
                && matches!(child.rule, Statement | ConstStatement)
                && child
                    .kids
                    .first()
                    .is_some_and(|k| matches!(k.rule, LetStatement | ConstLet))
            {
                bind(child, tokens, &mut scope);
            }
            if parent == WithStatement && child.rule == Statements {
                for statement in kids(child, Statement) {
                    if statement
                        .kids
                        .first()
                        .is_some_and(|k| k.rule == LetStatement)
                    {
                        bind(statement, tokens, &mut scope);
                    }
                }
            }
        }
    }
}

pub(crate) fn exports(tree: &Cst, tokens: &[Token]) -> HashSet<String> {
    let reader = Reader::new(tokens);
    header_kids(tree, Declaration)
        .into_iter()
        .filter_map(|d| d.kids.first())
        .filter(|d| {
            matches!(
                d.rule,
                ConstFunction
                    | ConstDeclaration
                    | TypeAlias
                    | StructDefinition
                    | EnumDefinition
                    | TraitDefinition
            )
        })
        .chain(kids(tree, TraitDefinition))
        .chain(kids(tree, Procedure))
        .chain(kids(tree, LawDefinition))
        .chain(kids(tree, ProofDefinition))
        .filter_map(|d| {
            kids(d, Identifier)
                .first()
                .and_then(|n| reader.name(n).ok())
        })
        .filter(|n| n.text != "main")
        .map(|n| n.text)
        .collect()
}
