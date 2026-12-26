use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use recant_ast::check::MAIN;
use std::collections::HashSet;

pub(crate) fn bind_locals(node: &Cst, tokens: &[Token], bound: &mut HashSet<String>) {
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
        bind_locals(child, tokens, bound);
    }
}

fn collect_pattern_bindings(node: &Cst, tokens: &[Token], out: &mut HashSet<String>) {
    if matches!(
        node.rule,
        TuplePattern | RecordPattern | ModernRecordPattern
    ) {
        for id in kids(node, Identifier) {
            if let Ok(name) = Reader::new(tokens).name(id) {
                out.insert(name.text);
            }
        }
        return;
    }
    if matches!(node.rule, MatchPattern | ModernPatternAlternative) {
        for child in &node.kids {
            collect_pattern_bindings(child, tokens, out);
        }
    }
}

pub(crate) fn bind_type_params(node: &Cst, tokens: &[Token], out: &mut HashSet<String>) {
    for tp in kids(node, TypeParameter) {
        if let Some(id) = kids(tp, Identifier).first()
            && let Ok(name) = Reader::new(tokens).name(id)
        {
            out.insert(name.text);
        }
    }
}

pub(crate) fn enter_scope(
    node: &Cst,
    tokens: &[Token],
    bound: &HashSet<String>,
    type_bound: &HashSet<String>,
) -> (
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
) {
    let mut scope = bound.clone();
    let mut tscope = type_bound.clone();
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
            bind_locals(params, tokens, &mut scope);
            bind_type_params(params, tokens, &mut tscope);
        }
        for params in kids(node, ConstFunctionParameters) {
            bind_locals(params, tokens, &mut scope);
        }
        for params in kids(node, ParameterList) {
            bind_locals(params, tokens, &mut scope);
        }
    }
    if node.rule == MatchArm {
        for pattern in kids(node, MatchPattern) {
            collect_pattern_bindings(pattern, tokens, &mut scope);
        }
    }
    if matches!(node.rule, ConstMatchArm | ConstMatchExprArm) {
        scope.extend(crate::const_if_let::bindings(node, tokens));
    }
    let matched = if crate::const_if_let::is_let(node) {
        crate::const_if_let::bindings(node, tokens)
    } else {
        HashSet::new()
    };
    let mut local = HashSet::new();
    if node.rule == ModernIfLet {
        for pattern in kids(node, MatchPattern) {
            collect_pattern_bindings(pattern, tokens, &mut local);
        }
    }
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
            bind_locals(pattern, tokens, &mut local);
        }
    }
    (scope, tscope, local, matched)
}

pub(crate) fn is_reference(
    parent: Rule,
    id_index: usize,
    indexed_method: bool,
    shadowed: bool,
    type_shadowed: bool,
) -> bool {
    match parent {
        ConstStructPattern | ConstRecordLiteral | StructDeclaration | EnumDeclaration
        | ModernNamedType | ImplBlock | ImplTraitHeader | TraitBound | AssociatedTarget
        | ConstCall | CallStatement | UncallStatement | VariantTag => {
            id_index == 0 && !type_shadowed
        }
        ProofDefinition => id_index == 1 && !type_shadowed,
        ConstWord | ConstAtom | ScalarPatternAtom => !shadowed,
        Place | ByteLength | MethodTarget | ConstReceiver | ConstFieldReceiver => {
            id_index == 0 && !indexed_method && !shadowed
        }
        _ => false,
    }
}

pub(crate) fn is_type_reference(parent: Rule) -> bool {
    matches!(
        parent,
        ConstStructPattern
            | ConstRecordLiteral
            | StructDeclaration
            | EnumDeclaration
            | ModernNamedType
            | ImplBlock
            | ImplTraitHeader
            | TraitBound
    )
}

fn replace_ident(node: &mut Cst, tokens: &mut Vec<Token>, text: String) {
    let Ok(name) = Reader::new(tokens).name(node) else {
        return;
    };
    let start = tokens.len();
    tokens.push(Token {
        text,
        span: name.span,
        kind: Kind::Identifier,
    });
    node.start = start;
    node.end = start + 1;
    node.kids.clear();
}

pub(crate) fn isolate_private(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    prefix: &str,
    private_names: &HashSet<String>,
    bound: &HashSet<String>,
    type_bound: &HashSet<String>,
) {
    let (mut scope, tscope, local, mut matched) = enter_scope(node, tokens, bound, type_bound);
    if node.rule == ImplBlock {
        for item in node
            .kids
            .iter()
            .filter(|n| matches!(n.rule, Procedure | ConstDeclaration | ConstFunction))
        {
            if let Some(id) = kids(item, Identifier).first()
                && let Ok(name) = Reader::new(tokens).name(id)
            {
                scope.insert(name.text);
            }
        }
    }
    let parent = node.rule;
    let indexed_method = parent == MethodTarget && !kids(node, Place).is_empty();
    let mut id_index = 0;
    let mut seen_if_let_then = false;
    for child in &mut node.kids {
        if child.rule == Identifier {
            if let Ok(name) = Reader::new(tokens).name(child) {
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
                    && name.text != MAIN;
                let reference = is_reference(
                    parent,
                    id_index,
                    indexed_method,
                    scope.contains(&name.text),
                    tscope.contains(&name.text),
                );
                if declaration
                    && !(matches!(parent, Procedure | ConstDeclaration | ConstFunction)
                        && bound.contains(&name.text))
                {
                    if private_names.contains(&name.text) {
                        replace_ident(child, tokens, format!("{prefix}{}", name.text));
                    }
                } else if reference {
                    if private_names.contains(&name.text) {
                        replace_ident(child, tokens, format!("{prefix}{}", name.text));
                    } else if let Some((head, _)) = name.text.rsplit_once("::")
                        && !tscope.contains(head)
                        && private_names.contains(head)
                    {
                        replace_ident(child, tokens, format!("{prefix}{}", name.text));
                    }
                }
            }
            id_index += 1;
        } else {
            let mut child_scope = scope.clone();
            let apply_local = if parent == ModernIfLet {
                if child.rule == Statements && !seen_if_let_then {
                    seen_if_let_then = true;
                    true
                } else {
                    false
                }
            } else {
                child.rule == Statements
                    || child.rule == ConstBlock
                    || (parent == ConstComprehension && child.rule == ConstArrayValue)
            };
            if apply_local {
                child_scope.extend(local.iter().cloned());
            }
            if child.rule == ConstBlock {
                child_scope.extend(std::mem::take(&mut matched));
            }
            isolate_private(child, tokens, prefix, private_names, &child_scope, &tscope);
            if matches!(parent, Statements | ConstBlock)
                && matches!(child.rule, Statement | ConstStatement)
                && child
                    .kids
                    .first()
                    .is_some_and(|k| matches!(k.rule, LetStatement | ConstLet))
            {
                bind_locals(child, tokens, &mut scope);
            }
            if parent == WithStatement && child.rule == Statements {
                for statement in kids(child, Statement) {
                    if statement
                        .kids
                        .first()
                        .is_some_and(|k| k.rule == LetStatement)
                    {
                        bind_locals(statement, tokens, &mut scope);
                    }
                }
            }
        }
    }
}
